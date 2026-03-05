//! Gateway Core — Multi-tenant message gateway engine.
//!
//! Reuses `openfang-channels` adapters (Messenger, WhatsApp, Viber, etc.)
//! and adds multi-tenant, multi-account management on top.

pub mod account;
pub mod bridge;
pub mod drain;
pub mod error;
pub mod message;
pub mod outbox;
pub mod queue;
pub mod router;
pub mod tenant;
pub mod types;
pub mod vault;
