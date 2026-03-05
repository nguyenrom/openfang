//! Per-tenant rate limiter.
//!
//! Prevents a single tenant from overwhelming the system.
//! Rate limits are keyed by tenant API key.

use dashmap::DashMap;
use governor::{Quota, RateLimiter as GovernorLimiter};
use std::num::NonZeroU32;
use std::sync::Arc;

type Limiter = GovernorLimiter<
    governor::state::NotKeyed,
    governor::state::InMemoryState,
    governor::clock::DefaultClock,
>;

/// Rate limits by plan tier.
#[derive(Debug, Clone, Copy)]
pub struct PlanQuota {
    pub requests_per_second: u32,
    pub messages_per_second: u32,
}

impl PlanQuota {
    pub fn for_plan(plan: &str) -> Self {
        match plan {
            "enterprise" => Self { requests_per_second: 500, messages_per_second: 200 },
            "pro"        => Self { requests_per_second: 200, messages_per_second: 100 },
            "starter"    => Self { requests_per_second: 100, messages_per_second: 50 },
            _            => Self { requests_per_second: 30,  messages_per_second: 10 },
        }
    }
}

/// Per-tenant rate limiter using token bucket.
pub struct TenantRateLimiter {
    api_limiters: DashMap<String, Arc<Limiter>>,     // keyed by api_key
    msg_limiters: DashMap<String, Arc<Limiter>>,     // keyed by api_key
    default_api_rps: u32,
    default_msg_rps: u32,
}

impl TenantRateLimiter {
    pub fn new() -> Self {
        Self {
            api_limiters: DashMap::new(),
            msg_limiters: DashMap::new(),
            default_api_rps: 30,
            default_msg_rps: 10,
        }
    }

    /// Register a tenant with specific plan quota.
    pub fn register(&self, api_key: &str, plan: &str) {
        let quota = PlanQuota::for_plan(plan);
        self.api_limiters.insert(
            api_key.to_string(),
            Arc::new(Self::make_limiter(quota.requests_per_second)),
        );
        self.msg_limiters.insert(
            api_key.to_string(),
            Arc::new(Self::make_limiter(quota.messages_per_second)),
        );
    }

    /// Check if an API request is allowed (non-blocking).
    pub fn check_api(&self, api_key: &str) -> bool {
        let limiter = self.api_limiters
            .entry(api_key.to_string())
            .or_insert_with(|| Arc::new(Self::make_limiter(self.default_api_rps)));
        limiter.check().is_ok()
    }

    /// Check if a message send is allowed (non-blocking).
    pub fn check_message(&self, api_key: &str) -> bool {
        let limiter = self.msg_limiters
            .entry(api_key.to_string())
            .or_insert_with(|| Arc::new(Self::make_limiter(self.default_msg_rps)));
        limiter.check().is_ok()
    }

    fn make_limiter(rps: u32) -> Limiter {
        let quota = Quota::per_second(NonZeroU32::new(rps.max(1)).unwrap());
        GovernorLimiter::direct(quota)
    }
}
