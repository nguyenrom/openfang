//! REST API server for the CRM Message Gateway.
//!
//! Provides endpoints for CRM systems (like Frappe) to:
//! - Manage tenants and channel accounts
//! - Send/receive messages
//! - Query conversations and contacts
//! - Monitor adapter health

use crate::auth::api_key_auth;
use crate::metrics;
use axum::{
    extract::{Json, Path, State},
    http::StatusCode,
    middleware,
    response::IntoResponse,
    routing::{delete, get, post, put},
    Router,
};
use gateway_core::{
    account::{AccountRegistry, CreateAccountRequest},
    bridge::GatewayBridge,
    queue::MessageBroker,
    tenant::{CreateTenantRequest, TenantManager},
    types::AccountStatus,
};
use serde::Deserialize;
use sqlx::PgPool;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

/// Shared application state.
pub struct AppState {
    pub tenant_manager: TenantManager,
    pub account_registry: AccountRegistry,
    pub bridge: Arc<RwLock<GatewayBridge>>,
    pub broker: Option<Arc<MessageBroker>>,
    pub drain: Arc<gateway_core::drain::DrainController>,
    pub pool: PgPool,
}

/// Build the API router.
pub fn api_router(state: Arc<AppState>) -> Router {
    let pool = Arc::new(state.pool.clone());

    Router::new()
        // Health + Metrics (public)
        .route("/api/health", get(health))
        .route("/metrics", get(prometheus_metrics))
        // Webhooks (public — platforms send here)
        .route("/webhook/{channel}/{account_id}", post(handle_webhook))
        // Admin (internal)
        .route("/api/admin/drain", post(admin_drain))
        // Tenants
        .route("/api/tenants", get(list_tenants).post(create_tenant))
        .route("/api/tenants/{tenant_id}", get(get_tenant))
        .route("/api/tenants/{tenant_id}/deactivate", post(deactivate_tenant))
        // Channel Accounts
        .route(
            "/api/tenants/{tenant_id}/accounts",
            get(list_accounts).post(create_account),
        )
        .route("/api/accounts/{account_id}", get(get_account).delete(delete_account))
        .route("/api/accounts/{account_id}/start", post(start_account))
        .route("/api/accounts/{account_id}/stop", post(stop_account))
        // Messaging
        .route("/api/accounts/{account_id}/send", post(send_message))
        // Bridge status
        .route("/api/bridge/status", get(bridge_status))
        .route("/api/bridge/adapters", get(list_running_adapters))
        // Auth middleware
        .layer(middleware::from_fn_with_state(pool, api_key_auth))
        .with_state(state)
}

// ── Health ──

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "service": "crm-message-gateway",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

// ── Tenants ──

