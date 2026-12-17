#!/usr/bin/env bash
set -euo pipefail

# ACS Rust — Automated Extreme-Lightweight Linux VPS Installer
# Supports: Debian 12/13 & Ubuntu 22.04/24.04 (Minimal/Server)
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/ahmadsofuwan/acs_rust_single/main/deploy/install-vps.sh | sudo bash
#   sudo bash deploy/install-vps.sh --domain acs.isp.id --email admin@isp.id --openrouter-key sk-or-...

DOMAIN="${ACS_DOMAIN:-}"
EMAIL="${ACS_EMAIL:-}"
OPENROUTER_KEY="${OPENROUTER_API_KEY:-}"
API_KEY="${API_KEY:-${ADMIN_API_KEY:-}}"
CWMP_USER="${CWMP_USERNAME:-}"
CWMP_PASS="${CWMP_PASSWORD:-}"
CONN_REQ_USER="${CONN_REQ_USERNAME:-}"
CONN_REQ_PASS="${CONN_REQ_PASSWORD:-}"
INFORM_INTERVAL="${INFORM_INTERVAL:-300}"
DB_PASS="${ACS_DB_PASS:-}"
CWMP_PORT="${ACS_CWMP_PORT:-7547}"
REPO_URL="${ACS_REPO:-https://github.com/ahmadsofuwan/acs_rust_single.git}"
BRANCH="${ACS_BRANCH:-main}"
LOCAL_SRC=""
SKIP_DEBLOAT=0
PRUNE_RUST=0

APP_DIR="/opt/acs-rust"
REPO_DIR="${APP_DIR}/repo"
DASH_DIR="${APP_DIR}/dashboard"
BIN_PATH="${APP_DIR}/acs-rust"
ENV_FILE="${APP_DIR}/.env"
INTERNAL_PORT="17547"

usage() {
  cat <<'EOF'
ACS Rust — Automated VPS Installer (Debian 12/13 & Ubuntu 22.04/24.04)

Usage:
  sudo bash install-vps.sh [OPTIONS]
  curl -fsSL <RAW_URL>/deploy/install-vps.sh | sudo bash -s -- [OPTIONS]

Options:
  --domain <host>            Domain untuk Dashboard & HTTPS (opsional, mis. acs.isp.id)
  --email <email>            Email Let's Encrypt Certbot (opsional, dipakai jika --domain diisi)
  --openrouter-key <key>     API Key OpenRouter untuk AI Assistant (opsional)
  --api-key <key>            API Key untuk Dashboard & REST API (default: auto-generate 64 hex)
  --cwmp-user <user>         Username CWMP global untuk ONT (opsional, default terbuka)
  --cwmp-pass <pass>         Password CWMP global untuk ONT (opsional)
  --inform-interval <detik>  Periodic Inform Interval default (default: 300)
  --db-pass <pass>           Password PostgreSQL acs_user (default: auto-generate)
  --cwmp-port <port>         Port HTTP khusus CWMP ONT (default: 7547)
  --repo <url>               Git repo URL (default: https://github.com/ahmadsofuwan/acs_rust_single.git)
  --branch <name>            Git branch (default: main)
  --local-src <dir>          Gunakan direktori source lokal (tanpa git clone)
  --skip-debloat             Jangan hapus paket bloat bawaan Ubuntu (snapd, fwupd, dll.)
  --prune-rust               Hapus ~/.cargo, ~/.rustup & target/ setelah build (hemat ~1.5 GB disk)
  -h, --help                 Tampilkan bantuan ini

Environment Variables:
  ACS_DOMAIN, ACS_EMAIL, OPENROUTER_API_KEY, API_KEY, CWMP_USERNAME, CWMP_PASSWORD,
  INFORM_INTERVAL, ACS_DB_PASS, ACS_CWMP_PORT, ACS_REPO, ACS_BRANCH
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --domain) DOMAIN="${2:-}"; shift 2 ;;
    --email) EMAIL="${2:-}"; shift 2 ;;
    --openrouter-key) OPENROUTER_KEY="${2:-}"; shift 2 ;;
    --api-key|--admin-key) API_KEY="${2:-}"; shift 2 ;;
    --cwmp-user) CWMP_USER="${2:-}"; shift 2 ;;
    --cwmp-pass) CWMP_PASS="${2:-}"; shift 2 ;;
    --conn-req-user) CONN_REQ_USER="${2:-}"; shift 2 ;;
    --conn-req-pass) CONN_REQ_PASS="${2:-}"; shift 2 ;;
    --inform-interval) INFORM_INTERVAL="${2:-}"; shift 2 ;;
    --db-pass) DB_PASS="${2:-}"; shift 2 ;;
    --cwmp-port) CWMP_PORT="${2:-}"; shift 2 ;;
    --repo) REPO_URL="${2:-}"; shift 2 ;;
    --branch) BRANCH="${2:-}"; shift 2 ;;
    --local-src) LOCAL_SRC="${2:-}"; shift 2 ;;
    --skip-debloat) SKIP_DEBLOAT=1; shift ;;
    --prune-rust) PRUNE_RUST=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage; exit 1 ;;
  esac
