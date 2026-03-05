//! Core types for the multi-tenant message gateway.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Unique identifier for a tenant.
pub type TenantId = Uuid;

/// Unique identifier for a channel account.
pub type AccountId = Uuid;

/// Unique identifier for a conversation.
pub type ConversationId = Uuid;

/// Unique identifier for a contact.
pub type ContactId = Uuid;

/// Supported channel types in the gateway.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GatewayChannel {
    Messenger,
    Instagram,
    Zalo,
    WhatsApp,
    Viber,
    Telegram,
    /// Custom/future channels.
    Custom(String),
}

impl std::fmt::Display for GatewayChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Messenger => write!(f, "messenger"),
            Self::Instagram => write!(f, "instagram"),
            Self::Zalo => write!(f, "zalo"),
            Self::WhatsApp => write!(f, "whatsapp"),
            Self::Viber => write!(f, "viber"),
            Self::Telegram => write!(f, "telegram"),
            Self::Custom(s) => write!(f, "{s}"),
        }
    }
}

/// Status of a channel account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    /// Account is active and processing messages.
    Active,
    /// Account is configured but not running.
    Inactive,
    /// Account encountered an error.
    Error,
    /// Account credentials are being validated.
    Validating,
}

impl Default for AccountStatus {
    fn default() -> Self {
        Self::Inactive
    }
}

/// Direction of a message in the gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageDirection {
    /// Message received from the platform (customer → agent).
    Inbound,
    /// Message sent to the platform (agent → customer).
    Outbound,
}

/// Status of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationStatus {
    /// New conversation, not yet assigned.
    Open,
    /// Assigned to a CRM agent.
    Assigned,
    /// Resolved but can be reopened.
    Resolved,
    /// Permanently closed.
    Closed,
}

impl Default for ConversationStatus {
    fn default() -> Self {
        Self::Open
    }
}

/// Metadata for gateway-level events.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayEvent {
    pub id: Uuid,
    pub tenant_id: TenantId,
    pub event_type: String,
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}
