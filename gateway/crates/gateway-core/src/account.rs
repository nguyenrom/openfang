//! Account registry — manages multiple channel accounts per tenant.
//!
//! Each tenant can have N accounts per channel type (e.g., 3 Messenger pages).
//! Accounts store encrypted credentials and are mapped to running channel adapters.

use crate::error::{GatewayError, GatewayResult};
use crate::types::{AccountId, AccountStatus, GatewayChannel, TenantId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// A channel account belonging to a tenant.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChannelAccount {
    pub id: AccountId,
    pub tenant_id: TenantId,
    pub channel_type: String,
    pub account_name: String,
    /// Encrypted credentials JSON (page_token, verify_token, etc.)
    pub credentials: serde_json::Value,
    /// Unique webhook path for this account.
    pub webhook_path: Option<String>,
    /// Status of this account's adapter.
    pub status: String,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Credentials for a Messenger account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessengerCredentials {
    pub page_token: String,
    pub verify_token: String,
}

/// Credentials for a WhatsApp account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppCredentials {
    pub phone_number_id: String,
    pub access_token: String,
    pub verify_token: String,
    /// Optional gateway URL for Web/QR mode (personal WhatsApp).
    pub gateway_url: Option<String>,
}

/// Credentials for a Viber account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViberCredentials {
    pub auth_token: String,
    pub webhook_url: String,
}

/// Credentials for a Zalo OA account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZaloCredentials {
    pub oa_id: String,
    pub access_token: String,
    pub refresh_token: String,
    pub app_id: String,
    pub secret_key: String,
}

/// Credentials for an Instagram account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstagramCredentials {
    pub access_token: String,
    pub verify_token: String,
    pub ig_user_id: String,
}

/// Request to register a new channel account.
#[derive(Debug, Deserialize)]
pub struct CreateAccountRequest {
    pub channel_type: GatewayChannel,
    pub account_name: String,
    pub credentials: serde_json::Value,
}

/// Manages channel accounts in PostgreSQL.
pub struct AccountRegistry {
    pool: PgPool,
}

impl AccountRegistry {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Register a new channel account for a tenant.
    pub async fn create(
        &self,
        tenant_id: TenantId,
        req: CreateAccountRequest,
    ) -> GatewayResult<ChannelAccount> {
        let id = Uuid::new_v4();
        let channel_str = req.channel_type.to_string();
        let webhook_path = format!("/webhook/{}/{}", channel_str, id);

        let account = sqlx::query_as::<_, ChannelAccount>(
            r#"
            INSERT INTO channel_accounts 
                (id, tenant_id, channel_type, account_name, credentials, webhook_path, status, metadata, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, 'inactive', '{}', NOW(), NOW())
            RETURNING *
            "#,
        )
        .bind(id)
        .bind(tenant_id)
        .bind(&channel_str)
        .bind(&req.account_name)
        .bind(&req.credentials)
        .bind(&webhook_path)
        .fetch_one(&self.pool)
        .await?;

        tracing::info!(
            account_id = %id,
            tenant_id = %tenant_id,
            channel = %channel_str,
            name = %req.account_name,
            "Channel account registered"
        );

        Ok(account)
    }

    /// Get an account by ID.
    pub async fn get(&self, id: AccountId) -> GatewayResult<ChannelAccount> {
        sqlx::query_as::<_, ChannelAccount>("SELECT * FROM channel_accounts WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(GatewayError::AccountNotFound(id))
    }

    /// List all accounts for a tenant.
    pub async fn list_by_tenant(&self, tenant_id: TenantId) -> GatewayResult<Vec<ChannelAccount>> {
        let accounts = sqlx::query_as::<_, ChannelAccount>(
            "SELECT * FROM channel_accounts WHERE tenant_id = $1 ORDER BY channel_type, account_name",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(accounts)
    }

    /// List all active accounts (for boot-time adapter startup).
    pub async fn list_active(&self) -> GatewayResult<Vec<ChannelAccount>> {
        let accounts = sqlx::query_as::<_, ChannelAccount>(
            "SELECT * FROM channel_accounts WHERE status = 'active' ORDER BY tenant_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(accounts)
    }

    /// Update account status.
    pub async fn set_status(&self, id: AccountId, status: AccountStatus) -> GatewayResult<()> {
        let status_str = serde_json::to_value(&status)
            .unwrap_or_default()
            .as_str()
            .unwrap_or("inactive")
            .to_string();

        sqlx::query("UPDATE channel_accounts SET status = $1, updated_at = NOW() WHERE id = $2")
            .bind(&status_str)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Find account by webhook path (for routing inbound webhooks).
    pub async fn find_by_webhook_path(&self, path: &str) -> GatewayResult<ChannelAccount> {
        sqlx::query_as::<_, ChannelAccount>(
            "SELECT * FROM channel_accounts WHERE webhook_path = $1",
        )
        .bind(path)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(GatewayError::ChannelError(format!(
            "No account for webhook path: {path}"
        )))
    }

    /// Delete an account.
    pub async fn delete(&self, id: AccountId) -> GatewayResult<()> {
        let result = sqlx::query("DELETE FROM channel_accounts WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;

        if result.rows_affected() == 0 {
            return Err(GatewayError::AccountNotFound(id));
        }

        tracing::info!(account_id = %id, "Channel account deleted");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_messenger_credentials() {
        let creds = MessengerCredentials {
            page_token: "EAAx...".to_string(),
            verify_token: "my_verify".to_string(),
        };
        let json = serde_json::to_value(&creds).unwrap();
        assert!(json["page_token"].is_string());
    }

    #[test]
    fn test_whatsapp_credentials_with_gateway() {
        let creds = WhatsAppCredentials {
            phone_number_id: "123456".to_string(),
            access_token: "token".to_string(),
            verify_token: "verify".to_string(),
            gateway_url: Some("http://localhost:3000".to_string()),
        };
        assert!(creds.gateway_url.is_some());
    }

    #[test]
    fn test_zalo_credentials() {
        let creds = ZaloCredentials {
            oa_id: "123".to_string(),
            access_token: "token".to_string(),
            refresh_token: "refresh".to_string(),
            app_id: "app".to_string(),
            secret_key: "secret".to_string(),
        };
        let json = serde_json::to_value(&creds).unwrap();
        assert_eq!(json["oa_id"], "123");
    }
}
