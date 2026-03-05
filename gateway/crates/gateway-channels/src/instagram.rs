//! Instagram Messaging API channel adapter.
//!
//! Implements the OpenFang `ChannelAdapter` trait for Instagram DM via Graph API.
//! Uses the same Meta platform as Messenger but with Instagram-specific endpoints.
//!
//! ## Instagram Messaging API Reference
//! - Send: POST https://graph.facebook.com/v18.0/me/messages (same as Messenger)
//! - Webhook object: "instagram" (vs "page" for Messenger)
//! - Requires Instagram Business Account linked to a Facebook Page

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

const GRAPH_API_BASE: &str = "https://graph.facebook.com/v18.0";

/// Instagram Messaging adapter.
pub struct InstagramAdapter {
    /// Page/Instagram access token.
    access_token: String,
    /// Verify token for webhook setup.
    verify_token: String,
    /// Instagram User ID.
    ig_user_id: String,
    /// Webhook port.
    webhook_port: u16,
    /// HTTP client.
    client: reqwest::Client,
    /// Shutdown signal.
    shutdown_tx: Arc<watch::Sender<bool>>,
    shutdown_rx: watch::Receiver<bool>,
}

impl InstagramAdapter {
    pub fn new(
        access_token: String,
        verify_token: String,
        ig_user_id: String,
        webhook_port: u16,
    ) -> Self {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Self {
            access_token,
            verify_token,
            ig_user_id,
            webhook_port,
            client: reqwest::Client::new(),
            shutdown_tx: Arc::new(shutdown_tx),
            shutdown_rx,
        }
    }

    /// Send a text message via Instagram Messaging API.
    async fn api_send_message(
        &self,
        recipient_id: &str,
        text: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let url = format!(
            "{}/me/messages?access_token={}",
            GRAPH_API_BASE, self.access_token
        );

        let body = serde_json::json!({
            "recipient": { "id": recipient_id },
            "message": { "text": text },
        });

        let resp = self.client.post(&url).json(&body).send().await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let resp_body = resp.text().await.unwrap_or_default();
            return Err(format!("Instagram Send API error {status}: {resp_body}").into());
        }

        Ok(())
    }
}

/// Parse an Instagram webhook entry into ChannelMessages.
fn parse_instagram_entry(entry: &serde_json::Value) -> Vec<ChannelMessage> {
    let mut messages = Vec::new();

    let messaging = match entry["messaging"].as_array() {
        Some(arr) => arr,
        None => return messages,
    };

    for event in messaging {
        let message = match event.get("message") {
            Some(m) => m,
            None => continue,
        };

        // Skip echo messages
        if message["is_echo"].as_bool().unwrap_or(false) {
            continue;
        }

        let text = match message["text"].as_str() {
            Some(t) if !t.is_empty() => t,
            _ => continue,
        };

        let sender_id = event["sender"]["id"].as_str().unwrap_or("").to_string();
        let msg_id = message["mid"].as_str().unwrap_or("").to_string();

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

        messages.push(ChannelMessage {
            channel: ChannelType::Custom("instagram".to_string()),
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
        });
    }

    messages
}

#[async_trait]
impl ChannelAdapter for InstagramAdapter {
    fn name(&self) -> &str {
        "instagram"
    }

    fn channel_type(&self) -> ChannelType {
        ChannelType::Custom("instagram".to_string())
    }

    async fn start(
        &self,
    ) -> Result<Pin<Box<dyn Stream<Item = ChannelMessage> + Send>>, Box<dyn std::error::Error>>
    {
        let (tx, rx) = mpsc::channel::<ChannelMessage>(256);
        let port = self.webhook_port;
        let verify_token = self.verify_token.clone();
        let mut shutdown_rx = self.shutdown_rx.clone();

        tokio::spawn(async move {
            let verify_token = Arc::new(verify_token);
            let tx = Arc::new(tx);

            let app = axum::Router::new().route(
                "/webhook",
                axum::routing::get({
                    let vt = Arc::clone(&verify_token);
                    move |query: axum::extract::Query<HashMap<String, String>>| {
                        let vt = Arc::clone(&vt);
                        async move {
                            let mode = query.get("hub.mode").map(|s| s.as_str()).unwrap_or("");
                            let token = query.get("hub.verify_token").map(|s| s.as_str()).unwrap_or("");
                            let challenge = query.get("hub.challenge").cloned().unwrap_or_default();

                            if mode == "subscribe" && token == vt.as_str() {
                                info!("Instagram webhook verified");
                                (axum::http::StatusCode::OK, challenge)
                            } else {
                                warn!("Instagram webhook verification failed");
                                (axum::http::StatusCode::FORBIDDEN, String::new())
                            }
                        }
                    }
                })
                .post({
                    let tx = Arc::clone(&tx);
                    move |body: axum::extract::Json<serde_json::Value>| {
                        let tx = Arc::clone(&tx);
                        async move {
                            let object = body.0["object"].as_str().unwrap_or("");
                            if object != "instagram" {
                                return axum::http::StatusCode::OK;
                            }

                            if let Some(entries) = body.0["entry"].as_array() {
                                for entry in entries {
                                    let msgs = parse_instagram_entry(entry);
                                    for msg in msgs {
                                        let _ = tx.send(msg).await;
                                    }
                                }
                            }

                            axum::http::StatusCode::OK
                        }
                    }
                }),
            );

            let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
            info!("Instagram webhook server listening on {addr}");

            let listener = match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    warn!("Instagram webhook bind failed: {e}");
                    return;
                }
            };

            let server = axum::serve(listener, app);

            tokio::select! {
                result = server => {
                    if let Err(e) = result {
                        warn!("Instagram webhook server error: {e}");
                    }
                }
                _ = shutdown_rx.changed() => {
                    info!("Instagram adapter shutting down");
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
    fn test_instagram_adapter_creation() {
        let adapter = InstagramAdapter::new(
            "token".to_string(),
            "verify".to_string(),
            "ig-123".to_string(),
            9200,
        );
        assert_eq!(adapter.name(), "instagram");
    }

    #[test]
    fn test_parse_instagram_text_message() {
        let entry = serde_json::json!({
            "id": "ig-page-id",
            "messaging": [{
                "sender": { "id": "ig-user-123" },
                "recipient": { "id": "ig-page-456" },
                "timestamp": 1709640000000_u64,
                "message": {
                    "mid": "mid.ig.123",
                    "text": "Hello from Instagram!"
                }
            }]
        });

        let msgs = parse_instagram_entry(&entry);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].sender.platform_id, "ig-user-123");
    }

    #[test]
    fn test_parse_instagram_skips_echo() {
        let entry = serde_json::json!({
            "messaging": [{
                "sender": { "id": "page" },
                "message": { "mid": "m1", "text": "echo", "is_echo": true }
            }]
        });
        assert!(parse_instagram_entry(&entry).is_empty());
    }
}
