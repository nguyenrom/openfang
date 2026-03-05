//! Multi-tenant Bridge — manages channel adapters across tenants.
//!
//! This is the core of the gateway: it reuses OpenFang's `ChannelAdapter` trait
//! and adapter implementations (MessengerAdapter, WhatsAppAdapter, ViberAdapter)
//! while adding multi-tenant routing and multi-account management.

use crate::account::{
    ChannelAccount, MessengerCredentials, ViberCredentials, WhatsAppCredentials,
};
use crate::error::{GatewayError, GatewayResult};
use crate::message::GatewayMessage;
use crate::types::{AccountId, TenantId};

use dashmap::DashMap;
use futures::StreamExt;
use openfang_channels::messenger::MessengerAdapter;
use openfang_channels::types::ChannelAdapter;
use openfang_channels::viber::ViberAdapter;
use openfang_channels::whatsapp::WhatsAppAdapter;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tracing::{error, info};

/// A running adapter instance with its tenant/account context.
struct AdapterInstance {
    tenant_id: TenantId,
    account_id: AccountId,
    adapter: Arc<dyn ChannelAdapter>,
    _shutdown_tx: watch::Sender<bool>,
}

/// Multi-tenant bridge managing all running channel adapter instances.
///
/// Unlike OpenFang's `BridgeManager` (single-tenant, single router),
/// this bridge:
/// - Manages N adapters per channel per tenant
/// - Tags every inbound message with tenant_id + account_id
/// - Routes outbound messages to the correct adapter instance
pub struct GatewayBridge {
    /// Running adapter instances keyed by account_id.
    instances: DashMap<AccountId, AdapterInstance>,
    /// Channel for inbound messages (all tenants, all accounts).
    inbound_tx: mpsc::Sender<GatewayMessage>,
    /// Port allocator for webhook servers.
    next_port: std::sync::atomic::AtomicU16,
}

impl GatewayBridge {
    /// Create a new gateway bridge.
    ///
    /// Returns the bridge and a receiver for inbound messages from all channels.
    pub fn new() -> (Self, mpsc::Receiver<GatewayMessage>) {
        let (inbound_tx, inbound_rx) = mpsc::channel(4096);

        let bridge = Self {
            instances: DashMap::new(),
            inbound_tx,
            next_port: std::sync::atomic::AtomicU16::new(9000),
        };

        (bridge, inbound_rx)
    }

    /// Allocate next available webhook port.
    fn alloc_port(&self) -> u16 {
        self.next_port
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    }

    /// Start a Messenger adapter for the given account.
    ///
    /// Reuses `openfang_channels::messenger::MessengerAdapter` directly.
    pub async fn start_messenger(
        &self,
        tenant_id: TenantId,
        account: &ChannelAccount,
    ) -> GatewayResult<()> {
        let creds: MessengerCredentials = serde_json::from_value(account.credentials.clone())
            .map_err(|e| GatewayError::ConfigError(format!("Invalid Messenger credentials: {e}")))?;

        let port = self.alloc_port();
        let adapter = MessengerAdapter::new(creds.page_token, creds.verify_token, port);
        let adapter = Arc::new(adapter);

        self.start_adapter_stream(tenant_id, account.id, adapter.clone())
            .await?;

        info!(
            account_id = %account.id,
            tenant_id = %tenant_id,
            port = port,
            name = %account.account_name,
            "Messenger adapter started"
        );

        Ok(())
    }

    /// Start a WhatsApp adapter for the given account.
    ///
    /// Reuses `openfang_channels::whatsapp::WhatsAppAdapter` directly.
    /// Supports both Cloud API and Web/QR gateway mode.
    pub async fn start_whatsapp(
        &self,
        tenant_id: TenantId,
        account: &ChannelAccount,
    ) -> GatewayResult<()> {
        let creds: WhatsAppCredentials = serde_json::from_value(account.credentials.clone())
            .map_err(|e| GatewayError::ConfigError(format!("Invalid WhatsApp credentials: {e}")))?;

        let port = self.alloc_port();
        let mut adapter = WhatsAppAdapter::new(
            creds.phone_number_id,
            creds.access_token,
            creds.verify_token,
            port,
            vec![], // allowed_users — empty = allow all
        );

        // Enable Web/QR gateway mode for personal WhatsApp
        if let Some(gateway_url) = creds.gateway_url {
            adapter = adapter.with_gateway(Some(gateway_url));
        }

        let adapter = Arc::new(adapter);
        self.start_adapter_stream(tenant_id, account.id, adapter.clone())
            .await?;

        info!(
            account_id = %account.id,
            tenant_id = %tenant_id,
            name = %account.account_name,
            "WhatsApp adapter started"
        );

        Ok(())
    }