done

if [[ "${EUID}" -ne 0 ]]; then
  echo "[ERROR] Jalankan script ini sebagai root (gunakan sudo)." >&2
  exit 1
fi

export DEBIAN_FRONTEND=noninteractive
export PATH="/root/.cargo/bin:${PATH}"

log()  { echo -e "\n\033[1;36m[ACS-INSTALL]\033[0m $*"; }
warn() { echo -e "\033[1;33m[WARN]\033[0m $*" >&2; }

# 1. Preflight OS check
if [[ -r /etc/os-release ]]; then
  # shellcheck disable=SC1091
  source /etc/os-release
else
  echo "[ERROR] /etc/os-release tidak ditemukan." >&2
  exit 1
fi

case "${ID:-}" in
  debian|ubuntu) ;;
  *)
    warn "OS '${ID:-unknown}' belum diuji resmi; script ini dirancang untuk Debian 12/13 & Ubuntu 22.04/24.04."
    ;;
esac

TOTAL_RAM_MB=$(awk '/MemTotal/ {printf "%d", $2/1024}' /proc/meminfo)
CPU_CORES=$(nproc 2>/dev/null || echo 1)
log "Detected OS: ${PRETTY_NAME:-$ID} | CPU: ${CPU_CORES} | RAM: ${TOTAL_RAM_MB} MB"

# 2. Auto-Swap (2 GB) for low-RAM VPS (< 3.5 GB) if no swap active
if [[ "${TOTAL_RAM_MB}" -lt 3500 ]] && [[ -z "$(swapon --show --noheadings 2>/dev/null || true)" ]]; then
  log "RAM < 3.5 GB dan belum ada swap — membuat swapfile 2 GB untuk keamanan kompilasi Rust..."
  if ! [[ -f /swapfile ]]; then
    if fallocate -l 2G /swapfile 2>/dev/null || dd if=/dev/zero of=/swapfile bs=1M count=2048 status=none; then
      chmod 600 /swapfile
      if mkswap /swapfile >/dev/null && swapon /swapfile 2>/dev/null; then
        if ! grep -q '^/swapfile ' /etc/fstab; then
          echo '/swapfile none swap sw 0 0' >> /etc/fstab
        fi
        log "Swap 2 GB aktif."
      else
        warn "Host virtualisasi tidak mengizinkan swapon; lanjut tanpa swap."
        rm -f /swapfile
      fi
    else
      warn "Gagal membuat /swapfile; lanjut tanpa swap."
    fi
  fi
fi

