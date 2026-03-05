//! CRM Message Gateway — main entry point.

mod auth;
mod metrics;
mod rate_limit;
mod server;

use gateway_core::{
    account::AccountRegistry,
    bridge::GatewayBridge,
    message::QueueEnvelope,
    queue::MessageBroker,
    tenant::TenantManager,
};
use server::{api_router, AppState};
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    info!("CRM Message Gateway starting...");

    // ── Database ──
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://gateway:gateway@localhost:5432/gateway".to_string());

    let pool = PgPoolOptions::new()
        .max_connections(20)
        .connect(&database_url)
        .await?;

    info!("Connected to PostgreSQL");

    // Run migrations
    sqlx::migrate!("../../migrations").run(&pool).await?;
    info!("Database migrations applied");

    // ── RabbitMQ ──
    let amqp_url = std::env::var("RABBITMQ_URL")
        .unwrap_or_else(|_| "amqp://guest:guest@localhost:5672".to_string());

    let broker = match MessageBroker::connect(&amqp_url).await {
        Ok(b) => {
            info!("RabbitMQ connected");
            Some(Arc::new(b))
        }
        Err(e) => {
            tracing::warn!("RabbitMQ not available ({e}), running without queue");
            None
        }
    };

    // ── Initialize components ──
    let tenant_manager = TenantManager::new(pool.clone());
    let account_registry = AccountRegistry::new(pool.clone());
    let (bridge, mut inbound_rx) = GatewayBridge::new();

    let bridge = Arc::new(RwLock::new(bridge));

    // ── Inbound message processor ──
    // Receives messages from ALL channel adapters, publishes to RabbitMQ
    let broker_inbound = broker.clone();
    tokio::spawn(async move {
        while let Some(msg) = inbound_rx.recv().await {
            info!(
                tenant_id = %msg.tenant_id,
                account_id = %msg.account_id,
                channel = %msg.channel,
                sender = %msg.sender_platform_id,
                content_type = %msg.content_type,
                "⬅ Inbound message"
            );

            // Publish to RabbitMQ if available
            if let Some(ref broker) = broker_inbound {
                let envelope = QueueEnvelope::inbound(msg.clone(), "default");
                if let Err(e) = broker.publish_inbound(&envelope).await {
                    tracing::error!("Failed to publish to RabbitMQ: {e}");
                }

                // Publish CRM event
                let event = serde_json::json!({
                    "type": "message_received",
                    "tenant_id": msg.tenant_id.to_string(),
                    "account_id": msg.account_id.to_string(),
                    "channel": msg.channel,
                    "sender": msg.sender_platform_id,
                    "content": msg.content,
                    "timestamp": msg.timestamp.to_rfc3339(),
                });
                let _ = broker.publish_event("message_received", &event).await;
            }
        }
    });

    // ── Build API router ──
    let (drain, _shutdown_rx) = gateway_core::drain::DrainController::new();
    let state = Arc::new(AppState {
        tenant_manager,
        account_registry,
        bridge,
        broker,
        drain: Arc::new(drain),
        pool,
    });

    let app = api_router(state);

    // ── Start server ──
    let listen_addr = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let listener = tokio::net::TcpListener::bind(&listen_addr).await?;
    info!("CRM Message Gateway listening on {listen_addr}");
    info!("──────────────────────────────────────────");
    info!("  Health:   http://{listen_addr}/api/health");
    info!("  Metrics:  http://{listen_addr}/metrics");
    info!("  Tenants:  http://{listen_addr}/api/tenants");
    info!("  Bridge:   http://{listen_addr}/api/bridge/status");
    info!("──────────────────────────────────────────");

    axum::serve(listener, app).await?;

    Ok(())
}
