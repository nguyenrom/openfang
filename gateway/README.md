# CRM Message Gateway

Multi-tenant message API gateway for CRM and Omni Channel chat. Built with Rust, reuses [OpenFang](https://github.com/RightNow-AI/openfang) channel adapters as crate dependencies.

## Architecture

```
gateway/
├── crates/
│   ├── gateway-core/      # Multi-tenant bridge, tenant/account mgmt, RabbitMQ
│   ├── gateway-channels/  # Zalo OA + Instagram adapters (impl ChannelAdapter)
│   ├── gateway-api/       # REST API (14 endpoints) + auth middleware
│   └── gateway-sync/      # Frappe CRM event types
├── crm_gateway/           # Frappe app (5 DocTypes + chat dashboard)
├── scripts/               # RabbitMQ worker
├── migrations/            # PostgreSQL schema
├── docker-compose.yml     # PG + RabbitMQ + Redis
└── Dockerfile
```

## Supported Channels

| Channel | Source | Method |
|---------|--------|--------|
| Messenger | OpenFang | `cargo update` (git dep) |
| WhatsApp | OpenFang | `cargo update` (git dep) |
| Viber | OpenFang | `cargo update` (git dep) |
| Zalo OA | gateway-channels | Custom adapter |
| Instagram | gateway-channels | Custom adapter |

## Quick Start

```bash
# 1. Start infrastructure
docker compose up -d

# 2. Run gateway
export DATABASE_URL="postgres://gateway:gateway@localhost:5432/gateway"
export RABBITMQ_URL="amqp://guest:guest@localhost:5672"
cargo run -p gateway-api

# 3. Test
curl http://localhost:8080/api/health
```

## API Reference

All endpoints (except `/api/health` and `/webhook/*`) require `X-API-Key` header.

### Tenants

```
POST   /api/tenants                    Create tenant
GET    /api/tenants                    List tenants
GET    /api/tenants/{id}               Get tenant
POST   /api/tenants/{id}/deactivate    Deactivate
```

### Channel Accounts

```
POST   /api/tenants/{id}/accounts      Register account
GET    /api/tenants/{id}/accounts      List accounts
GET    /api/accounts/{id}              Get account
DELETE /api/accounts/{id}              Delete account
POST   /api/accounts/{id}/start        Start adapter
POST   /api/accounts/{id}/stop         Stop adapter
```

### Messaging

```
POST   /api/accounts/{id}/send         Send message
```

### Bridge

```
GET    /api/bridge/status              Running adapter count
GET    /api/bridge/adapters            List running adapters
```

## Frappe CRM App

```bash
# Install into Frappe bench
bench get-app ./crm_gateway
bench install-app crm_gateway
bench migrate
```

**DocTypes**: CRM Tenant, Channel Account, Chat Conversation, Chat Message, Chat Contact

**Chat Dashboard**: Access at `/app/chat-dashboard`

## RabbitMQ Worker

Bridges gateway events to Frappe:

```bash
pip install pika requests
FRAPPE_SITE_URL=http://localhost:8000 python3 scripts/rmq_worker.py
```

## Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `DATABASE_URL` | `postgres://gateway:gateway@localhost:5432/gateway` | PostgreSQL |
| `RABBITMQ_URL` | `amqp://guest:guest@localhost:5672` | RabbitMQ |
| `LISTEN_ADDR` | `0.0.0.0:8080` | API listen address |
| `RUST_LOG` | `info` | Log level |
