-- Native Provisioning Presets (Auto-Setup) & Connection Request Settings

ALTER TABLE acs_settings
    ADD COLUMN IF NOT EXISTS conn_req_username VARCHAR(64) NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS conn_req_password VARCHAR(128) NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS provisioning_presets (
    id BIGSERIAL PRIMARY KEY,
    name VARCHAR(128) NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    priority INT NOT NULL DEFAULT 100,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    events JSONB NOT NULL DEFAULT '["0 BOOTSTRAP","1 BOOT"]'::jsonb,
    match_filter JSONB NOT NULL DEFAULT '{}'::jsonb,
    cooldown_secs INT NOT NULL DEFAULT 0,
    force_on_bootstrap BOOLEAN NOT NULL DEFAULT TRUE,
    actions JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_provisioning_presets_active_prio
    ON provisioning_presets(priority DESC, id ASC)
    WHERE is_active = TRUE;

INSERT INTO provisioning_presets (
    name, description, priority, is_active, events, match_filter,
    cooldown_secs, force_on_bootstrap, actions
)
VALUES
(
    'Inform Interval Lock (First Boot & Periodic)',
    'Otomatis mengunci PeriodicInformEnable=true dan PeriodicInformInterval={inform_interval} saat ONT pertama kali konek, reboot, atau setiap 24 jam.',
    200,
    TRUE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT","2 PERIODIC"]'::jsonb,
    '{}'::jsonb,
    86400,
    TRUE,
    '[
        {
            "type": "SET_PARAMS",
            "parameters": [
                {
                    "name": "{root}.ManagementServer.PeriodicInformEnable",
                    "value": "true",
                    "type": "xsd:boolean",
                    "skip_if_empty": false
                },
                {
                    "name": "{root}.ManagementServer.PeriodicInformInterval",
                    "value": "{inform_interval}",
                    "type": "xsd:unsignedInt",
                    "skip_if_empty": false
                }
            ]
        }
    ]'::jsonb
),
(
    'Connection Request Auth (Auto-Set)',
    'Otomatis menyetel ConnectionRequestUsername & ConnectionRequestPassword pada ONT baru / reboot sesuai pengaturan ACS (dilewati jika kosong).',
    180,
    TRUE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT"]'::jsonb,
    '{}'::jsonb,
    86400,
    TRUE,
    '[
        {
            "type": "SET_PARAMS",
            "parameters": [
                {
                    "name": "{root}.ManagementServer.ConnectionRequestUsername",
                    "value": "{conn_req_username}",
                    "type": "xsd:string",
                    "skip_if_empty": true
                },
                {
                    "name": "{root}.ManagementServer.ConnectionRequestPassword",
                    "value": "{conn_req_password}",
                    "type": "xsd:string",
                    "skip_if_empty": true
                }
            ]
        }
    ]'::jsonb
),
(
    'Initial & Periodic Telemetry Refresh',
    'Otomatis menarik parameter telemetri (RX/TX, suhu, SSID, PPPoE) sesuai Device Profile saat ONT baru, reboot, dan berkala tiap 1 jam.',
    150,
    TRUE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT","2 PERIODIC"]'::jsonb,
    '{}'::jsonb,
    3600,
    TRUE,
    '[
        {
            "type": "REFRESH",
            "parameters": []
        }
    ]'::jsonb
),
(
    'User & Admin Web ONT (Template ZTE)',
    'Template otomatis set akun User & Admin Web GUI ONT (seperti preset useradmin GenieACS). Edit username/password & path sesuai model ONT lalu aktifkan.',
    120,
    FALSE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT"]'::jsonb,
    '{
        "data_model": "TR-098",
        "exclude_manufacturers": ["ZIONCOM", "RAISECOM", "Huawei"]
    }'::jsonb,
    86400,
    TRUE,
    '[
        {
            "type": "SET_PARAMS",
            "parameters": [
                {
                    "name": "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserName",
                    "value": "user",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword",
                    "value": "user1234",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminName",
                    "value": "admin",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminPassword",
                    "value": "Telkomdso123",
                    "type": "xsd:string",
                    "skip_if_empty": false
                }
            ]
        }
    ]'::jsonb
)
ON CONFLICT (name) DO NOTHING;
