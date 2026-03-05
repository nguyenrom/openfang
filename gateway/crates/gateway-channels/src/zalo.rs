//! Zalo Official Account (OA) channel adapter.
//!
//! Implements the OpenFang `ChannelAdapter` trait for Zalo OA API v3.
//! This adapter is NOT in upstream OpenFang — built specifically for the gateway.
//!
//! ## Zalo OA API Reference
//! - Send message: POST https://openapi.zalo.me/v3.0/oa/message/cs
//! - Webhook: Zalo sends events to registered webhook URL
//! - Auth: OA Access Token (refresh every 90 days via refresh_token)

use async_trait::async_trait;
use chrono::Utc;
use futures::Stream;
use openfang_channels::types::{
    ChannelAdapter, ChannelContent, ChannelMessage, ChannelType, ChannelUser,
};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

const ZALO_API_BASE: &str = "https://openapi.zalo.me/v3.0/oa";

/// Zalo OA adapter implementing OpenFang's ChannelAdapter trait.
pub struct ZaloAdapter {
    /// OA Access Token for API calls.
    access_token: String,
    /// OA ID for identifying the official account.
    oa_id: String,
    /// Port for the inbound webhook HTTP server.
    webhook_port: u16,
    /// HTTP client.
    client: reqwest::Client,
    /// Shutdown signal.
    shutdown_tx: Arc<watch::Sender<bool>>,
    shutdown_rx: watch::Receiver<bool>,
}

impl ZaloAdapter {
    /// Create a new Zalo OA adapter.
    pub fn new(oa_id: String, access_token: String, webhook_port: u16) -> Self {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Self {
            access_token,
            oa_id,
            webhook_port,
            client: reqwest::Client::new(),
            shutdown_tx: Arc::new(shutdown_tx),
            shutdown_rx,
        }
    }

    /// Send a text message to a Zalo user via the OA API.
    async fn api_send_message(
        &self,
        user_id: &str,
        text: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let url = format!("{ZALO_API_BASE}/message/cs");

        let body = serde_json::json!({
            "recipient": {
                "user_id": user_id,
            },
            "message": {
                "text": text,
            }
        });

        let resp = self
            .client
            .post(&url)
            .header("access_token", &self.access_token)
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let resp_body = resp.text().await.unwrap_or_default();
            return Err(format!("Zalo Send API error {status}: {resp_body}").into());
        }

        let result: serde_json::Value = resp.json().await?;
        if result["error"].as_i64().unwrap_or(0) != 0 {
            let msg = result["message"].as_str().unwrap_or("Unknown error");
            return Err(format!("Zalo API error: {msg}").into());
        }

        Ok(())
    }
}

/// Parse a Zalo webhook event into a ChannelMessage.
fn parse_zalo_event(event: &serde_json::Value) -> Option<ChannelMessage> {
    let event_name = event["event_name"].as_str()?;

    // Only handle user_send_text events
    if event_name != "user_send_text" {
        return None;
    }

    let sender_id = event["sender"]["id"].as_str()?.to_string();
    let text = event["message"]["text"].as_str()?;

    if text.is_empty() {
        return None;
    }

    let msg_id = event["message"]["msg_id"].as_str().unwrap_or("").to_string();
    let timestamp = event["timestamp"]
        .as_str()
        .and_then(|t| t.parse::<i64>().ok())
        .unwrap_or(0);

    let content = if text.starts_with('/') {
        let parts: Vec<&str> = text.splitn(2, ' ').collect();
        let cmd_name = parts[0].trim_start_matches('/');
        let args: Vec<String> = parts
            .get(1)
            .map(|a| a.split_whitespace().map(String::from).collect())
            .unwrap_or_default();
        ChannelContent::Command {
            name: cmd_name.to_string(),
            args,
        }
    } else {
        ChannelContent::Text(text.to_string())
    };

    let mut metadata = HashMap::new();
    metadata.insert(
        "sender_id".to_string(),
        serde_json::Value::String(sender_id.clone()),
    );
    metadata.insert(
        "timestamp".to_string(),
        serde_json::Value::Number(serde_json::Number::from(timestamp)),
    );

    Some(ChannelMessage {
        channel: ChannelType::Custom("zalo".to_string()),
        platform_message_id: msg_id,
        sender: ChannelUser {
            platform_id: sender_id,
            display_name: String::new(),
            openfang_user: None,
        },
        content,
        target_agent: None,
        timestamp: Utc::now(),
        is_group: false,
        thread_id: None,
        metadata,
    })
}