    /// Start a Viber adapter for the given account.
    ///
    /// Reuses `openfang_channels::viber::ViberAdapter` directly.
    pub async fn start_viber(
        &self,
        tenant_id: TenantId,
        account: &ChannelAccount,
    ) -> GatewayResult<()> {
        let creds: ViberCredentials = serde_json::from_value(account.credentials.clone())
            .map_err(|e| GatewayError::ConfigError(format!("Invalid Viber credentials: {e}")))?;

        let port = self.alloc_port();
        let adapter = ViberAdapter::new(creds.auth_token, creds.webhook_url, port);
        let adapter = Arc::new(adapter);

        self.start_adapter_stream(tenant_id, account.id, adapter.clone())
            .await?;

        info!(
            account_id = %account.id,
            tenant_id = %tenant_id,
            name = %account.account_name,
            "Viber adapter started"
        );

        Ok(())
    }

    /// Internal: start listening on an adapter's message stream.
    ///
    /// Spawns a tokio task that reads from the adapter stream, wraps each
    /// message with tenant/account context, and sends to the unified inbound channel.
    async fn start_adapter_stream(
        &self,
        tenant_id: TenantId,
        account_id: AccountId,
        adapter: Arc<dyn ChannelAdapter>,
    ) -> GatewayResult<()> {
        let stream = adapter
            .start()
            .await
            .map_err(|e| GatewayError::ChannelError(format!("Failed to start adapter: {e}")))?;

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let inbound_tx = self.inbound_tx.clone();
        let adapter_name = adapter.name().to_string();

        // Spawn message dispatch task
        tokio::spawn(async move {
            let mut stream = std::pin::pin!(stream);
            loop {
                tokio::select! {
                    msg = stream.next() => {
                        match msg {
                            Some(channel_msg) => {
                                let gw_msg = GatewayMessage::from_channel_message(
                                    tenant_id,
                                    account_id,
                                    &channel_msg,
                                );
                                if let Err(e) = inbound_tx.send(gw_msg).await {
                                    error!("Failed to dispatch inbound message: {e}");
                                }
                            }
                            None => {
                                info!("Adapter stream ended: {adapter_name} (account {account_id})");
                                break;
                            }
                        }
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            info!("Shutting down adapter: {adapter_name} (account {account_id})");
                            break;
                        }
                    }
                }
            }
        });

        // Store the instance
        self.instances.insert(
            account_id,
            AdapterInstance {
                tenant_id,
                account_id,
                adapter,
                _shutdown_tx: shutdown_tx,
            },
        );

        Ok(())
    }

    /// Send a message through a specific account's adapter.
    pub async fn send_message(
        &self,
        account_id: AccountId,
        recipient_platform_id: &str,
        text: &str,
    ) -> GatewayResult<()> {
        let instance = self
            .instances
            .get(&account_id)
            .ok_or(GatewayError::AccountNotFound(account_id))?;

        let user = openfang_channels::types::ChannelUser {
            platform_id: recipient_platform_id.to_string(),
            display_name: String::new(),
            openfang_user: None,
        };

        let content = openfang_channels::types::ChannelContent::Text(text.to_string());

        instance
            .adapter
            .send(&user, content)
            .await
            .map_err(|e| GatewayError::ChannelError(format!("Send failed: {e}")))?;

        Ok(())
    }

    /// Stop a specific adapter instance.
    pub async fn stop_adapter(&self, account_id: AccountId) -> GatewayResult<()> {
        if let Some((_, instance)) = self.instances.remove(&account_id) {
            let _ = instance.adapter.stop().await;
            info!(account_id = %account_id, "Adapter stopped");
        }
        Ok(())
    }

    /// Stop all adapter instances.
    pub async fn stop_all(&self) {
        let keys: Vec<AccountId> = self.instances.iter().map(|e| *e.key()).collect();
        for id in keys {
            let _ = self.stop_adapter(id).await;
        }
    }

    /// Get the count of running adapters.
    pub fn adapter_count(&self) -> usize {
        self.instances.len()
    }

    /// Check if an account has a running adapter.
    pub fn is_running(&self, account_id: &AccountId) -> bool {
        self.instances.contains_key(account_id)
    }

    /// List all running adapter account IDs grouped by tenant.
    pub fn running_accounts(&self) -> Vec<(TenantId, AccountId, String)> {
        self.instances
            .iter()
            .map(|entry| {
                let inst = entry.value();
                (inst.tenant_id, inst.account_id, inst.adapter.name().to_string())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bridge_creation() {
        let (bridge, _rx) = GatewayBridge::new();
        assert_eq!(bridge.adapter_count(), 0);
    }

    #[test]
    fn test_port_allocation() {
        let (bridge, _rx) = GatewayBridge::new();
        let p1 = bridge.alloc_port();
        let p2 = bridge.alloc_port();
        assert_eq!(p2, p1 + 1);
    }
}