# 3. Extreme Lightweight OS Tuning
if [[ "${SKIP_DEBLOAT}" -eq 0 ]]; then
  BLOAT_PKGS=(snapd multipath-tools fwupd udisks2 modemmanager packagekit landscape-common)
  TO_PURGE=()
  for pkg in "${BLOAT_PKGS[@]}"; do
    if dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q "install ok installed"; then
      TO_PURGE+=("$pkg")
    fi
  done
  if [[ "${#TO_PURGE[@]}" -gt 0 ]]; then
    log "Menghapus bloat packages: ${TO_PURGE[*]}"
    apt-get purge -y "${TO_PURGE[@]}" || true
    apt-get autoremove --purge -y || true
  fi
fi

log "Membatasi ukuran log systemd-journald & tuning sysctl jaringan..."
mkdir -p /etc/systemd/journald.conf.d
cat > /etc/systemd/journald.conf.d/99-acs-limit.conf <<'EOF'
[Journal]
SystemMaxUse=50M
RuntimeMaxUse=20M
MaxRetentionSec=14day
EOF
systemctl restart systemd-journald || true

cat > /etc/sysctl.d/99-acs-rust.conf <<'EOF'
net.core.somaxconn = 4096
net.ipv4.tcp_tw_reuse = 1
net.ipv4.ip_forward = 1
net.ipv4.conf.all.rp_filter = 0
net.ipv4.conf.default.rp_filter = 0
fs.file-max = 65535
vm.swappiness = 10
EOF
sysctl --system >/dev/null 2>&1 || true

# 4. Install Minimal Dependencies
log "Menginstall paket minimal (PostgreSQL, Nginx, UFW, build-essential)..."
apt-get update -y
PKGS=(
  curl ca-certificates git build-essential pkg-config
  postgresql postgresql-client nginx ufw openssl
)
if [[ -n "${DOMAIN}" ]]; then
  PKGS+=(certbot python3-certbot-nginx)
fi
apt-get install -y --no-install-recommends "${PKGS[@]}"

# 5. PostgreSQL Lightweight Tuning & Database Provisioning
PG_VER=$(find /etc/postgresql -mindepth 1 -maxdepth 1 -type d -printf '%f\n' 2>/dev/null | sort -V | tail -n 1 || true)
if [[ -z "${PG_VER}" ]]; then
  echo "[ERROR] Direktori konfigurasi PostgreSQL tidak ditemukan di /etc/postgresql." >&2
  exit 1
fi

PG_CONF_DIR="/etc/postgresql/${PG_VER}/main"
mkdir -p "${PG_CONF_DIR}/conf.d"
if [[ -f "${PG_CONF_DIR}/postgresql.conf" ]] && ! grep -Eq "^[[:space:]]*include_dir[[:space:]]*=[[:space:]]*'conf\.d'" "${PG_CONF_DIR}/postgresql.conf"; then
  echo "include_dir = 'conf.d'" >> "${PG_CONF_DIR}/postgresql.conf"
fi

if [[ "${TOTAL_RAM_MB}" -le 2500 ]]; then
  PG_SHARED_BUFFERS="128MB"
  PG_EFFECTIVE_CACHE="512MB"
  PG_MAINT_MEM="64MB"
  PG_MAX_CONN="40"
else
  PG_SHARED_BUFFERS="256MB"
  PG_EFFECTIVE_CACHE="1GB"
  PG_MAINT_MEM="128MB"
  PG_MAX_CONN="60"
fi

log "Tuning PostgreSQL ${PG_VER} (shared_buffers=${PG_SHARED_BUFFERS}, max_connections=${PG_MAX_CONN})..."
cat > "${PG_CONF_DIR}/conf.d/99-acs-light.conf" <<EOF
listen_addresses = '127.0.0.1'
shared_buffers = ${PG_SHARED_BUFFERS}
effective_cache_size = ${PG_EFFECTIVE_CACHE}
work_mem = 4MB
maintenance_work_mem = ${PG_MAINT_MEM}
max_connections = ${PG_MAX_CONN}
wal_buffers = 4MB
checkpoint_completion_target = 0.9
random_page_cost = 1.1
EOF

