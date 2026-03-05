# Project Status Table

> **Purpose:** Track development progress across all OpenFang features.
> Every feature MUST appear here before implementation begins.
>
> **Last Updated:** 2026-03-05

---

## Rules

1. **Before implementing any feature** — add it to this table first. No exceptions.
2. **When implementation starts** — set Status → `In Progress`, fill Start Date.
3. **When implementation completes** — set Status → `Completed`, update Last Update.
4. **If blocked** — set Status → `Blocked`, explain in Notes.
5. This table must always reflect **real-time development progress**.

## Workflow

```
1. Add feature to table → 2. Review/approve → 3. Implement → 4. Update status → 5. Mark completed
```

---

## Sprint 1 — Stop the Bleeding

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| Token Bloat Fix | Fix token consumption causing agent crashes after 3 messages — context guard, in-loop trimming, tool profile filtering, quota raise | Critical | Core Team | Completed | 2026-02-01 | 2026-02-10 | 13 items across 7 files. First-message tokens reduced from ~45K to ~15-20K |
| Branding & Icon Assets | Generate and install icon assets for desktop app and web UI from source PNGs | High | Core Team | Completed | 2026-02-05 | 2026-02-12 | Icons in `crates/openfang-desktop/icons/`, web logo updated |
| Tauri Signing Keypair | Generate Ed25519 signing keypair for Tauri auto-updater | Critical | Core Team | Completed | 2026-02-03 | 2026-02-08 | Public key in `tauri.conf.json`, private key at `~/.tauri/openfang.key` |
| First-Run Experience Audit | Code audit of setup wizard — verify all 8 endpoints, 6-step wizard flow, provider help links | High | Core Team | Completed | 2026-02-06 | 2026-02-12 | 13 provider help links, auto-detection of API keys verified |

---

## Sprint 2 — Competitive Parity

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| Browser Screenshot Rendering | Render `browser_screenshot` tool results as inline images in chat UI instead of raw base64 | High | Core Team | Completed | 2026-02-10 | 2026-02-14 | Screenshots saved to uploads dir, `_imageUrls` populated for inline display |
| Chat Message Search | Full-text search in chat history with Ctrl+F, real-time filtering, and text highlighting | High | Core Team | Completed | 2026-02-10 | 2026-02-14 | `filteredMessages` getter, `highlightSearch()`, match count display |
| Skill Marketplace Polish | Polish skills browsing UI — 4 tabs, search, sort, categories, install/uninstall, security warnings | Medium | Core Team | Completed | 2026-02-11 | 2026-02-15 | Live search with debounce, runtime badges, enable/disable toggles |
| Install Script Deployment | Set up `openfang.sh` domain to serve install scripts for macOS/Linux/Windows | High | Infra Team | Planned | — | — | Requires domain setup (GitHub Pages or Cloudflare Worker) |
| First-Run Wizard E2E | End-to-end wizard: Welcome → Provider → Agent → Try It → Channel → Done | High | Core Team | Completed | 2026-02-12 | 2026-02-16 | 10 agent templates, mini chat for testing, channel setup |

---

## Sprint 3 — Differentiation

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| Voice Input/Output (Web UI) | Mic button with hold-to-record, MediaRecorder, auto-transcription, TTS audio playback | High | Core Team | Completed | 2026-02-14 | 2026-02-18 | WebM/Opus codec, CSP updated for `media-src blob:` |
| Canvas Rendering Verification | Fix CSP for iframe rendering, add `isHtml` flag, canvas-panel CSS with resize handle | Medium | Core Team | Completed | 2026-02-14 | 2026-02-18 | Works in both web browser and Tauri desktop app |
| JavaScript/Python SDK | Official client libraries — JS (`@openfang/sdk`) and Python (`openfang_client`) | High | Core Team | Completed | 2026-02-15 | 2026-02-20 | Full REST client, streaming, TypeScript declarations, zero-dependency Python |
| Observability & Metrics | Prometheus `/api/metrics` endpoint with uptime, agents, tokens, tool calls, panics | High | Core Team | Completed | 2026-02-16 | 2026-02-20 | 8 metric families in Prometheus text format |
| Workflow Visual Builder | Drag-and-drop SVG canvas workflow builder — 7 node types, connections, TOML export | High | Core Team | Completed | 2026-02-17 | 2026-02-22 | First-to-market vs competitors. Auto-layout, zoom/pan, save-to-API |

