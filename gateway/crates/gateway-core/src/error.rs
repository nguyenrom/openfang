//! Error types for the gateway.

use thiserror::Error;
use uuid::Uuid;

/// Core gateway error type.
#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("Tenant not found: {0}")]
    TenantNotFound(Uuid),

    #[error("Account not found: {0}")]
    AccountNotFound(Uuid),

    #[error("Channel adapter error: {0}")]
    ChannelError(String),

    #[error("Database error: {0}")]
    DatabaseError(#[from] sqlx::Error),

    #[error("Queue error: {0}")]
    QueueError(String),

    #[error("Configuration error: {0}")]
    ConfigError(String),

    #[error("Authentication failed: {0}")]
    AuthError(String),

    #[error("Rate limit exceeded for {0}")]
    RateLimited(String),

    #[error("Account already exists: {channel} for tenant {tenant_id}")]
    AccountExists {
        tenant_id: Uuid,
        channel: String,
    },

    #[error("Internal error: {0}")]
    Internal(#[from] anyhow::Error),
}

/// Result type alias for gateway operations.
pub type GatewayResult<T> = Result<T, GatewayError>;
