# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Static zero-build HTML/CSS/JS served on-demand from `dashboard/`, permitted to load modern web fonts from Google Fonts over HTTPS (no Node/React/Vite build step, low RAM footprint for Linux servers). Connects directly to the Rust Axum ACS REST API on port 7547.

## Users

- **Primary:** ISP NOC operators and field technicians monitoring customer ONT health, optical attenuation, and executing remote actions (Wi-Fi changes, refresh, discovery, reboot), managing global TR-069 device profiles, and using AI-assisted modem troubleshooting during 24-hour low-light NOC shifts.

## Product Purpose

Deliver a lightweight, high-throughput single-tenant TR-069 (CWMP) Auto Configuration Server console (GenieACS-style) where operators immediately spot offline ONTs, weak optical signals (< -25 dBm), and failed tasks, and execute remote Wi-Fi/parameter/reboot actions without heavy frontend overhead.

## Positioning

Pure-Rust single-binary single-tenant ACS with dynamic, hot-reloaded per-vendor TR-069 device profiles (Huawei, ZTE, Fiberhome, V-SOL, TR-181) and a live tool-calling OpenRouter AI Assistant for diagnosing unknown ONT models without recompiling.

## Operating Context

24-hour ISP Network Operations Center (NOC) in dim ambient lighting, primarily desktop monitors with occasional smaller laptop/mobile screens. Dashboard is opened on demand to check ONT status, verify RX/TX optical power and transceiver temperature, adjust customer Wi-Fi (including multi-SSID WLAN Index 1-8), inspect TR-069 discovery trees, review task faults, and manage ISP tenants.

## Capabilities and Constraints

- Single access mode (`X-API-Key` / `Bearer <API_KEY>`) for NOC operators.
- Core workflows: Connect/Login screen, **Perangkat ONT** (live telemetry summary, status/search filters, table, slide-over Inspector Drawer with Summary/Extra JSON, Wi-Fi config, SetParameterValues, Discovery tree + copy path, Task history + error details, Refresh/Reboot/Delete), **Device Profiles** (CRUD TR-069 mappings), **AI Assistant** (OpenRouter live model picker, tools/`:free` filters, rich Markdown + table rendering, tool-call trace), and **Pengaturan ACS** (global Inform interval & optional CWMP auth).
- Technical constraints: Must remain zero-build static HTML/CSS/JS inside `dashboard/`; preserve all working API integrations and functional behaviors in `dashboard/app.js`.
- UI copy language: Indonesian, preserving standard telecom/TR-069 terms (ONT, OUI, RX/TX dBm, SSID, PPPoE, CWMP, Discovery).

## Brand Commitments

- Product name remains **ACS Rust**.
- First-screen priority: fast scanning of ONT status, optical attenuation, and quick Wi-Fi/Reboot actions.
- Primary lighting environment: 24-hour low-light NOC (dark-first).

## Evidence on Hand

- Live Rust ACS backend (`http://127.0.0.1:7547`) and static dashboard server (`http://127.0.0.1:8080/`).
- Connected physical ZTE F609 ONT (`ZTERQ8BBD890792`, `ONLINE`, RX `-20.81 dBm`, TX `3.18 dBm`, temp `47.7 °C`) and seeded Huawei HG8245H (`OFFLINE`) under tenant `ISP Demo`.
- No external marketing testimonials or commercial claims exist; do not fabricate any.

## Product Principles

1. **Instant operational scannability** — Online/offline state, weak optical signals (< -25 dBm), and task failures must register in one glance with aligned tabular numerals.
2. **24-hour NOC endurance** — Dark-first contrast calibrated for dim rooms without glare or eye strain, with explicit confirmation before destructive actions (reboot/delete).
3. **Zero-bloat responsiveness** — Pure static HTML/CSS/JS with crisp state feedback and no heavy build pipeline.
4. **Shared operational vocabulary** — Tenant and Superadmin share identical table, drawer, and control conventions so operators never switch mental models.
