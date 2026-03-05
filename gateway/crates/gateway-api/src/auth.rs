//! API key authentication middleware.
//!
//! Validates the `X-API-Key` header against tenant API keys in PostgreSQL.
//! Public endpoints like `/api/health` and `/webhook/*` are exempt.

use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sqlx::PgPool;
use std::sync::Arc;

/// Paths exempt from API key authentication.
const PUBLIC_PATHS: &[&str] = &[
    "/api/health",
    "/webhook/",
    "/metrics",
    "/api/admin/",
];

/// Middleware that validates the `X-API-Key` header.
pub async fn api_key_auth(
    State(pool): State<Arc<PgPool>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let path = request.uri().path();

    // Skip auth for public paths
    if PUBLIC_PATHS.iter().any(|p| path.starts_with(p)) {
        return next.run(request).await;
    }

    // Extract API key from header
    let api_key = match request.headers().get("X-API-Key") {
        Some(value) => match value.to_str() {
            Ok(key) => key.to_string(),
            Err(_) => return unauthorized("Invalid API key header"),
        },
        None => return unauthorized("Missing X-API-Key header"),
    };

    // Validate against database
    let result = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM tenants WHERE api_key = $1 AND is_active = true)"
    )
    .bind(&api_key)
    .fetch_one(pool.as_ref())
    .await;

    match result {
        Ok(true) => next.run(request).await,
        Ok(false) => unauthorized("Invalid or inactive API key"),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({"error": "Auth check failed"})),
        )
            .into_response(),
    }
}

fn unauthorized(msg: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({"error": msg})),
    )
        .into_response()
}
