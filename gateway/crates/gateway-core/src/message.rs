//! Gateway message types — maps between OpenFang ChannelMessage and gateway domain.

use crate::types::{AccountId, ContactId, ConversationId, MessageDirection, TenantId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A message in the gateway, enriched with tenant/account context.
///
/// This wraps the OpenFang `ChannelMessage` with multi-tenant metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayMessage {
    pub id: Uuid,
    pub tenant_id: TenantId,
    pub account_id: AccountId,
    pub conversation_id: Option<ConversationId>,
    pub contact_id: Option<ContactId>,
    pub direction: MessageDirection,
    pub channel: String,
    pub content_type: String,
    pub content: String,
    pub platform_message_id: String,
    pub sender_platform_id: String,
    pub sender_display_name: String,
    pub metadata: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

impl GatewayMessage {
    /// Create a new inbound gateway message from an OpenFang ChannelMessage.
    pub fn from_channel_message(
        tenant_id: TenantId,
        account_id: AccountId,
        channel_msg: &openfang_channels::types::ChannelMessage,
    ) -> Self {
        let (content_type, content) = match &channel_msg.content {
            openfang_channels::types::ChannelContent::Text(t) => {
                ("text".to_string(), t.clone())
            }
            openfang_channels::types::ChannelContent::Image { url, caption } => {
                ("image".to_string(), serde_json::json!({
                    "url": url,
                    "caption": caption,
                }).to_string())
            }
            openfang_channels::types::ChannelContent::File { url, filename } => {
                ("file".to_string(), serde_json::json!({
                    "url": url,
                    "filename": filename,
                }).to_string())
            }
            openfang_channels::types::ChannelContent::Location { lat, lon } => {
                ("location".to_string(), serde_json::json!({
                    "lat": lat,
                    "lon": lon,
                }).to_string())
            }
            openfang_channels::types::ChannelContent::Command { name, args } => {
                ("command".to_string(), format!("/{name} {}", args.join(" ")))
            }
            openfang_channels::types::ChannelContent::Voice { url, duration_seconds } => {
                ("voice".to_string(), serde_json::json!({
                    "url": url,
                    "duration_seconds": duration_seconds,
                }).to_string())
            }
        };

        Self {
            id: Uuid::new_v4(),
            tenant_id,
            account_id,
            conversation_id: None,
            contact_id: None,
            direction: MessageDirection::Inbound,
            channel: format!("{:?}", channel_msg.channel).to_lowercase(),
            content_type,
            content,
            platform_message_id: channel_msg.platform_message_id.clone(),
            sender_platform_id: channel_msg.sender.platform_id.clone(),
            sender_display_name: channel_msg.sender.display_name.clone(),
            metadata: serde_json::to_value(&channel_msg.metadata).unwrap_or_default(),
            timestamp: channel_msg.timestamp,
        }
    }
}

/// RabbitMQ message envelope for publishing to queues.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueEnvelope {
    pub message: GatewayMessage,
    pub routing_key: String,
    pub reply_to: Option<String>,
}

impl QueueEnvelope {
    /// Create an inbound envelope (customer → system).
    pub fn inbound(msg: GatewayMessage, tenant_slug: &str) -> Self {
        let routing_key = format!("inbound.{}.{}", tenant_slug, msg.channel);
        Self {
            message: msg,
            routing_key,
            reply_to: None,
        }
    }

    /// Create an outbound envelope (system → customer).
    pub fn outbound(msg: GatewayMessage, tenant_slug: &str) -> Self {
        let routing_key = format!("outbound.{}.{}", tenant_slug, msg.channel);
        Self {
            message: msg,
            routing_key,
            reply_to: None,
        }
    }
}
