#!/usr/bin/env bash
set -euo pipefail

# Remove Nginx rate limits and tune Nginx + kernel for thousands of req/s.
if [[ "${EUID}" -ne 0 ]]; then
  echo "[ERROR] Jalankan sebagai root: sudo bash $0" >&2
  exit 1
fi

ENV_FILE="/opt/acs-rust/.env"
BIND_ADDR=$(grep -E '^BIND_ADDR=' "${ENV_FILE}" 2>/dev/null | head -n1 | cut -d= -f2- || echo "127.0.0.1:17547")
INTERNAL_PORT="${BIND_ADDR##*:}"
if ! [[ "${INTERNAL_PORT}" =~ ^[0-9]+$ ]]; then
  INTERNAL_PORT="17547"
fi

SERVER_NAME=$(grep -E '^\s*server_name\s+' /etc/nginx/sites-available/acs-rust.conf 2>/dev/null | head -n1 | awk '{print $2}' | tr -d ';' || echo "_")
if [[ -z "${SERVER_NAME}" ]]; then
  SERVER_NAME="_"
fi

rm -f /etc/nginx/conf.d/acs-ratelimit.conf

if [[ -f /etc/nginx/nginx.conf ]]; then
  if ! grep -qE '^\s*worker_rlimit_nofile\s+' /etc/nginx/nginx.conf; then
    sed -i '1i worker_rlimit_nofile 65535;' /etc/nginx/nginx.conf
  fi
  sed -i -E 's/^\s*worker_connections\s+[0-9]+;/\tworker_connections 8192;/' /etc/nginx/nginx.conf
  sed -i -E 's/^\s*#\s*multi_accept\s+on;/\tmulti_accept on;/' /etc/nginx/nginx.conf
fi

cat > /etc/nginx/sites-available/acs-rust.conf <<EOF
upstream acs_backend {
    server 127.0.0.1:${INTERNAL_PORT};
    keepalive 256;
    keepalive_requests 10000;
    keepalive_timeout 60s;
}

server {
    listen 80;
    server_name ${SERVER_NAME};

    client_max_body_size 4m;

    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Referrer-Policy strict-origin-when-cross-origin always;

    location / {
        root /opt/acs-rust/dashboard;
        index index.html;
        try_files \$uri \$uri/ /index.html;
        add_header Cache-Control "no-cache" always;
    }

    location /api/v1/ai/ {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_read_timeout 120s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /api/v1/ {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /cwmp {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /cwmp/ {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location = /health {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
    }
}

server {
    listen 7547 backlog=4096;
    server_name _;

    access_log off;
    client_max_body_size 5m;

    location ^~ /api/ {
        return 404;
    }

    location = /health {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
    }

    location / {
        proxy_pass http://acs_backend;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_buffering off;
        proxy_read_timeout 60s;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }
}
EOF

ln -sf /etc/nginx/sites-available/acs-rust.conf /etc/nginx/sites-enabled/acs-rust.conf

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

nginx -t
systemctl reload nginx
echo "[OK] Nginx rate limit dihapus & keepalive/backlog=4096 aktif."
