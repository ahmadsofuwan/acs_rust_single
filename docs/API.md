# Dokumentasi REST API — ACS Rust Single-Tenant

Referensi lengkap REST API untuk integrasi sistem billing, panel ISP, dan otomasi manajemen ONT pada **ACS Rust**.

## 1. Base URL & Port

- **REST API & Dashboard:** `https://acs.example.com` (atau `http://<IP_VPS>`)
- **CWMP (TR-069) untuk ONT:** `http://<IP_VPS>:7547/` atau `http://<IP_VPS>:7547/cwmp`

## 2. Autentikasi

Semua endpoint `/api/v1/*` menggunakan satu `API_KEY` dari `.env` melalui salah satu header berikut:
- `X-API-Key: <API_KEY>`
- `Authorization: Bearer <API_KEY>`
- `X-Admin-Key: <API_KEY>` *(alias kompatibilitas)*

## 3. Format Error & Status HTTP

```json
{
  "error": "Pesan error"
}
```

- `200 OK` / `201 Created` / `202 Accepted` (task masuk antrean & Connection Request dipicu) / `204 No Content`
- `400 Bad Request` / `401 Unauthorized` / `404 Not Found` / `409 Conflict` / `500 Internal Server Error`

---

## 4. Health & Statistik

### `GET /health`
Tanpa autentikasi. Mengembalikan `{"status":"ok"}`.

### `GET /api/v1/stats`
Mengembalikan ringkasan sistem:
```json
{
  "total_devices": 120,
  "online_devices": 115,
  "offline_devices": 5,
  "weak_signal_devices": 3,
  "pending_tasks": 0,
  "failed_tasks": 1,
  "profiles_total": 4,
  "presets_total": 4,
  "presets_active": 3,
  "inform_interval": 300,
  "cwmp_auth_enabled": false
}
```

---

## 5. Pengaturan Global (`/api/v1/settings`)

### `GET /api/v1/settings`
Mengembalikan `{ cwmp_username, cwmp_auth_enabled, cwmp_password_set, conn_req_username, conn_req_password_set, inform_interval, updated_at }`.

### `PUT / PATCH /api/v1/settings`
```json
{
  "inform_interval": 300,
  "cwmp_auth_enabled": true,
  "cwmp_username": "acs",
  "cwmp_password": "secret123",
  "conn_req_username": "bbn",
  "conn_req_password": "bbnet",
  "clear_conn_req_auth": false
}
```

---

## 6. Manajemen Perangkat ONT (`/api/v1/devices`)

- `GET /api/v1/devices?status=ONLINE&search=ZTE&pppoe_username=USER&limit=200&offset=0`
- `GET /api/v1/devices/{sn}` — Detail ONT (termasuk `extra_params.last_gpv`, `pppoe_ip`, `tr069_ip`, `uptime` & `discovered_params`)
- `DELETE /api/v1/devices/{sn}` — Hapus ONT
- `POST /api/v1/devices/{sn}/wifi` — `{"ssid":"...","password":"...","wlan_index":1,"password_path":"...","wait_secs":12,"cancel_on_timeout":true}`
- `POST /api/v1/devices/{sn}/params` — `{"parameters":[{"name":"...","value":"...","type":"xsd:string"}],"wait_secs":15,"cancel_on_timeout":true}`
- `POST /api/v1/devices/{sn}/reboot` — Body opsional `{"wait_secs":10,"cancel_on_timeout":true}`
- `POST /api/v1/devices/{sn}/refresh` — Body opsional `{"parameters":[...],"parameter_groups":[[...]],"include_sensitive":false,"wait_secs":12,"cancel_on_timeout":true}`
- `POST /api/v1/devices/{sn}/discover` — Body opsional `{"path":"...","next_level":true,"wait_secs":12,"cancel_on_timeout":true}`
- `GET /api/v1/devices/{sn}/tasks?limit=50`
- `GET / DELETE /api/v1/tasks/{id}` — Cek status task atau batalkan task `PENDING`

---

## 7. Device Profiles (`/api/v1/profiles`)

- `GET /api/v1/profiles`
- `POST /api/v1/profiles`
- `GET / PATCH / PUT / DELETE /api/v1/profiles/{id}`

`param_map.capabilities` memetakan *logical capability* (mis. `web_admin_name`, `web_admin_password`, `web_user_name`, `web_user_password`, atau key kustom apa pun) ke daftar kandidat path TR-069 terurut.

---

## 8. Presets / Auto-Provisioning (`/api/v1/presets`)

Aturan otomatis saat ONT mengirim Inform (`ON_NEW`, `0 BOOTSTRAP`, `1 BOOT`, `2 PERIODIC`, `4 VALUE CHANGE`, `6 CONNECTION REQUEST`, `7 TRANSFER COMPLETE`, `*`):
- `GET /api/v1/presets` — Daftar preset beserta runtime stats & sample error
- `POST /api/v1/presets` — Buat preset baru
- `GET / PATCH / PUT / DELETE /api/v1/presets/{id}`
- `POST /api/v1/presets/{id}/reset-runs` — Reset cooldown & fault backoff per-ONT agar preset dijalankan ulang pada Inform berikutnya

Placeholder yang didukung di `actions`: `{root}` (`InternetGatewayDevice` / `Device`), `{inform_interval}`, `{cwmp_username}`, `{cwmp_password}`, `{conn_req_username}`, `{conn_req_password}`, `{serial_number}`, `{oui}`, `{product_class}`, dan `{cap:<key>}` (di-resolve otomatis dari `DeviceProfile.param_map.capabilities` + built-in fallback). Setiap item `SET_PARAMS` juga mendukung `fallback_names: [...]` untuk auto-retry saat ONT membalas Fault `9005`/`9007`/`9008`, dan varian yang berhasil otomatis dipelajari per `(preset, manufacturer, product_class, software_major)`.

---

## 9. AI Assistant (`/api/v1/ai`)

- `GET /api/v1/ai/models?tools_only=true&free_only=false`
- `POST /api/v1/ai/suggest-profile`
- `POST /api/v1/ai/chat`
