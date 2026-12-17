#!/usr/bin/env bash
set -euo pipefail

PORT="${1:-8080}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DASHBOARD_DIR="$(dirname "$SCRIPT_DIR")/dashboard"

echo "Dashboard aktif di http://127.0.0.1:${PORT}"
echo "Tekan Ctrl+C untuk mematikan (0 MB RAM saat tidak digunakan)."

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$DASHBOARD_DIR"
