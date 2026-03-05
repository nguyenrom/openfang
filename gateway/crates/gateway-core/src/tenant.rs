//! Tenant management — CRUD and lifecycle for tenants.

use crate::error::{GatewayError, GatewayResult};
use crate::types::TenantId;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// A tenant in the multi-tenant gateway.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Tenant {
    pub id: TenantId,
    pub name: String,
    pub slug: String,
    pub plan: String,
    pub api_key: String,
    pub settings: serde_json::Value,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Request to create a new tenant.
#[derive(Debug, Deserialize)]
pub struct CreateTenantRequest {
    pub name: String,
    pub slug: String,
    pub plan: Option<String>,
}

/// Manages tenant lifecycle and persistence.
pub struct TenantManager {
    pool: PgPool,
}

impl TenantManager {
    /// Create a new tenant manager backed by PostgreSQL.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Create a new tenant.
    pub async fn create(&self, req: CreateTenantRequest) -> GatewayResult<Tenant> {
        let id = Uuid::new_v4();
        let api_key = format!("gw_{}", Uuid::new_v4().to_string().replace('-', ""));
        let plan = req.plan.unwrap_or_else(|| "free".to_string());

        let tenant = sqlx::query_as::<_, Tenant>(
            r#"
            INSERT INTO tenants (id, name, slug, plan, api_key, settings, is_active, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, '{}', true, NOW(), NOW())
            RETURNING *
            "#,
        )
        .bind(id)
        .bind(&req.name)
        .bind(&req.slug)
        .bind(&plan)
        .bind(&api_key)
        .fetch_one(&self.pool)
        .await?;

        tracing::info!(tenant_id = %id, slug = %req.slug, "Tenant created");
        Ok(tenant)
    }

    /// Get a tenant by ID.
    pub async fn get(&self, id: TenantId) -> GatewayResult<Tenant> {
        sqlx::query_as::<_, Tenant>("SELECT * FROM tenants WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(GatewayError::TenantNotFound(id))
    }

    /// Get a tenant by API key.
    pub async fn get_by_api_key(&self, api_key: &str) -> GatewayResult<Tenant> {
        sqlx::query_as::<_, Tenant>("SELECT * FROM tenants WHERE api_key = $1 AND is_active = true")
            .bind(api_key)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(GatewayError::AuthError("Invalid API key".to_string()))
    }

    /// List all active tenants.
    pub async fn list_active(&self) -> GatewayResult<Vec<Tenant>> {
        let tenants =
            sqlx::query_as::<_, Tenant>("SELECT * FROM tenants WHERE is_active = true ORDER BY created_at")
                .fetch_all(&self.pool)
                .await?;
        Ok(tenants)
    }

    /// Deactivate a tenant (soft delete).
    pub async fn deactivate(&self, id: TenantId) -> GatewayResult<()> {
        let result = sqlx::query("UPDATE tenants SET is_active = false, updated_at = NOW() WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;

        if result.rows_affected() == 0 {
            return Err(GatewayError::TenantNotFound(id));
        }

        tracing::info!(tenant_id = %id, "Tenant deactivated");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_tenant_request_deserialize() {
        let json = r#"{"name": "Company A", "slug": "company-a"}"#;
        let req: CreateTenantRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.name, "Company A");
        assert_eq!(req.slug, "company-a");
        assert!(req.plan.is_none());
    }

    #[test]
    fn test_tenant_serialization() {
        let tenant = Tenant {
            id: Uuid::new_v4(),
            name: "Test".to_string(),
            slug: "test".to_string(),
            plan: "free".to_string(),
            api_key: "gw_abc123".to_string(),
            settings: serde_json::json!({}),
            is_active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let json = serde_json::to_string(&tenant).unwrap();
        assert!(json.contains("test"));
    }
}
