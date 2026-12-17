# ACS TR-069 (CWMP) Single-Tenant — Rust (GenieACS-Style)

Server **ACS TR-069 (CWMP) Single-Tenant** *production-grade* berbasis **Rust murni** (`axum`, `tokio`, `sqlx` PostgreSQL, `dashmap`, `quick-xml`, `reqwest`). Dirancang ringan dan sederhana seperti GenieACS untuk 1 jaringan ISP, tanpa overhead Node.js/MongoDB maupun kompleksitas multi-tenant/VRF.

## Fitur Utama
- **Single-Tenant ala GenieACS:** ONT cukup mengarah ke `http://<IP>:7547/` (atau `/cwmp`) tanpa slug tenant. Autentikasi CWMP (HTTP Basic/Digest) bersifat opsional dan dapat diatur langsung dari `.env` atau Dashboard.
- **In-Memory Write-Buffer (`DashMap`):** Update `Inform` ditampung di RAM dan di-flush secara bulk (`UNNEST` upsert) ke PostgreSQL setiap 30 detik (serta otomatis saat shutdown; ONT baru langsung di-flush agar segera tampil).
- **Dynamic Device Profiles:** Mapping parameter TR-069/TR-181 per vendor/model (Huawei, ZTE, Fiberhome, V-SOL, dll.) tersimpan di database dan hot-reload ke RAM tanpa compile ulang.
- **Mesin CWMP Toleran:** Sanitasi XML kotor (BOM, karakter kontrol ilegal, bare `&`, `CDATA`), dukungan Huawei (`X_GponInterafceConfig`), ZTE, Fiberhome, dan TR-181.
- **Connection Request Instan:** Mendukung RFC 2617 HTTP Digest & Basic Auth dengan proteksi SSRF, serta kredensial global terpisah (`CONN_REQ_USERNAME` / `CONN_REQ_PASSWORD`) jika ONT memakai auth Connection Request yang berbeda dari inbound CWMP.
- **AI Assistant (OpenRouter):** Tool-calling AI untuk analisa ONT, discovery parameter, dan pembuatan `device_profiles` otomatis.
- **Background Sweeper:** Otomatis menandai device `OFFLINE` jika melewati `2 * inform_interval + 60` detik dan menandai task `IN_PROGRESS` yang macet > 300 detik sebagai `FAILED`.

## Quick Start Lokal

1. Jalankan PostgreSQL dengan Docker:
   ```bash
   docker compose up -d
   ```
2. Salin `.env.example` menjadi `.env`:
   ```bash
   cp .env.example .env
   ```
3. Jalankan server ACS (migrasi SQL berjalan otomatis):
   ```bash
   cargo run
   ```
4. Uji dengan simulator ONT bawaan (Python 3 stdlib):
   ```bash
   python scripts/simulate_ont.py --url http://127.0.0.1:7547/ --vendor huawei --bootstrap --listen-cr 7548
   ```

## Ringkasan Endpoint REST API

> Dokumentasi lengkap request/response JSON, kode error, dan contoh integrasi tersedia di [docs/API.md](docs/API.md).

Semua endpoint `/api/v1/*` menggunakan satu `API_KEY` melalui header `X-API-Key: <API_KEY>` (atau `Authorization: Bearer <API_KEY>` / `X-Admin-Key: <API_KEY>`):

- `GET /api/v1/stats` — Ringkasan statistik sistem & ONT
- `GET / PUT / PATCH /api/v1/settings` — Pengaturan global (`inform_interval`, `cwmp_auth_enabled`, `cwmp_username`, `cwmp_password`)
- `GET /api/v1/devices` — Daftar device (`?status=ONLINE&search=...&limit=200&offset=0`)
- `GET /api/v1/devices/{sn}` — Detail device (otomatis merge data terbaru dari write-buffer)
- `DELETE /api/v1/devices/{sn}` — Hapus device
- `POST /api/v1/devices/{sn}/wifi` — Ubah SSID/password Wi-Fi
- `POST /api/v1/devices/{sn}/params` — Set parameter TR-069 custom
- `POST /api/v1/devices/{sn}/reboot` — Reboot ONT instan
- `POST /api/v1/devices/{sn}/refresh` — Refresh telemetri ONT instan
- `POST /api/v1/devices/{sn}/discover` — Tree discovery (`GetParameterNames`)
- `GET /api/v1/devices/{sn}/tasks` — Riwayat task device
- `GET /api/v1/tasks/{id}` — Status detail task
- `GET / POST /api/v1/profiles` & `GET / PATCH / PUT / DELETE /api/v1/profiles/{id}` — Kelola profil ONT dinamis
- `GET /api/v1/ai/models`, `POST /api/v1/ai/suggest-profile`, `POST /api/v1/ai/chat` — OpenRouter AI Assistant

### CWMP Endpoint
- `POST /` dan `POST /cwmp` — Endpoint TR-069 untuk ONT/CPE

## Web Dashboard (On-Demand / Hemat Resource)

Dashboard berada di folder `dashboard/` sebagai aplikasi statis *zero-dependency* (tanpa Node.js, tanpa build step, dan **0 MB RAM** di server ACS saat tidak dibuka).

- **Windows:** klik ganda `scripts\start-dashboard.bat` atau jalankan `.\scripts\start-dashboard.ps1`
- **Linux / macOS:** `./scripts/start-dashboard.sh`
- Buka `http://127.0.0.1:8080`, masukkan URL server ACS (`http://127.0.0.1:7547`) dan `API_KEY` dari `.env`.

## Deploy Otomatis ke VPS Linux (Debian 12/13 & Ubuntu 22.04/24.04)

```bash
curl -fsSL https://raw.githubusercontent.com/ahmadsofuwan/acs_rust_single/main/deploy/install-vps.sh | sudo bash
```

Atau dengan domain HTTPS (Certbot) + OpenRouter AI Key:

```bash
curl -fsSL https://raw.githubusercontent.com/ahmadsofuwan/acs_rust_single/main/deploy/install-vps.sh | \
  sudo bash -s -- --domain acs.isp-anda.id --email admin@isp-anda.id --openrouter-key sk-or-v1-...
```

Untuk update aplikasi setelah ada commit baru di GitHub:
```bash
sudo acs-update
```
