-- Single-Tenant TR-069 ACS Schema (GenieACS-style)

CREATE TABLE IF NOT EXISTS acs_settings (
    id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    cwmp_username VARCHAR(64) NOT NULL DEFAULT '',
    cwmp_password VARCHAR(128) NOT NULL DEFAULT '',
    inform_interval INT NOT NULL DEFAULT 300 CHECK (inform_interval >= 10),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS devices (
    id BIGSERIAL PRIMARY KEY,
    serial_number VARCHAR(64) NOT NULL UNIQUE,
    oui VARCHAR(16),
    manufacturer VARCHAR(128),
    product_class VARCHAR(128),
    software_version VARCHAR(128),
    ip_address VARCHAR(64),
    connection_request_url TEXT,
    rx_power REAL,
    tx_power REAL,
    temperature REAL,
    ssid_1 VARCHAR(128),
    pppoe_username VARCHAR(128),
    extra_params JSONB NOT NULL DEFAULT '{}'::jsonb,
    status VARCHAR(20) NOT NULL DEFAULT 'ONLINE',
    last_inform_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS tasks (
    id BIGSERIAL PRIMARY KEY,
    device_id BIGINT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    task_type VARCHAR(64) NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    status VARCHAR(20) NOT NULL DEFAULT 'PENDING',
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    executed_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_tasks_pending
    ON tasks(device_id, created_at ASC)
    WHERE status = 'PENDING';
