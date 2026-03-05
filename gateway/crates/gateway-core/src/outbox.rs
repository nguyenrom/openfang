//! Message Outbox — write-ahead log for message durability.
//!
//! Persists inbound messages to PostgreSQL BEFORE publishing to RabbitMQ.
//! If RabbitMQ publish fails, a background worker retries from the outbox.
//! Provides at-least-once delivery guarantee with idempotency.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tracing::{error, info, warn};
use uuid::Uuid;

/// An outbox entry waiting to be published to RabbitMQ.
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct OutboxEntry {
    pub id: i64,
    pub payload: serde_json::Value,
    pub routing_key: String,
    pub published: bool,
    pub retry_count: i32,
    pub created_at: DateTime<Utc>,
}

/// Message outbox for write-ahead durability.
pub struct MessageOutbox {
    pool: PgPool,
}

impl MessageOutbox {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Create the outbox table if it doesn't exist.
    pub async fn ensure_table(&self) -> Result<(), Box<dyn std::error::Error>> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS outbox (
                id BIGSERIAL PRIMARY KEY,
                payload JSONB NOT NULL,
                routing_key TEXT NOT NULL,
                published BOOLEAN DEFAULT false,
                retry_count INTEGER DEFAULT 0,
                created_at TIMESTAMPTZ DEFAULT NOW()
            );
            CREATE INDEX IF NOT EXISTS idx_outbox_unpublished 
                ON outbox (created_at) WHERE published = false;
            "#,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Write a message to the outbox (write-ahead step).
    ///
    /// Returns the outbox entry ID. The message is durable in PG
    /// even if RabbitMQ publish fails later.
    pub async fn write(
        &self,
        payload: &serde_json::Value,
        routing_key: &str,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        let id = sqlx::query_scalar::<_, i64>(
            "INSERT INTO outbox (payload, routing_key) VALUES ($1, $2) RETURNING id",
        )
        .bind(payload)
        .bind(routing_key)
        .fetch_one(&self.pool)
        .await?;

        Ok(id)
    }

    /// Mark an outbox entry as published.
    pub async fn mark_published(&self, id: i64) -> Result<(), Box<dyn std::error::Error>> {
        sqlx::query("UPDATE outbox SET published = true WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Fetch unpublished entries (for retry worker).
    pub async fn fetch_unpublished(
        &self,
        limit: i64,
    ) -> Result<Vec<OutboxEntry>, Box<dyn std::error::Error>> {
        let entries = sqlx::query_as::<_, OutboxEntry>(
            r#"
            SELECT id, payload, routing_key, published, retry_count, created_at
            FROM outbox 
            WHERE published = false AND retry_count < 10
            ORDER BY created_at ASC
            LIMIT $1
            FOR UPDATE SKIP LOCKED
            "#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(entries)
    }

    /// Increment retry count for a failed entry.
    pub async fn increment_retry(&self, id: i64) -> Result<(), Box<dyn std::error::Error>> {
        sqlx::query("UPDATE outbox SET retry_count = retry_count + 1 WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Clean up old published entries (retention: 24 hours).
    pub async fn cleanup(&self) -> Result<u64, Box<dyn std::error::Error>> {
        let result = sqlx::query(
            "DELETE FROM outbox WHERE published = true AND created_at < NOW() - INTERVAL '24 hours'",
        )
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// Write-ahead + publish pattern.
    ///
    /// 1. Write to outbox (durable)
    /// 2. Publish to RabbitMQ
    /// 3. Mark as published
    ///
    /// If step 2 fails, the outbox worker will retry.
    pub async fn write_and_publish(
        &self,
        payload: &serde_json::Value,
        routing_key: &str,
        broker: &crate::queue::MessageBroker,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        // Step 1: Write-ahead
        let id = self.write(payload, routing_key).await?;

        // Step 2: Try publish
        match broker
            .publish_inbound(&crate::message::QueueEnvelope {
                routing_key: routing_key.to_string(),
                message: serde_json::from_value(payload.clone())?,
                reply_to: None,
            })
            .await
        {
            Ok(()) => {
                // Step 3: Mark published
                self.mark_published(id).await?;
            }
            Err(e) => {
                warn!(outbox_id = id, error = %e, "RabbitMQ publish failed, will retry from outbox");
            }
        }

        Ok(id)
    }
}

/// Background worker that retries unpublished outbox entries.
pub async fn outbox_worker(
    outbox: MessageOutbox,
    broker: crate::queue::MessageBroker,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    info!("Outbox worker started");
    loop {
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {
                match outbox.fetch_unpublished(50).await {
                    Ok(entries) if !entries.is_empty() => {
                        info!(count = entries.len(), "Retrying unpublished outbox entries");
                        for entry in entries {
                            let envelope = crate::message::QueueEnvelope {
                                routing_key: entry.routing_key.clone(),
                                message: match serde_json::from_value(entry.payload.clone()) {
                                    Ok(m) => m,
                                    Err(e) => {
                                        error!(id = entry.id, "Invalid outbox payload: {e}");
                                        let _ = outbox.increment_retry(entry.id).await;
                                        continue;
                                    }
                                },
                                reply_to: None,
                            };

                            match broker.publish_inbound(&envelope).await {
                                Ok(()) => {
                                    let _ = outbox.mark_published(entry.id).await;
                                }
                                Err(e) => {
                                    error!(id = entry.id, "Retry publish failed: {e}");
                                    let _ = outbox.increment_retry(entry.id).await;
                                }
                            }
                        }
                    }
                    Ok(_) => {} // No entries
                    Err(e) => {
                        error!("Outbox fetch error: {e}");
                    }
                }

                // Periodic cleanup
                if rand::random::<u8>() < 10 {
                    let _ = outbox.cleanup().await;
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("Outbox worker shutting down");
                    break;
                }
            }
        }
    }
}
