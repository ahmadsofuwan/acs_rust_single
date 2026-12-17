-- Multi-ONT Capabilities & Universal TR-098 Fallback Profile

UPDATE device_profiles
SET param_map = jsonb_set(
    param_map,
    '{capabilities}',
    '{
        "web_admin_name": [
            "InternetGatewayDevice.User.1.Username",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminName"
        ],
        "web_admin_password": [
            "InternetGatewayDevice.User.1.Password",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminPassword"
        ],
        "web_user_name": [
            "InternetGatewayDevice.User.2.Username",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserName"
        ],
        "web_user_password": [
            "InternetGatewayDevice.User.2.Password",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword"
        ]
    }'::jsonb,
    true
),
    updated_at = NOW()
WHERE name = 'ZTE GPON (Default)'
  AND NOT (param_map ? 'capabilities');

UPDATE device_profiles
SET param_map = jsonb_set(
    param_map,
    '{capabilities}',
    '{
        "web_admin_name": ["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName"],
        "web_admin_password": ["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password"],
        "web_user_name": ["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName"],
        "web_user_password": ["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password"]
    }'::jsonb,
    true
),
    updated_at = NOW()
WHERE name = 'Huawei GPON (Default)'
  AND NOT (param_map ? 'capabilities');

UPDATE device_profiles
SET param_map = jsonb_set(
    param_map,
    '{capabilities}',
    '{
        "web_admin_name": ["InternetGatewayDevice.User.1.Username"],
        "web_admin_password": ["InternetGatewayDevice.User.1.Password"],
        "web_user_name": [
            "InternetGatewayDevice.UserInterface.X_FH_Account.Username",
            "InternetGatewayDevice.User.2.Username"
        ],
        "web_user_password": [
            "InternetGatewayDevice.UserInterface.X_FH_Account.Password",
            "InternetGatewayDevice.User.2.Password"
        ]
    }'::jsonb,
    true
),
    updated_at = NOW()
WHERE name = 'Fiberhome GPON (Default)'
  AND NOT (param_map ? 'capabilities');

UPDATE device_profiles
SET param_map = jsonb_set(
    param_map,
    '{capabilities}',
    '{
        "web_admin_name": ["Device.Users.User.1.Username"],
        "web_admin_password": ["Device.Users.User.1.Password"],
        "web_user_name": ["Device.Users.User.2.Username"],
        "web_user_password": ["Device.Users.User.2.Password"]
    }'::jsonb,
    true
),
    updated_at = NOW()
WHERE name = 'TR-181 Generic (Default)'
  AND NOT (param_map ? 'capabilities');

INSERT INTO device_profiles (
    name, oui, manufacturer, product_class, priority, data_model, param_map, refresh_paths, is_active
)
VALUES (
    'TR-098 Generic (Universal Fallback)',
    NULL,
    NULL,
    NULL,
    10,
    'TR-098',
    '{
        "rx_power": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower"
        ],
        "tx_power": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TXPower",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TXPower"
        ],
        "temperature": [
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature",
            "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature",
            "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature",
            "InternetGatewayDevice.WANDevice.1.X_FH_Optical.Temperature"
        ],
        "ssid_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID",
        "wifi_password_template": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.KeyPassphrase",
        "wifi_password_fallback_templates": [
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.KeyPassphrase",
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.PreSharedKey"
        ],
        "pppoe_username": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username"
        ],
        "external_ip": [
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.ExternalIPAddress",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANIPConnection.*.ExternalIPAddress"
        ],
        "capabilities": {
            "web_admin_name": [
                "InternetGatewayDevice.User.1.Username",
                "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminName",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName"
            ],
            "web_admin_password": [
                "InternetGatewayDevice.User.1.Password",
                "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminPassword",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password"
            ],
            "web_user_name": [
                "InternetGatewayDevice.User.2.Username",
                "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserName",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName"
            ],
            "web_user_password": [
                "InternetGatewayDevice.User.2.Password",
                "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password"
            ]
        }
    }'::jsonb,
    '[
        "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
        "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"
    ]'::jsonb,
    TRUE
)
ON CONFLICT (name) DO NOTHING;

INSERT INTO provisioning_presets (
    name, description, priority, is_active, events, match_filter,
    cooldown_secs, force_on_bootstrap, actions
)
VALUES (
    'User & Admin Web ONT (Universal Multi-Vendor)',
    'Template universal 1-preset untuk semua merk/firmware ONT (memakai {cap:...} & auto-fallback). Edit username/password lalu aktifkan.',
    120,
    FALSE,
    '["ON_NEW","0 BOOTSTRAP","1 BOOT"]'::jsonb,
    '{}'::jsonb,
    86400,
    TRUE,
    '[
        {
            "type": "SET_PARAMS",
            "parameters": [
                {
                    "name": "{cap:web_user_name}",
                    "value": "user",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "{cap:web_user_password}",
                    "value": "user1234",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "{cap:web_admin_name}",
                    "value": "admin",
                    "type": "xsd:string",
                    "skip_if_empty": false
                },
                {
                    "name": "{cap:web_admin_password}",
                    "value": "Telkomdso123",
                    "type": "xsd:string",
                    "skip_if_empty": false
                }
            ]
        }
    ]'::jsonb
)
ON CONFLICT (name) DO NOTHING;
