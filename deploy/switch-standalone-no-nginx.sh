#!/usr/bin/env bash
set -euo pipefail

# Switch ACS Rust to 100% Standalone Dual-Port Mode (without Nginx):
# - CWMP (ONT) directly on 0.0.0.0:7547 (no proxy, no rate limit, backlog 4096)
# - Dashboard + REST API directly on 0.0.0.0:80

if [[ "${EUID}" -ne 0 ]]; then
  echo "[ERROR] Jalankan sebagai root: sudo bash $0" >&2
  exit 1
fi

ENV_FILE="/opt/acs-rust/.env"
REPO_DIR="/opt/acs-rust/repo"
if [[ ! -f "${ENV_FILE}" ]]; then
  echo "[ERROR] ${ENV_FILE} tidak ditemukan." >&2
  exit 1
fi

upsert_env() {
  local key="$1"
  local val="$2"
  if grep -qE "^${key}=" "${ENV_FILE}"; then
    sed -i -E "s|^${key}=.*|${key}=${val}|" "${ENV_FILE}"
  else
    printf "\n%s=%s\n" "${key}" "${val}" >> "${ENV_FILE}"
  fi
}

echo "[1/5] Menghentikan & menonaktifkan Nginx..."
systemctl disable --now nginx 2>/dev/null || true

echo "[2/5] Mengatur .env ke mode Dual-Port Standalone..."
upsert_env "BIND_ADDR" "0.0.0.0:7547"
upsert_env "UI_BIND_ADDR" "0.0.0.0:80"
upsert_env "DASHBOARD_DIR" "/opt/acs-rust/dashboard"

echo "[3/5] Memperbarui systemd unit (CAP_NET_BIND_SERVICE + LimitNOFILE=131072)..."
if [[ -f "${REPO_DIR}/deploy/acs-rust.service" ]]; then
  cp "${REPO_DIR}/deploy/acs-rust.service" /etc/systemd/system/acs-rust.service
  systemctl daemon-reload
fi

echo "[4/5] Menerapkan sysctl kernel backlog..."
cat > /etc/sysctl.d/99-acs-rust.conf <<'EOF'
net.core.somaxconn = 8192
net.ipv4.tcp_max_syn_backlog = 8192
net.ipv4.ip_local_port_range = 10240 65535
net.ipv4.tcp_tw_reuse = 1
net.ipv4.neigh.default.gc_thresh1 = 8192
net.ipv4.neigh.default.gc_thresh2 = 16384
net.ipv4.neigh.default.gc_thresh3 = 32768
EOF
sysctl --system >/dev/null 2>&1 || true

echo "[5/5] Restarting acs-rust..."
systemctl restart acs-rust

for _ in $(seq 1 20); do
  if curl -fsS "http://127.0.0.1:7547/health" >/dev/null 2>&1 && curl -fsS "http://127.0.0.1:80/health" >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

CWMP_HEALTH=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:7547/health)
CWMP_API_BLOCK=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:7547/api/v1/stats)
UI_HOME=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:80/)
UI_HEALTH=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:80/health)

echo "CWMP :7547/health=${CWMP_HEALTH} | :7547/api/v1/stats=${CWMP_API_BLOCK} (expected 404)"
echo "UI   :80/=${UI_HOME} | :80/health=${UI_HEALTH}"
if [[ "${CWMP_HEALTH}" != "200" || "${UI_HOME}" != "200" || "${UI_HEALTH}" != "200" ]]; then
  echo "[ERROR] Verifikasi gagal, cek: journalctl -u acs-rust -n 40 --no-pager" >&2
  exit 1
fi
echo "[OK] ACS Rust berjalan 100% standalone tanpa Nginx!"