systemctl enable postgresql
systemctl restart postgresql

# Preserve existing secrets on re-run
if [[ -f "${ENV_FILE}" ]]; then
  log "File ${ENV_FILE} sudah ada — mempertahankan konfigurasi & kredensial yang sudah tersimpan."
  EXISTING_API_KEY=$(grep -E '^(API_KEY|ADMIN_API_KEY)=' "${ENV_FILE}" | head -n1 | cut -d= -f2- || true)
  if [[ -n "${EXISTING_API_KEY}" ]]; then
    API_KEY="${EXISTING_API_KEY}"
  fi
else
  [[ -n "${DB_PASS}" ]] || DB_PASS=$(openssl rand -hex 24)
  [[ -n "${API_KEY}" ]] || API_KEY=$(openssl rand -hex 32)

  log "Membuat role PostgreSQL 'acs_user' dan database 'acs_rust'..."
  (
    cd /tmp
    runuser -u postgres -- psql -v ON_ERROR_STOP=1 -v "pw=${DB_PASS}" <<'EOSQL'
SELECT format('CREATE ROLE acs_user LOGIN PASSWORD %L', :'pw')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'acs_user')\gexec
SELECT format('ALTER ROLE acs_user WITH PASSWORD %L', :'pw')\gexec
SELECT 'CREATE DATABASE acs_rust OWNER acs_user'
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'acs_rust')\gexec
EOSQL
  )
fi

# 6. System User, Repo & Release Build
if ! id -u acs >/dev/null 2>&1; then
  useradd --system --home-dir "${APP_DIR}" --shell /usr/sbin/nologin acs
fi

mkdir -p "${APP_DIR}" "${DASH_DIR}" "${REPO_DIR}"
chown root:root "${APP_DIR}"
chmod 0755 "${APP_DIR}" "${DASH_DIR}"

if [[ -n "${LOCAL_SRC}" ]]; then
  log "Menggunakan source lokal dari ${LOCAL_SRC}..."
  if [[ "$(readlink -f "${LOCAL_SRC}")" != "$(readlink -f "${REPO_DIR}")" ]]; then
    rm -rf "${REPO_DIR}"
    mkdir -p "${REPO_DIR}"
    cp -a "${LOCAL_SRC}/." "${REPO_DIR}/"
  fi
elif [[ -d "${REPO_DIR}/.git" ]]; then
  log "Memperbarui source repository di ${REPO_DIR}..."
  git -C "${REPO_DIR}" fetch origin "${BRANCH}"
  git -C "${REPO_DIR}" checkout "${BRANCH}"
  git -C "${REPO_DIR}" pull --ff-only origin "${BRANCH}"
else
  log "Clone repository ${REPO_URL} (branch: ${BRANCH})..."
  rm -rf "${REPO_DIR}"
  git clone --branch "${BRANCH}" --depth 1 "${REPO_URL}" "${REPO_DIR}"
fi

if ! command -v cargo >/dev/null 2>&1; then
  log "Menginstall Rust toolchain minimal (rustup)..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
  export PATH="/root/.cargo/bin:${PATH}"
fi

BUILD_JOBS=2
if [[ "${TOTAL_RAM_MB}" -lt 1500 ]]; then
  BUILD_JOBS=1
fi

log "Compile release binary acs-rust (CARGO_BUILD_JOBS=${BUILD_JOBS})..."
(
  cd "${REPO_DIR}"
  if ! CARGO_BUILD_JOBS="${BUILD_JOBS}" cargo build --release --locked; then
    warn "cargo build --release --locked gagal, mencoba ulang tanpa --locked..."
    CARGO_BUILD_JOBS="${BUILD_JOBS}" cargo build --release
  fi
)

install -m 0755 -o acs -g acs "${REPO_DIR}/target/release/acs-rust" "${BIN_PATH}.new"
strip "${BIN_PATH}.new" 2>/dev/null || true
mv -f "${BIN_PATH}.new" "${BIN_PATH}"

