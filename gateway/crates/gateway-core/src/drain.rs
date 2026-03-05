//! Graceful Drain — shutdown handler for K8s rolling updates.
//!
//! When a pod receives SIGTERM (via preStop hook), this module:
//! 1. Sets the pod as "draining" (rejects new work)
//! 2. Releases all tenant claims in Redis
//! 3. Waits for in-flight messages to flush
//! 4. Stops all adapter instances
//! 5. Signals the outbox worker to stop

use crate::bridge::GatewayBridge;
use crate::router::TenantRouter;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, RwLock};
use tracing::info;

/// Drain controller for graceful shutdown.
pub struct DrainController {
    /// Whether the pod is draining (rejecting new work).
    pub draining: Arc<AtomicBool>,
    /// Shutdown signal for background workers.
    shutdown_tx: watch::Sender<bool>,
}

impl DrainController {
    pub fn new() -> (Self, watch::Receiver<bool>) {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let controller = Self {
            draining: Arc::new(AtomicBool::new(false)),
            shutdown_tx,
        };
        (controller, shutdown_rx)
    }

    /// Check if the pod is draining.
    pub fn is_draining(&self) -> bool {
        self.draining.load(Ordering::SeqCst)
    }

    /// Execute the drain sequence.
    pub async fn drain(
        &self,
        bridge: &Arc<RwLock<GatewayBridge>>,
        router: Option<&TenantRouter>,
        flush_timeout: Duration,
    ) {
        info!("═══ DRAIN STARTED ═══");

        // Step 1: Mark as draining
        self.draining.store(true, Ordering::SeqCst);
        info!("[1/4] Pod marked as draining — no new work accepted");

        // Step 2: Release tenant claims
        if let Some(router) = router {
            match router.release_all().await {
                Ok(()) => info!("[2/4] All tenant claims released"),
                Err(e) => tracing::error!("[2/4] Failed to release tenants: {e}"),
            }
        } else {
            info!("[2/4] No router — skipping tenant release");
        }

        // Step 3: Wait for in-flight messages
        info!("[3/4] Waiting {flush_timeout:?} for in-flight messages...");
        tokio::time::sleep(flush_timeout).await;

        // Step 4: Stop all adapters
        {
            let bridge = bridge.read().await;
            let count = bridge.adapter_count();
            bridge.stop_all().await;
            info!("[4/4] Stopped {count} adapter instances");
        }

        // Signal background workers to stop
        let _ = self.shutdown_tx.send(true);

        info!("═══ DRAIN COMPLETE ═══");
    }
}
