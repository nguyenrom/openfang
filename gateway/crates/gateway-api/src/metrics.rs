//! Prometheus metrics for the gateway.
//!
//! Exposes key operational metrics at `/metrics` for Prometheus scraping.

use lazy_static::lazy_static;
use prometheus::{
    register_histogram, register_int_counter, register_int_counter_vec, register_int_gauge,
    Encoder, Histogram, IntCounter, IntCounterVec, IntGauge, TextEncoder,
};

lazy_static! {
    // ── Message metrics ──
    pub static ref MESSAGES_INBOUND: IntCounterVec = register_int_counter_vec!(
        "gateway_messages_inbound_total",
        "Total inbound messages received",
        &["channel", "tenant"]
    ).unwrap();

    pub static ref MESSAGES_OUTBOUND: IntCounterVec = register_int_counter_vec!(
        "gateway_messages_outbound_total",
        "Total outbound messages sent",
        &["channel", "tenant"]
    ).unwrap();

    pub static ref MESSAGES_FAILED: IntCounter = register_int_counter!(
        "gateway_messages_failed_total",
        "Total messages that failed processing"
    ).unwrap();

    // ── Adapter metrics ──
    pub static ref ACTIVE_ADAPTERS: IntGauge = register_int_gauge!(
        "gateway_active_adapters",
        "Number of currently running adapter instances"
    ).unwrap();

    pub static ref ADAPTERS_STARTED: IntCounter = register_int_counter!(
        "gateway_adapters_started_total",
        "Total adapter starts"
    ).unwrap();

    pub static ref ADAPTERS_STOPPED: IntCounter = register_int_counter!(
        "gateway_adapters_stopped_total",
        "Total adapter stops"
    ).unwrap();

    // ── Performance metrics ──
    pub static ref MESSAGE_LATENCY: Histogram = register_histogram!(
        "gateway_message_latency_seconds",
        "Message processing latency (inbound receive to queue publish)",
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0]
    ).unwrap();

    pub static ref API_LATENCY: Histogram = register_histogram!(
        "gateway_api_latency_seconds",
        "API request latency",
        vec![0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0]
    ).unwrap();

    // ── Queue metrics ──
    pub static ref QUEUE_DEPTH: IntGauge = register_int_gauge!(
        "gateway_inbound_queue_depth",
        "Current depth of the inbound mpsc channel"
    ).unwrap();

    pub static ref OUTBOX_PENDING: IntGauge = register_int_gauge!(
        "gateway_outbox_pending",
        "Number of unpublished outbox entries"
    ).unwrap();

    // ── Tenant metrics ──
    pub static ref TENANTS_ACTIVE: IntGauge = register_int_gauge!(
        "gateway_tenants_active",
        "Number of active tenants on this pod"
    ).unwrap();

    // ── Rate limiting ──
    pub static ref RATE_LIMITED: IntCounterVec = register_int_counter_vec!(
        "gateway_rate_limited_total",
        "Requests rejected by rate limiter",
        &["tenant"]
    ).unwrap();
}

/// Encode all metrics to Prometheus text format.
pub fn encode_metrics() -> String {
    let encoder = TextEncoder::new();
    let families = prometheus::gather();
    let mut buffer = Vec::new();
    encoder.encode(&families, &mut buffer).unwrap();
    String::from_utf8(buffer).unwrap()
}
