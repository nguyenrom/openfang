//! Tenant Router — consistent hashing + Redis assignment registry.
//!
//! Determines which gateway pod handles which tenant. Supports:
//! - Consistent hash ring for initial placement
//! - Redis-backed assignment registry with heartbeats
//! - Atomic tenant claiming (prevents split-brain)
//! - Tenant lease with TTL for automatic failover

use redis::AsyncCommands;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tracing::{info, warn};
use uuid::Uuid;

/// Tenant-to-pod mapping stored in Redis.
const TENANT_PREFIX: &str = "gw:tenant";
const POD_PREFIX: &str = "gw:pod";
const HEARTBEAT_TTL_SECS: u64 = 30;
const LEASE_TTL_SECS: u64 = 60;

/// Identifies this gateway pod instance.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PodId(pub String);

impl PodId {
    pub fn from_env() -> Self {
        let name = std::env::var("POD_NAME")
            .unwrap_or_else(|_| format!("gateway-{}", &Uuid::new_v4().to_string()[..8]));
        Self(name)
    }
}

impl std::fmt::Display for PodId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Consistent hash ring for deterministic tenant→pod routing.
struct HashRing {
    nodes: Vec<PodId>,
    virtual_nodes: usize,
}

impl HashRing {
    fn new(virtual_nodes: usize) -> Self {
        Self {
            nodes: Vec::new(),
            virtual_nodes,
        }
    }

    fn add_node(&mut self, pod: PodId) {
        self.nodes.push(pod);
        self.nodes.sort_by_key(|p| Self::hash_key(&p.0));
    }

    fn remove_node(&mut self, pod: &PodId) {
        self.nodes.retain(|p| p != pod);
    }

    fn get_node(&self, key: &str) -> Option<&PodId> {
        if self.nodes.is_empty() {
            return None;
        }
        let hash = Self::hash_key(key);
        let idx = match self.nodes.binary_search_by_key(&hash, |p| Self::hash_key(&p.0)) {
            Ok(i) | Err(i) => i % self.nodes.len(),
        };
        Some(&self.nodes[idx])
    }

    fn hash_key(key: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        hasher.finish()
    }
}

/// Tenant router with Redis-backed assignment and consistent hashing.
pub struct TenantRouter {
    pod_id: PodId,
    redis: redis::aio::ConnectionManager,
    ring: tokio::sync::RwLock<HashRing>,
}

impl TenantRouter {
    /// Create a new tenant router.
    pub async fn new(
        pod_id: PodId,
        redis_url: &str,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let client = redis::Client::open(redis_url)?;
        let redis = redis::aio::ConnectionManager::new(client).await?;

        let router = Self {
            pod_id,
            redis,
            ring: tokio::sync::RwLock::new(HashRing::new(150)),
        };

        info!(pod = %router.pod_id, "Tenant router initialized");
        Ok(router)
    }

    /// Register this pod in the cluster and start heartbeat.
    pub async fn register_pod(&self) -> Result<(), Box<dyn std::error::Error>> {
        let key = format!("{POD_PREFIX}:{}", self.pod_id);
        let mut conn = self.redis.clone();
        conn.set_ex::<_, _, ()>(&key, "alive", HEARTBEAT_TTL_SECS).await?;

        // Add self to hash ring
        {
            let mut ring = self.ring.write().await;
            ring.add_node(self.pod_id.clone());
        }

        // Discover other pods
        self.discover_pods().await?;

        info!(pod = %self.pod_id, "Pod registered in cluster");
        Ok(())
    }

    /// Send heartbeat — call every 10s.
    pub async fn heartbeat(&self) -> Result<(), Box<dyn std::error::Error>> {
        let key = format!("{POD_PREFIX}:{}", self.pod_id);
        let mut conn = self.redis.clone();
        conn.set_ex::<_, _, ()>(&key, "alive", HEARTBEAT_TTL_SECS).await?;
        Ok(())
    }

    /// Discover active pods and update hash ring.
    pub async fn discover_pods(&self) -> Result<Vec<PodId>, Box<dyn std::error::Error>> {
        let mut conn = self.redis.clone();
        let keys: Vec<String> = redis::cmd("KEYS")
            .arg(format!("{POD_PREFIX}:*"))
            .query_async(&mut conn)
            .await?;

        let mut ring = self.ring.write().await;
        *ring = HashRing::new(150);

        let pods: Vec<PodId> = keys
            .into_iter()
            .filter_map(|k| k.strip_prefix(&format!("{POD_PREFIX}:")).map(|s| PodId(s.to_string())))
            .collect();

        for pod in &pods {
            ring.add_node(pod.clone());
        }

        Ok(pods)
    }

