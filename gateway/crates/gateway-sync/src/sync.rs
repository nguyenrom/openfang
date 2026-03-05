//! Frappe CRM sync — publishes gateway events to RabbitMQ for Frappe consumption.

use serde::{Deserialize, Serialize};

/// Event types published to RabbitMQ for Frappe CRM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CrmEvent {
    /// New inbound message received.
    MessageReceived {
        tenant_id: String,
        account_id: String,
        conversation_id: String,
        sender_platform_id: String,
        sender_name: String,
        channel: String,
        content: String,
        timestamp: String,
    },
    /// Outbound message sent.
    MessageSent {
        tenant_id: String,
        account_id: String,
        conversation_id: String,
        recipient_platform_id: String,
        channel: String,
        content: String,
        timestamp: String,
    },
    /// New conversation started.
    ConversationOpened {
        tenant_id: String,
        conversation_id: String,
        contact_id: String,
        channel: String,
    },
    /// Conversation resolved/closed.
    ConversationClosed {
        tenant_id: String,
        conversation_id: String,
    },
    /// New contact discovered.
    ContactCreated {
        tenant_id: String,
        contact_id: String,
        platform_id: String,
        channel: String,
        display_name: String,
    },
}