log "Menyinkronkan dashboard statis ke ${DASH_DIR}..."
rm -rf "${DASH_DIR:?}/"*
cp -a "${REPO_DIR}/dashboard/." "${DASH_DIR}/"
chmod -R a+rX "${DASH_DIR}"

if [[ "${PRUNE_RUST}" -eq 1 ]]; then
  log "Membersihkan Rust toolchain & cache build (--prune-rust)..."
  rm -rf /root/.cargo /root/.rustup "${REPO_DIR}/target"
fi

# 7. Write .env (if not present)
if ! [[ -f "${ENV_FILE}" ]]; then
  CORS_ORIGIN="*"
  if [[ -n "${DOMAIN}" ]]; then
    CORS_ORIGIN="https://${DOMAIN}"
  fi
  cat > "${ENV_FILE}" <<EOF
DATABASE_URL=postgres://acs_user:${DB_PASS}@127.0.0.1:5432/acs_rust
BIND_ADDR=127.0.0.1:${INTERNAL_PORT}
API_KEY=${API_KEY}
CWMP_USERNAME=${CWMP_USER}
CWMP_PASSWORD=${CWMP_PASS}
CONN_REQ_USERNAME=${CONN_REQ_USER}
CONN_REQ_PASSWORD=${CONN_REQ_PASS}
INFORM_INTERVAL=${INFORM_INTERVAL}
DEBUG_CWMP=false
BUFFER_FLUSH_INTERVAL_SECS=30
CONN_REQ_TIMEOUT_SECS=10
ALLOW_LOOPBACK_CONN_REQ=false
DB_MAX_CONNECTIONS=20
TASK_RETENTION_DAYS=30
CORS_ALLOW_ORIGIN=${CORS_ORIGIN}
OPENROUTER_API_KEY=${OPENROUTER_KEY}
OPENROUTER_BASE_URL=https://openrouter.ai/api/v1
OPENROUTER_DEFAULT_MODEL=google/gemini-2.5-flash
RUST_LOG=acs_rust=info,tower_http=warn
EOF
  chown acs:acs "${ENV_FILE}"
  chmod 0600 "${ENV_FILE}"
fi

# 8. Install & Start systemd service
log "Memasang dan menjalankan service systemd acs-rust..."
cp "${REPO_DIR}/deploy/acs-rust.service" /etc/systemd/system/acs-rust.service
systemctl daemon-reload
systemctl enable acs-rust
systemctl restart acs-rust

HEALTH_OK=0
for _ in $(seq 1 20); do
  if curl -fsS "http://127.0.0.1:${INTERNAL_PORT}/health" >/dev/null 2>&1; then
    HEALTH_OK=1
    break
  fi
  sleep 1
done

if [[ "${HEALTH_OK}" -ne 1 ]]; then
  echo "[ERROR] acs-rust gagal merespons /health dalam 20 detik." >&2
  journalctl -u acs-rust -n 40 --no-pager >&2 || true
  exit 1
fi

# 9. Configure Nginx + Optional Certbot HTTPS
log "Mengonfigurasi Nginx reverse proxy + dashboard statis..."
cat > /etc/nginx/conf.d/acs-ratelimit.conf <<'EOF'
limit_req_zone $binary_remote_addr zone=acs_api:10m rate=15r/s;
limit_req_zone $binary_remote_addr zone=acs_cwmp:10m rate=60r/s;
EOF

SERVER_NAME="_"
if [[ -n "${DOMAIN}" ]]; then
  SERVER_NAME="${DOMAIN}"
fi