    /// Try to claim a tenant for this pod. Returns true if successful.
    ///
    /// Uses SET NX (atomic) to prevent two pods from claiming the same tenant.
    pub async fn claim_tenant(&self, tenant_slug: &str) -> Result<bool, Box<dyn std::error::Error>> {
        let key = format!("{TENANT_PREFIX}:{tenant_slug}");
        let mut conn = self.redis.clone();

        // Atomic SET NX EX
        let result: bool = redis::cmd("SET")
            .arg(&key)
            .arg(&self.pod_id.0)
            .arg("NX")
            .arg("EX")
            .arg(LEASE_TTL_SECS)
            .query_async(&mut conn)
            .await
            .unwrap_or(false);

        if result {
            // Track which tenants this pod owns
            let pod_tenants_key = format!("{POD_PREFIX}:{}:tenants", self.pod_id);
            conn.sadd::<_, _, ()>(&pod_tenants_key, tenant_slug).await?;
            info!(tenant = tenant_slug, pod = %self.pod_id, "Tenant claimed");
        }

        Ok(result)
    }

    /// Release a tenant claim (e.g., during drain).
    pub async fn release_tenant(&self, tenant_slug: &str) -> Result<(), Box<dyn std::error::Error>> {
        let key = format!("{TENANT_PREFIX}:{tenant_slug}");
        let mut conn = self.redis.clone();

        // Only release if we own it
        let owner: Option<String> = conn.get(&key).await?;
        if owner.as_deref() == Some(&self.pod_id.0) {
            conn.del::<_, ()>(&key).await?;
            let pod_tenants_key = format!("{POD_PREFIX}:{}:tenants", self.pod_id);
            conn.srem::<_, _, ()>(&pod_tenants_key, tenant_slug).await?;
            info!(tenant = tenant_slug, pod = %self.pod_id, "Tenant released");
        }

        Ok(())
    }

    /// Renew lease for all owned tenants.
    pub async fn renew_leases(&self) -> Result<(), Box<dyn std::error::Error>> {
        let pod_tenants_key = format!("{POD_PREFIX}:{}:tenants", self.pod_id);
        let mut conn = self.redis.clone();
        let tenants: Vec<String> = conn.smembers(&pod_tenants_key).await.unwrap_or_default();

        for slug in tenants {
            let key = format!("{TENANT_PREFIX}:{slug}");
            conn.expire::<_, ()>(&key, LEASE_TTL_SECS as i64).await?;
        }

        Ok(())
    }

    /// Get which pod owns a tenant.
    pub async fn get_owner(&self, tenant_slug: &str) -> Result<Option<PodId>, Box<dyn std::error::Error>> {
        let key = format!("{TENANT_PREFIX}:{tenant_slug}");
        let mut conn = self.redis.clone();
        let owner: Option<String> = conn.get(&key).await?;
        Ok(owner.map(PodId))
    }

    /// Check if this pod owns the tenant.
    pub async fn is_mine(&self, tenant_slug: &str) -> bool {
        self.get_owner(tenant_slug)
            .await
            .ok()
            .flatten()
            .map(|p| p == self.pod_id)
            .unwrap_or(false)
    }

    /// Get all tenants owned by this pod.
    pub async fn my_tenants(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let pod_tenants_key = format!("{POD_PREFIX}:{}:tenants", self.pod_id);
        let mut conn = self.redis.clone();
        let tenants: Vec<String> = conn.smembers(&pod_tenants_key).await.unwrap_or_default();
        Ok(tenants)
    }

    /// Release all tenants (used during drain/shutdown).
    pub async fn release_all(&self) -> Result<(), Box<dyn std::error::Error>> {
        let tenants = self.my_tenants().await?;
        for slug in tenants {
            self.release_tenant(&slug).await?;
        }
        info!(pod = %self.pod_id, "All tenants released");
        Ok(())
    }

    /// Scan for orphaned tenants (owner pod dead) and claim them.
    pub async fn claim_orphans(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        // Orphaned = tenant key expired (pod heartbeat failed, lease expired)
        // This is handled automatically by Redis TTL expiration.
        // This method is for proactive scanning.
        let mut conn = self.redis.clone();
        let mut claimed = Vec::new();

        // Get all tenants from DB that are active but unclaimed in Redis
        // The caller should provide the list of active tenant slugs
        // For now, this is a no-op — orphan detection happens via Redis TTL
        
        Ok(claimed)
    }

    /// Get the pod ID.
    pub fn pod_id(&self) -> &PodId {
        &self.pod_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hash_ring() {
        let mut ring = HashRing::new(150);
        ring.add_node(PodId("gw-0".into()));
        ring.add_node(PodId("gw-1".into()));
        ring.add_node(PodId("gw-2".into()));

        // Deterministic mapping
        let pod1 = ring.get_node("tenant-abc").unwrap().clone();
        let pod2 = ring.get_node("tenant-abc").unwrap().clone();
        assert_eq!(pod1, pod2);
    }

    #[test]
    fn test_pod_id_from_string() {
        let pod = PodId("gateway-0".to_string());
        assert_eq!(pod.to_string(), "gateway-0");
    }
}