async fn list_tenants(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match state.tenant_manager.list_active().await {
        Ok(tenants) => (StatusCode::OK, Json(serde_json::to_value(tenants).unwrap())),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn create_tenant(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateTenantRequest>,
) -> impl IntoResponse {
    match state.tenant_manager.create(req).await {
        Ok(tenant) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(tenant).unwrap()),
        ),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn get_tenant(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.tenant_manager.get(tenant_id).await {
        Ok(tenant) => (StatusCode::OK, Json(serde_json::to_value(tenant).unwrap())),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn deactivate_tenant(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.tenant_manager.deactivate(tenant_id).await {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({"status": "deactivated"}))),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

// ── Channel Accounts ──

async fn list_accounts(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.account_registry.list_by_tenant(tenant_id).await {
        Ok(accounts) => (StatusCode::OK, Json(serde_json::to_value(accounts).unwrap())),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn create_account(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<Uuid>,
    Json(req): Json<CreateAccountRequest>,
) -> impl IntoResponse {
    match state.account_registry.create(tenant_id, req).await {
        Ok(account) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(account).unwrap()),
        ),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn get_account(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.account_registry.get(account_id).await {
        Ok(account) => (StatusCode::OK, Json(serde_json::to_value(account).unwrap())),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

async fn delete_account(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<Uuid>,
) -> impl IntoResponse {
    // Stop adapter first if running
    {
        let bridge = state.bridge.read().await;
        if bridge.is_running(&account_id) {
            let _ = bridge.stop_adapter(account_id).await;
        }
    }

    match state.account_registry.delete(account_id).await {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({"status": "deleted"}))),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

// ── Adapter Lifecycle ──

async fn start_account(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<Uuid>,
) -> impl IntoResponse {
    let account = match state.account_registry.get(account_id).await {
        Ok(a) => a,
        Err(e) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": e.to_string()})),
            )
        }
    };

    let bridge = state.bridge.read().await;
    let result = match account.channel_type.as_str() {
        "messenger" => bridge.start_messenger(account.tenant_id, &account).await,
        "whatsapp" => bridge.start_whatsapp(account.tenant_id, &account).await,
        "viber" => bridge.start_viber(account.tenant_id, &account).await,
        other => Err(gateway_core::error::GatewayError::ChannelError(format!(
            "Channel type '{other}' start not yet implemented"
        ))),
    };

    match result {
        Ok(()) => {
            let _ = state
                .account_registry
                .set_status(account_id, AccountStatus::Active)
                .await;
            (StatusCode::OK, Json(serde_json::json!({"status": "started"})))
        }
        Err(e) => {
            let _ = state
                .account_registry
                .set_status(account_id, AccountStatus::Error)
                .await;
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )
        }
    }
}

async fn stop_account(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<Uuid>,
) -> impl IntoResponse {
    let bridge = state.bridge.read().await;
    let _ = bridge.stop_adapter(account_id).await;
    let _ = state
        .account_registry
        .set_status(account_id, AccountStatus::Inactive)
        .await;
    (StatusCode::OK, Json(serde_json::json!({"status": "stopped"})))
}

// ── Messaging ──

/// Send a message request body.
#[derive(Debug, Deserialize)]
pub struct SendMessageRequest {
    pub recipient_platform_id: String,
    pub text: String,
}

async fn send_message(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<Uuid>,
    Json(req): Json<SendMessageRequest>,
) -> impl IntoResponse {
    let bridge = state.bridge.read().await;
    match bridge
        .send_message(account_id, &req.recipient_platform_id, &req.text)
        .await
    {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({"status": "sent"}))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        ),
    }
}

// ── Bridge Status ──

async fn bridge_status(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let bridge = state.bridge.read().await;
    Json(serde_json::json!({
        "running_adapters": bridge.adapter_count(),
    }))
}

async fn list_running_adapters(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let bridge = state.bridge.read().await;
    let adapters: Vec<serde_json::Value> = bridge
        .running_accounts()
        .into_iter()
        .map(|(tenant_id, account_id, name)| {
            serde_json::json!({
                "tenant_id": tenant_id,
                "account_id": account_id,
                "adapter_name": name,
            })
        })
        .collect();
    Json(serde_json::json!({ "adapters": adapters }))
}

// ── Webhook Handler (inbound from platforms) ──

async fn handle_webhook(
    State(_state): State<Arc<AppState>>,
    Path((_channel, _account_id)): Path<(String, String)>,
    Json(_body): Json<serde_json::Value>,
) -> impl IntoResponse {
    // TODO: Route webhook to the correct adapter instance
    StatusCode::OK
}

// ── Prometheus Metrics ──

async fn prometheus_metrics() -> impl IntoResponse {
    (
        StatusCode::OK,
        [("content-type", "text/plain; version=0.0.4")],
        metrics::encode_metrics(),
    )
}

// ── Admin Drain (K8s preStop hook) ──

async fn admin_drain(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let drain = state.drain.clone();
    let bridge = state.bridge.clone();

    // Spawn drain in background so the HTTP response returns immediately
    tokio::spawn(async move {
        drain
            .drain(&bridge, None, std::time::Duration::from_secs(10))
            .await;
    });

    Json(serde_json::json!({"status": "draining"}))
}