cat > /etc/nginx/sites-available/acs-rust.conf <<EOF
server {
    listen 80;
    server_name ${SERVER_NAME};

    client_max_body_size 4m;

    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Referrer-Policy strict-origin-when-cross-origin always;

    location / {
        root ${DASH_DIR};
        index index.html;
        try_files \$uri \$uri/ /index.html;
        add_header Cache-Control "no-cache" always;
    }

    location /api/v1/ai/ {
        limit_req zone=acs_api burst=30 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_read_timeout 120s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /api/v1/ {
        limit_req zone=acs_api burst=30 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /cwmp {
        limit_req zone=acs_cwmp burst=120 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /cwmp/ {
        limit_req zone=acs_cwmp burst=120 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /health {
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
    }
}

server {
    listen ${CWMP_PORT};
    server_name _;

    client_max_body_size 4m;

    location = / {
        limit_req zone=acs_cwmp burst=120 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /cwmp {
        limit_req zone=acs_cwmp burst=120 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /cwmp/ {
        limit_req zone=acs_cwmp burst=120 nodelay;
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /health {
        proxy_pass http://127.0.0.1:${INTERNAL_PORT};
        proxy_http_version 1.1;
    }

    location / {
        return 404;
    }
}
EOF

rm -f /etc/nginx/sites-enabled/default
ln -sf /etc/nginx/sites-available/acs-rust.conf /etc/nginx/sites-enabled/acs-rust.conf
nginx -t
systemctl enable nginx
systemctl reload nginx || systemctl restart nginx

if [[ -n "${DOMAIN}" ]]; then
  log "Memasang sertifikat SSL Let's Encrypt untuk ${DOMAIN}..."
  CERTBOT_ARGS=(--nginx -d "${DOMAIN}" --non-interactive --agree-tos --redirect)
  if [[ -n "${EMAIL}" ]]; then
    CERTBOT_ARGS+=(-m "${EMAIL}")
  else
    CERTBOT_ARGS+=(--register-unsafely-without-email)
  fi
  if ! certbot "${CERTBOT_ARGS[@]}"; then
    warn "Certbot gagal (pastikan DNS A record ${DOMAIN} sudah mengarah ke IP VPS ini)."
    warn "Jalankan ulang nanti: sudo certbot --nginx -d ${DOMAIN}"
  fi
fi

# 10. Safe UFW Firewall
log "Mengaktifkan firewall UFW (mendeteksi port SSH agar tidak terkunci)..."
ufw allow 22/tcp >/dev/null || true
SSH_PORTS=$(grep -RhoE '^[[:space:]]*Port[[:space:]]+[0-9]+' /etc/ssh/sshd_config /etc/ssh/sshd_config.d/*.conf 2>/dev/null | awk '{print $2}' | sort -u || true)
for p in ${SSH_PORTS}; do
  ufw allow "${p}/tcp" >/dev/null || true
done
ufw allow 80/tcp >/dev/null
ufw allow 443/tcp >/dev/null
ufw allow "${CWMP_PORT}/tcp" >/dev/null
ufw --force enable >/dev/null

# 11. Install acs-update helper
install -m 0755 "${REPO_DIR}/deploy/update-vps.sh" /usr/local/bin/acs-update

# 12. Print Summary
PUBLIC_IP=$(curl -fsS --max-time 4 https://api.ipify.org 2>/dev/null || hostname -I | awk '{print $1}')
DASH_URL="http://${PUBLIC_IP}/"
if [[ -n "${DOMAIN}" ]]; then
  DASH_URL="https://${DOMAIN}/"
fi

echo ""
echo "================================================================="
echo "  ACS RUST SINGLE-TENANT BERHASIL TERINSTALL & BERJALAN"
echo "================================================================="
echo "  Dashboard URL  : ${DASH_URL}"
echo "  CWMP ONT URL   : http://${PUBLIC_IP}:${CWMP_PORT}/"
if [[ -n "${DOMAIN}" ]]; then
echo "  CWMP HTTPS URL : https://${DOMAIN}/cwmp"
fi
echo "  API Key        : ${API_KEY}"
echo "  Config (.env)  : ${ENV_FILE}"
echo "  Update App     : sudo acs-update"
echo "  Logs           : sudo journalctl -u acs-rust -f"
echo "================================================================="
free -h