---

## Sprint 4 — Polish & Launch

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| Multi-Session per Agent | Multiple named sessions per agent — list, create, switch via API and UI | Medium | Core Team | Completed | 2026-02-18 | 2026-02-22 | Session dropdown in chat header with badge count |
| Config Hot-Reload | Auto-detect `config.toml` changes every 30s via mtime polling, apply without restart | Medium | Core Team | Completed | 2026-02-18 | 2026-02-22 | Calls `kernel.reload_config()`, logs applied changes |
| CHANGELOG & README Polish | Comprehensive v0.1.0 changelog, updated README with SDK examples and comparison table | Medium | Core Team | Completed | 2026-02-20 | 2026-02-23 | 15 crates, 41 tools, 27 providers, 130+ models documented |
| Performance & Load Testing | Load test suite — concurrent spawns, latency, throughput, session mgmt, sustained metrics | High | Core Team | Completed | 2026-02-20 | 2026-02-23 | 7 tests, all p99 < 5ms, 2792 req/sec, 97 spawns/sec |
| Final Release (v0.1.0) | Tag v0.1.0, build release artifacts, desktop installers, Docker image | Critical | Core Team | Planned | — | — | All code complete. Pending: tag, build, domain setup |

---

## Post-Launch — Gateway API

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| Gateway Core Types | Core types, multi-tenant bridge, account registry for the Message API Gateway | High | Core Team | In Progress | 2026-03-05 | 2026-03-05 | `gateway/crates/gateway-core` — types, bridge, registry |
| Gateway Channel Adapters | Integrate OpenFang channel adapters (Zalo, Instagram, etc.) into the gateway | High | Core Team | In Progress | 2026-03-05 | 2026-03-05 | `gateway/crates/gateway-channels` — reuses upstream adapters |
| Gateway API Server | REST API for the multi-tenant gateway — account management, message routing | High | Core Team | In Progress | 2026-03-05 | 2026-03-05 | `gateway/crates/gateway-api` — axum-based HTTP server |
| Gateway Sync | Synchronization layer to keep gateway in sync with upstream OpenFang | Medium | Core Team | Planned | — | — | `gateway/crates/gateway-sync` |
| CRM Integration APIs | APIs for CRM platforms to interact with the gateway | Medium | Core Team | Planned | — | — | Pending gateway core stabilization |

---

## Infrastructure & Operations

| Feature | Description | Priority | Assigned To | Status | Start Date | Last Update | Notes |
|---------|-------------|----------|-------------|--------|------------|-------------|-------|
| CI/CD Pipeline | GitHub Actions — check, test, clippy, format, multi-platform release | High | Infra Team | Completed | 2026-02-01 | 2026-02-24 | GHCR push, SHA256 checksums, desktop installers |
| Docker Support | Multi-stage Dockerfile, docker-compose with volume persistence | Medium | Infra Team | Completed | 2026-02-01 | 2026-02-24 | `debian:bookworm-slim` runtime |
| Domain & Website (openfang.sh) | Set up domain for install scripts and documentation hosting | High | Infra Team | Planned | — | — | Blocks install script deployment (Sprint 2.4) |
| Production Bug Fixes | API delete alias bug, config/set route, CSP hardening | Critical | Core Team | Completed | 2026-02-22 | 2026-02-24 | 2 critical bugs fixed, CSP hardened (Tauri + middleware) |

---

## Summary

| Status | Count |
|--------|-------|
| Completed | 22 |
| In Progress | 3 |
| Planned | 4 |
| Blocked | 0 |
| **Total** | **29** |
