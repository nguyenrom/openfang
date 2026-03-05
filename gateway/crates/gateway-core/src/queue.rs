//! RabbitMQ message queue integration.
//!
//! Provides publish/consume primitives for routing messages between
//! the gateway and CRM systems (Frappe).

use crate::message::{GatewayMessage, QueueEnvelope};
use lapin::{
    options::{BasicConsumeOptions, BasicPublishOptions, ExchangeDeclareOptions, QueueBindOptions, QueueDeclareOptions},
    types::FieldTable,
    BasicProperties, Channel, Connection, ConnectionProperties, ExchangeKind,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

/// Exchange name for all gateway messages.
const EXCHANGE_NAME: &str = "gateway.messages";

/// Queue names.
const INBOUND_QUEUE_PREFIX: &str = "gateway.inbound";
const OUTBOUND_QUEUE_PREFIX: &str = "gateway.outbound";
const EVENTS_QUEUE: &str = "gateway.events";

/// RabbitMQ message broker for the gateway.
pub struct MessageBroker {
    connection: Arc<Connection>,
    publish_channel: Channel,
}

impl MessageBroker {
    /// Connect to RabbitMQ and set up exchanges/queues.
    pub async fn connect(amqp_url: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let connection = Connection::connect(amqp_url, ConnectionProperties::default()).await?;
        let publish_channel = connection.create_channel().await?;

        info!("Connected to RabbitMQ at {amqp_url}");

        // Declare the topic exchange
        publish_channel
            .exchange_declare(
                EXCHANGE_NAME,
                ExchangeKind::Topic,
                ExchangeDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                FieldTable::default(),
            )
            .await?;

        // Declare the events queue (for CRM sync)
        publish_channel
            .queue_declare(
                EVENTS_QUEUE,
                QueueDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                FieldTable::default(),
            )
            .await?;

        publish_channel
            .queue_bind(
                EVENTS_QUEUE,
                EXCHANGE_NAME,
                "event.#",
                QueueBindOptions::default(),
                FieldTable::default(),
            )
            .await?;

        info!("RabbitMQ exchange '{EXCHANGE_NAME}' and queues declared");

        Ok(Self {
            connection: Arc::new(connection),
            publish_channel,
        })
    }

    /// Ensure tenant-specific inbound/outbound queues exist.
    pub async fn setup_tenant_queues(
        &self,
        tenant_slug: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let channel = self.connection.create_channel().await?;

        // Inbound queue: messages from customers
        let inbound_queue = format!("{INBOUND_QUEUE_PREFIX}.{tenant_slug}");
        channel
            .queue_declare(
                &inbound_queue,
                QueueDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                FieldTable::default(),
            )
            .await?;
        channel
            .queue_bind(
                &inbound_queue,
                EXCHANGE_NAME,
                &format!("inbound.{tenant_slug}.#"),
                QueueBindOptions::default(),
                FieldTable::default(),
            )
            .await?;

        // Outbound queue: messages to send to customers
        let outbound_queue = format!("{OUTBOUND_QUEUE_PREFIX}.{tenant_slug}");
        channel
            .queue_declare(
                &outbound_queue,
                QueueDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                FieldTable::default(),
            )
            .await?;
        channel
            .queue_bind(
                &outbound_queue,
                EXCHANGE_NAME,
                &format!("outbound.{tenant_slug}.#"),
                QueueBindOptions::default(),
                FieldTable::default(),
            )
            .await?;

        info!("Queues set up for tenant: {tenant_slug}");
        Ok(())
    }

    /// Publish an inbound message to the tenant's queue.
    pub async fn publish_inbound(
        &self,
        envelope: &QueueEnvelope,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let payload = serde_json::to_vec(envelope)?;
        self.publish_channel
            .basic_publish(
                EXCHANGE_NAME,
                &envelope.routing_key,
                BasicPublishOptions::default(),
                &payload,
                BasicProperties::default()
                    .with_content_type("application/json".into())
                    .with_delivery_mode(2), // persistent
            )
            .await?
            .await?;
        Ok(())
    }

    /// Publish a CRM event (conversation opened, contact created, etc.).
    pub async fn publish_event(
        &self,
        event_type: &str,
        payload: &serde_json::Value,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let routing_key = format!("event.{event_type}");
        let data = serde_json::to_vec(payload)?;
        self.publish_channel
            .basic_publish(
                EXCHANGE_NAME,
                &routing_key,
                BasicPublishOptions::default(),
                &data,
                BasicProperties::default()
                    .with_content_type("application/json".into())
                    .with_delivery_mode(2),
            )
            .await?
            .await?;
        Ok(())
    }

    /// Start consuming outbound messages for a tenant.
    ///
    /// Returns an mpsc receiver that yields outbound messages the gateway
    /// needs to send via channel adapters.
    pub async fn consume_outbound(
        &self,
        tenant_slug: &str,
    ) -> Result<mpsc::Receiver<GatewayMessage>, Box<dyn std::error::Error>> {
        let channel = self.connection.create_channel().await?;
        let queue_name = format!("{OUTBOUND_QUEUE_PREFIX}.{tenant_slug}");
        let consumer_tag = format!("gateway-out-{tenant_slug}");

        let mut consumer = channel
            .basic_consume(
                &queue_name,
                &consumer_tag,
                BasicConsumeOptions::default(),
                FieldTable::default(),
            )
            .await?;

        let (tx, rx) = mpsc::channel::<GatewayMessage>(256);

        tokio::spawn(async move {
            use futures::StreamExt;
            while let Some(delivery) = consumer.next().await {
                match delivery {
                    Ok(delivery) => {
                        match serde_json::from_slice::<QueueEnvelope>(&delivery.data) {
                            Ok(envelope) => {
                                if tx.send(envelope.message).await.is_err() {
                                    warn!("Outbound consumer channel closed");
                                    break;
                                }
                            }
                            Err(e) => {
                                error!("Failed to parse outbound message: {e}");
                            }
                        }
                        let _ = delivery.ack(lapin::options::BasicAckOptions::default()).await;
                    }
                    Err(e) => {
                        error!("Consumer error: {e}");
                        break;
                    }
                }
            }
        });

        info!("Started outbound consumer for tenant: {tenant_slug}");
        Ok(rx)
    }
}
