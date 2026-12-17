#!/usr/bin/env bash
set -euo pipefail

# ACS Rust — Fast Zero-Hassle VPS Updater
# Installed to /usr/local/bin/acs-update

APP_DIR="/opt/acs-rust"
REPO_DIR="${APP_DIR}/repo"
DASH_DIR="${APP_DIR}/dashboard"
BIN_PATH="${APP_DIR}/acs-rust"
ENV_FILE="${APP_DIR}/.env"
BRANCH=""
NO_PULL=0

usage() {
  cat <<'EOF'
ACS Rust — VPS Updater

Usage:
  sudo acs-update [OPTIONS]

Options:
  --branch <name>   Pindah & pull ke branch tertentu (opsional)
  --no-pull         Lewati git pull, langsung compile ulang dari repo lokal
  -h, --help        Tampilkan bantuan ini
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --branch) BRANCH="${2:-}"; shift 2 ;;
    --no-pull) NO_PULL=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage; exit 1 ;;
  esac
done

if [[ "${EUID}" -ne 0 ]]; then
  echo "[ERROR] Jalankan sebagai root: sudo acs-update" >&2
  exit 1
fi

export PATH="/root/.cargo/bin:${PATH}"

if ! [[ -d "${REPO_DIR}/.git" ]]; then
  echo "[ERROR] Repository tidak ditemukan di ${REPO_DIR}." >&2
  exit 1
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "[ACS-UPDATE] Rust toolchain tidak ditemukan (mungkin terhapus --prune-rust), menginstall ulang..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
  export PATH="/root/.cargo/bin:${PATH}"
fi

if [[ "${NO_PULL}" -eq 0 ]]; then
  if [[ -z "${BRANCH}" ]]; then
    BRANCH=$(git -C "${REPO_DIR}" rev-parse --abbrev-ref HEAD 2>/dev/null || echo "main")
  fi
  echo "[ACS-UPDATE] Menarik update terbaru dari origin/${BRANCH}..."
  git -C "${REPO_DIR}" fetch origin "${BRANCH}"
  git -C "${REPO_DIR}" checkout "${BRANCH}"
  git -C "${REPO_DIR}" pull --ff-only origin "${BRANCH}"
fi

TOTAL_RAM_MB=$(awk '/MemTotal/ {printf "%d", $2/1024}' /proc/meminfo)
BUILD_JOBS=2
if [[ "${TOTAL_RAM_MB}" -lt 1500 ]]; then
  BUILD_JOBS=1
fi

echo "[ACS-UPDATE] Compile binary release (CARGO_BUILD_JOBS=${BUILD_JOBS})..."
(
  cd "${REPO_DIR}"
  if ! CARGO_BUILD_JOBS="${BUILD_JOBS}" cargo build --release --locked; then
    CARGO_BUILD_JOBS="${BUILD_JOBS}" cargo build --release
  fi
)

install -m 0755 -o acs -g acs "${REPO_DIR}/target/release/acs-rust" "${BIN_PATH}.new"
strip "${BIN_PATH}.new" 2>/dev/null || true
mv -f "${BIN_PATH}.new" "${BIN_PATH}"

echo "[ACS-UPDATE] Menyinkronkan dashboard statis..."
rm -rf "${DASH_DIR:?}/"*
cp -a "${REPO_DIR}/dashboard/." "${DASH_DIR}/"
chmod -R a+rX "${DASH_DIR}"

if ! cmp -s "${REPO_DIR}/deploy/acs-rust.service" /etc/systemd/system/acs-rust.service 2>/dev/null; then
  cp "${REPO_DIR}/deploy/acs-rust.service" /etc/systemd/system/acs-rust.service
  systemctl daemon-reload
fi

install -m 0755 "${REPO_DIR}/deploy/update-vps.sh" /usr/local/bin/acs-update

echo "[ACS-UPDATE] Restarting acs-rust..."
systemctl restart acs-rust

BIND_ADDR=$(grep -E '^BIND_ADDR=' "${ENV_FILE}" 2>/dev/null | head -n1 | cut -d= -f2- || echo "127.0.0.1:17547")
HEALTH_HOST_PORT="${BIND_ADDR/0.0.0.0:/127.0.0.1:}"

HEALTH_OK=0
for _ in $(seq 1 20); do
  if curl -fsS "http://${HEALTH_HOST_PORT}/health" >/dev/null 2>&1; then
    HEALTH_OK=1
    break
  fi
  sleep 1
done

if [[ "${HEALTH_OK}" -ne 1 ]]; then
  echo "[ERROR] acs-rust gagal merespons /health setelah restart." >&2
  journalctl -u acs-rust -n 30 --no-pager >&2 || true
  exit 1
fi

COMMIT_SHA=$(git -C "${REPO_DIR}" rev-parse --short HEAD 2>/dev/null || echo "unknown")
echo "[ACS-UPDATE] Selesai! Versi aktif: ${COMMIT_SHA}"
free -h
