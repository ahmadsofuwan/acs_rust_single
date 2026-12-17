-- Auto-sync PPPoE username & Uptime on TR-098 ONTs and include 2 PERIODIC for Connection Request Auth

INSERT INTO provisioning_presets (
    name, description, priority, is_active, events, match_filter,
    cooldown_secs, force_on_bootstrap, actions
)
VALUES (
    'PPPoE & Uptime Telemetry Sync (TR-098)',
    'Otomatis menarik PPPoE username, IP WAN, dan UpTime dari WANConnectionDevice agar pencarian pelanggan di billing/OneclikPro selalu akurat.',
    140,
    TRUE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT","2 PERIODIC"]'::jsonb,
    '{"data_model": "TR-098"}'::jsonb,
    3600,
    TRUE,
    '[
        {
            "type": "REFRESH",
            "parameters": [
                "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.",
                "InternetGatewayDevice.DeviceInfo.UpTime"
            ]
        }
    ]'::jsonb
)
ON CONFLICT (name) DO NOTHING;

UPDATE provisioning_presets
SET events = '["ON_NEW","0 BOOTSTRAP","1 BOOT","2 PERIODIC"]'::jsonb,
    updated_at = NOW()
WHERE name = 'Connection Request Auth (Auto-Set)'
  AND NOT (events ? '2 PERIODIC');