#[async_trait]
impl ChannelAdapter for ZaloAdapter {
    fn name(&self) -> &str {
        "zalo"
    }

    fn channel_type(&self) -> ChannelType {
        ChannelType::Custom("zalo".to_string())
    }

    async fn start(
        &self,
    ) -> Result<Pin<Box<dyn Stream<Item = ChannelMessage> + Send>>, Box<dyn std::error::Error>>
    {
        let (tx, rx) = mpsc::channel::<ChannelMessage>(256);
        let port = self.webhook_port;
        let mut shutdown_rx = self.shutdown_rx.clone();

        tokio::spawn(async move {
            let tx = Arc::new(tx);

            let app = axum::Router::new().route(
                "/webhook",
                axum::routing::post({
                    let tx = Arc::clone(&tx);
                    move |body: axum::extract::Json<serde_json::Value>| {
                        let tx = Arc::clone(&tx);
                        async move {
                            if let Some(msg) = parse_zalo_event(&body.0) {
                                let _ = tx.send(msg).await;
                            }
                            axum::http::StatusCode::OK
                        }
                    }
                }),
            );

            let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
            info!("Zalo OA webhook server listening on {addr}");

            let listener = match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    warn!("Zalo webhook bind failed: {e}");
                    return;
                }
            };

            let server = axum::serve(listener, app);

            tokio::select! {
                result = server => {
                    if let Err(e) = result {
                        warn!("Zalo webhook server error: {e}");
                    }
                }
                _ = shutdown_rx.changed() => {
                    info!("Zalo adapter shutting down");
                }
            }
        });

        Ok(Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx)))
    }

    async fn send(
        &self,
        user: &ChannelUser,
        content: ChannelContent,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match content {
            ChannelContent::Text(text) => {
                self.api_send_message(&user.platform_id, &text).await?;
            }
            _ => {
                self.api_send_message(&user.platform_id, "(Unsupported content type)")
                    .await?;
            }
        }
        Ok(())
    }

    async fn stop(&self) -> Result<(), Box<dyn std::error::Error>> {
        let _ = self.shutdown_tx.send(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_zalo_adapter_creation() {
        let adapter = ZaloAdapter::new("oa123".to_string(), "token".to_string(), 9100);
        assert_eq!(adapter.name(), "zalo");
        assert_eq!(adapter.channel_type(), ChannelType::Custom("zalo".to_string()));
    }

    #[test]
    fn test_parse_zalo_text_message() {
        let event = serde_json::json!({
            "event_name": "user_send_text",
            "sender": { "id": "user-zalo-123" },
            "message": {
                "msg_id": "msg-001",
                "text": "Xin chào"
            },
            "timestamp": "1709640000000"
        });

        let msg = parse_zalo_event(&event).unwrap();
        assert_eq!(msg.sender.platform_id, "user-zalo-123");
        assert!(matches!(msg.content, ChannelContent::Text(ref t) if t == "Xin chào"));
    }

    #[test]
    fn test_parse_zalo_command() {
        let event = serde_json::json!({
            "event_name": "user_send_text",
            "sender": { "id": "user-1" },
            "message": { "msg_id": "m1", "text": "/help" },
            "timestamp": "0"
        });

        let msg = parse_zalo_event(&event).unwrap();
        assert!(matches!(msg.content, ChannelContent::Command { ref name, .. } if name == "help"));
    }

    #[test]
    fn test_parse_zalo_non_text_event() {
        let event = serde_json::json!({
            "event_name": "follow",
            "follower": { "id": "user-1" }
        });
        assert!(parse_zalo_event(&event).is_none());
    }
}
