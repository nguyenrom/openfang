#!/usr/bin/env python3
"""RabbitMQ → Frappe consumer worker.

Consumes messages from the `gateway.events` queue and forwards them
to the Frappe webhook endpoint. This runs as a separate process
alongside the Frappe bench.

Usage:
    python3 rmq_worker.py

Environment variables:
    RABBITMQ_URL     — default: amqp://guest:guest@localhost:5672
    FRAPPE_SITE_URL  — default: http://localhost:8000
    FRAPPE_API_KEY   — Frappe API key for authentication
    FRAPPE_API_SECRET — Frappe API secret
"""

import json
import os
import signal
import sys
import time
import logging

import pika
import requests

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s [%(levelname)s] %(message)s",
)
logger = logging.getLogger("rmq_worker")

# Configuration
RABBITMQ_URL = os.environ.get("RABBITMQ_URL", "amqp://guest:guest@localhost:5672")
FRAPPE_SITE_URL = os.environ.get("FRAPPE_SITE_URL", "http://localhost:8000")
FRAPPE_API_KEY = os.environ.get("FRAPPE_API_KEY", "")
FRAPPE_API_SECRET = os.environ.get("FRAPPE_API_SECRET", "")
QUEUE_NAME = "gateway.events"

# Graceful shutdown
running = True


def signal_handler(sig, frame):
    global running
    logger.info("Shutting down...")
    running = False


signal.signal(signal.SIGINT, signal_handler)
signal.signal(signal.SIGTERM, signal_handler)


def get_frappe_headers():
    """Build auth headers for Frappe API calls."""
    headers = {"Content-Type": "application/json"}
    if FRAPPE_API_KEY and FRAPPE_API_SECRET:
        headers["Authorization"] = f"token {FRAPPE_API_KEY}:{FRAPPE_API_SECRET}"
    return headers


def forward_to_frappe(body: bytes):
    """Forward a message to the Frappe webhook endpoint."""
    try:
        data = json.loads(body)
        url = f"{FRAPPE_SITE_URL}/api/method/crm_gateway.crm_gateway.api.gateway.webhook"

        resp = requests.post(
            url,
            json=data,
            headers=get_frappe_headers(),
            timeout=15,
        )

        if resp.status_code == 200:
            result = resp.json()
            logger.info(f"✅ Forwarded event: {data.get('type', '?')} → {result}")
        else:
            logger.error(f"❌ Frappe returned {resp.status_code}: {resp.text[:200]}")

    except requests.exceptions.ConnectionError:
        logger.error("❌ Cannot connect to Frappe — is bench running?")
        raise  # Will trigger NACK + requeue
    except Exception as e:
        logger.error(f"❌ Error forwarding to Frappe: {e}")
        raise


def on_message(channel, method, properties, body):
    """Callback for each consumed message."""
    try:
        forward_to_frappe(body)
        channel.basic_ack(delivery_tag=method.delivery_tag)
    except Exception:
        # NACK with requeue — message will be retried
        channel.basic_nack(delivery_tag=method.delivery_tag, requeue=True)
        time.sleep(2)  # Back off before retry


def main():
    logger.info("=" * 50)
    logger.info("RabbitMQ → Frappe Consumer Worker")
    logger.info(f"  RabbitMQ: {RABBITMQ_URL}")
    logger.info(f"  Frappe:   {FRAPPE_SITE_URL}")
    logger.info(f"  Queue:    {QUEUE_NAME}")
    logger.info("=" * 50)

    while running:
        try:
            params = pika.URLParameters(RABBITMQ_URL)
            connection = pika.BlockingConnection(params)
            channel = connection.channel()

            # Ensure queue exists
            channel.queue_declare(queue=QUEUE_NAME, durable=True)

            # Prefetch 1 message at a time
            channel.basic_qos(prefetch_count=1)

            channel.basic_consume(
                queue=QUEUE_NAME,
                on_message_callback=on_message,
                auto_ack=False,
            )

            logger.info(f"✅ Connected — consuming from '{QUEUE_NAME}'")
            channel.start_consuming()

        except pika.exceptions.AMQPConnectionError:
            if running:
                logger.warning("⚠ RabbitMQ connection lost, reconnecting in 5s...")
                time.sleep(5)
        except KeyboardInterrupt:
            break
        except Exception as e:
            if running:
                logger.error(f"Worker error: {e}, restarting in 5s...")
                time.sleep(5)

    logger.info("Worker stopped.")


if __name__ == "__main__":
    main()
