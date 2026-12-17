-- Dynamic Multi-Vendor ONT Device Profiles

CREATE TABLE IF NOT EXISTS device_profiles (
    id BIGSERIAL PRIMARY KEY,
    name VARCHAR(128) NOT NULL UNIQUE,
    oui VARCHAR(16),
    manufacturer VARCHAR(128),
    product_class VARCHAR(128),
    priority INT NOT NULL DEFAULT 100,
    data_model VARCHAR(16) NOT NULL DEFAULT 'TR-098',
    param_map JSONB NOT NULL DEFAULT '{}'::jsonb,
    refresh_paths JSONB NOT NULL DEFAULT '[]'::jsonb,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_device_profiles_active_priority
    ON device_profiles(priority DESC, id ASC)
    WHERE is_active = TRUE;

INSERT INTO device_profiles (name, manufacturer, priority, data_model, param_map, refresh_paths)
VALUES
(
    'Huawei GPON (Default)',
    'Huawei',
    50,
    'TR-098',
    '{
        "rx_power": [
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower"
        ],
        "tx_power": [
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower"
        ],
        "temperature": [
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature"
        ],
        "ssid_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID",
        "wifi_password_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.PreSharedKey",
        "wifi_password_fallback_templates": [
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.KeyPassphrase"
        ],
        "pppoe_username": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username"
        ],
        "external_ip": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.ExternalIPAddress",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANIPConnection.*.ExternalIPAddress"
        ]
    }'::jsonb,
    '[
        "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
        "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
        "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower",
        "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower",
        "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature"
    ]'::jsonb
),
(
    'ZTE GPON (Default)',
    'ZTE',
    50,
    'TR-098',
    '{
        "rx_power": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower"
        ],
        "tx_power": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TXPower"
        ],
        "temperature": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TransceiverTemperature"
        ],
        "ssid_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID",
        "wifi_password_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.KeyPassphrase",
        "wifi_password_fallback_templates": [
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.PreSharedKey",
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.KeyPassphrase"
        ],
        "pppoe_username": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username"
        ],
        "external_ip": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.ExternalIPAddress",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANIPConnection.*.ExternalIPAddress"
        ]
    }'::jsonb,
    '[
        "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
        "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
        "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower",
        "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower",
        "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature"
    ]'::jsonb
),
(
    'Fiberhome GPON (Default)',
    'Fiberhome',
    50,
    'TR-098',
    '{
        "rx_power": [
            "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_FH_Optical.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower"
        ],
        "tx_power": [
            "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_FH_Optical.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TXPower"
        ],
        "temperature": [
            "InternetGatewayDevice.WANDevice.1.X_FH_Optical.Temperature",
            "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature"
        ],
        "ssid_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID",
        "wifi_password_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.PreSharedKey",
        "wifi_password_fallback_templates": [
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.KeyPassphrase"
        ],
        "pppoe_username": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username"
        ],
        "external_ip": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.ExternalIPAddress",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANIPConnection.*.ExternalIPAddress"
        ]
    }'::jsonb,
    '[
        "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
        "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
        "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower",
        "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower"
    ]'::jsonb
),
(
    'TR-181 Generic (Default)',
    NULL,
    10,
    'TR-181',
    '{
        "rx_power": [
            "Device.Optical.Interface.1.OpticalSignalLevel",
            "Device.Optical.Interface.1.RxPower"
        ],
        "tx_power": [
            "Device.Optical.Interface.1.TransmitOpticalLevel",
            "Device.Optical.Interface.1.TxPower"
        ],
        "temperature": [
            "Device.Optical.Interface.1.Temperature"
        ],
        "ssid_template": "Device.WiFi.SSID.{i}.SSID",
        "wifi_password_template": "Device.WiFi.AccessPoint.{i}.Security.KeyPassphrase",
        "wifi_password_fallback_templates": [],
        "pppoe_username": [
            "Device.PPP.Interface.*.Username"
        ],
        "external_ip": [
            "Device.IP.Interface.*.IPv4Address.*.IPAddress"
        ]
    }'::jsonb,
    '[
        "Device.DeviceInfo.SoftwareVersion",
        "Device.ManagementServer.ConnectionRequestURL",
        "Device.Optical.Interface.1.OpticalSignalLevel",
        "Device.Optical.Interface.1.TransmitOpticalLevel",
        "Device.Optical.Interface.1.Temperature",
        "Device.WiFi.SSID.1.SSID"
    ]'::jsonb
)
ON CONFLICT (name) DO NOTHING;
