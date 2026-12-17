use std::collections::HashMap;
use std::sync::RwLock;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::cwmp::parser::DataModel;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileParamMap {
    #[serde(default)]
    pub rx_power: Vec<String>,
    #[serde(default)]
    pub tx_power: Vec<String>,
    #[serde(default)]
    pub temperature: Vec<String>,
    #[serde(default)]
    pub ssid_template: Option<String>,
    #[serde(default)]
    pub wifi_password_template: Option<String>,
    #[serde(default)]
    pub wifi_password_fallback_templates: Vec<String>,
    #[serde(default)]
    pub pppoe_username: Vec<String>,
    #[serde(default)]
    pub external_ip: Vec<String>,
    #[serde(default)]
    pub rx_power_scale: Option<f32>,
    #[serde(default)]
    pub tx_power_scale: Option<f32>,
    #[serde(default)]
    pub temperature_scale: Option<f32>,
    #[serde(default)]
    pub rx_power_formula: Option<String>,
    #[serde(default)]
    pub tx_power_formula: Option<String>,
    #[serde(default)]
    pub custom_fields: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub capabilities: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceProfileRow {
    pub id: i64,
    pub name: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub priority: i32,
    pub data_model: String,
    pub param_map: serde_json::Value,
    pub refresh_paths: serde_json::Value,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub id: i64,
    pub name: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub priority: i32,
    pub data_model: String,
    pub param_map: ProfileParamMap,
    pub refresh_paths: Vec<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<DeviceProfileRow> for DeviceProfile {
    fn from(row: DeviceProfileRow) -> Self {
        let param_map = serde_json::from_value::<ProfileParamMap>(row.param_map).unwrap_or_default();
        let refresh_paths =
            serde_json::from_value::<Vec<String>>(row.refresh_paths).unwrap_or_default();
        Self {
            id: row.id,
            name: row.name,
            oui: row.oui,
            manufacturer: row.manufacturer,
            product_class: row.product_class,
            priority: row.priority,
            data_model: row.data_model,
            param_map,
            refresh_paths,
            is_active: row.is_active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, Default)]
pub struct ProfileStore {
    profiles: RwLock<Vec<DeviceProfile>>,
}

impl ProfileStore {
    pub fn new() -> Self {
        Self {
            profiles: RwLock::new(Vec::new()),
        }
    }

    pub async fn load_from_db(&self, pool: &PgPool) -> Result<(), sqlx::Error> {
        let rows = sqlx::query_as::<_, DeviceProfileRow>(
            "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                    param_map, refresh_paths, is_active, created_at, updated_at
             FROM device_profiles
             WHERE is_active = TRUE
             ORDER BY priority DESC, id ASC",
        )
        .fetch_all(pool)
        .await?;

        let parsed: Vec<DeviceProfile> = rows.into_iter().map(DeviceProfile::from).collect();
        if let Ok(mut guard) = self.profiles.write() {
            *guard = parsed;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn set_profiles_for_test(&self, profiles: Vec<DeviceProfile>) {
        if let Ok(mut guard) = self.profiles.write() {
            *guard = profiles;
        }
    }

    pub fn resolve(
        &self,
        oui: Option<&str>,
        manufacturer: Option<&str>,
        product_class: Option<&str>,
        data_model: DataModel,
    ) -> Option<DeviceProfile> {
        let guard = self.profiles.read().ok()?;
        let mut best: Option<(i32, i32, &DeviceProfile)> = None;

        for prof in guard.iter().filter(|p| p.is_active) {
            let mut specificity = 0;

            if let Some(p_oui) = prof.oui.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                match oui.map(str::trim) {
                    Some(d_oui) if d_oui.eq_ignore_ascii_case(p_oui) => specificity += 40,
                    _ => continue,
                }
            }

            if let Some(p_pc) = prof
                .product_class
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match product_class.map(|s| s.to_ascii_lowercase()) {
                    Some(d_pc) if d_pc.contains(&p_pc.to_ascii_lowercase()) => specificity += 30,
                    _ => continue,
                }
            }

            if let Some(p_mfg) = prof
                .manufacturer
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match manufacturer.map(|s| s.to_ascii_lowercase()) {
                    Some(d_mfg) if d_mfg.contains(&p_mfg.to_ascii_lowercase()) => specificity += 20,
                    _ => continue,
                }
            }

            let dm_upper = prof.data_model.trim().to_ascii_uppercase();
            if !dm_upper.is_empty() && dm_upper != "ANY" {
                let matches_dm = match data_model {
                    DataModel::Tr098 => dm_upper == "TR-098" || dm_upper == "TR098",
                    DataModel::Tr181 => dm_upper == "TR-181" || dm_upper == "TR181",
                };
                if !matches_dm {
                    continue;
                }
                specificity += 5;
            }

            let replace = match best {
                None => true,
                Some((best_prio, best_spec, _)) => {
                    (prof.priority, specificity) > (best_prio, best_spec)
                }
            };
            if replace {
                best = Some((prof.priority, specificity, prof));
            }
        }

        best.map(|(_, _, p)| p.clone())
    }
}

pub fn path_matches(pattern: &str, actual: &str) -> bool {
    let p_segs: Vec<&str> = pattern.split('.').collect();
    let a_segs: Vec<&str> = actual.split('.').collect();
    if p_segs.len() != a_segs.len() {
        return false;
    }
    p_segs
        .iter()
        .zip(a_segs.iter())
        .all(|(p, a)| *p == "*" || p.eq_ignore_ascii_case(a))
}

pub fn expand_wlan_template(template: &str, wlan_index: u32) -> String {
    template.replace("{i}", &wlan_index.max(1).to_string())
}

impl DeviceProfile {
    pub fn capability_paths(&self, key: &str) -> Vec<String> {
        let needle = key.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let found = self.param_map.capabilities.get(needle).or_else(|| {
            self.param_map
                .capabilities
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(needle))
                .map(|(_, v)| v)
        });
        found
            .map(|list| {
                list.iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }
}

pub fn builtin_capability_fallbacks(key: &str, data_model: DataModel) -> Vec<&'static str> {
    let k = key.trim().to_ascii_lowercase();
    match (data_model, k.as_str()) {
        (DataModel::Tr098, "web_admin_name") => vec![
            "InternetGatewayDevice.User.1.Username",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminName",
            "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName",
        ],
        (DataModel::Tr098, "web_admin_password") => vec![
            "InternetGatewayDevice.User.1.Password",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminPassword",
            "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password",
        ],
        (DataModel::Tr098, "web_user_name") => vec![
            "InternetGatewayDevice.User.2.Username",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserName",
            "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName",
            "InternetGatewayDevice.UserInterface.X_FH_Account.Username",
        ],
        (DataModel::Tr098, "web_user_password") => vec![
            "InternetGatewayDevice.User.2.Password",
            "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword",
            "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password",
            "InternetGatewayDevice.UserInterface.X_FH_Account.Password",
        ],
        (DataModel::Tr181, "web_admin_name") => vec!["Device.Users.User.1.Username"],
        (DataModel::Tr181, "web_admin_password") => vec!["Device.Users.User.1.Password"],
        (DataModel::Tr181, "web_user_name") => vec!["Device.Users.User.2.Username"],
        (DataModel::Tr181, "web_user_password") => vec!["Device.Users.User.2.Password"],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_profile(
        id: i64,
        name: &str,
        oui: Option<&str>,
        mfg: Option<&str>,
        pc: Option<&str>,
        prio: i32,
        dm: &str,
    ) -> DeviceProfile {
        DeviceProfile {
            id,
            name: name.to_string(),
            oui: oui.map(ToString::to_string),
            manufacturer: mfg.map(ToString::to_string),
            product_class: pc.map(ToString::to_string),
            priority: prio,
            data_model: dm.to_string(),
            param_map: ProfileParamMap::default(),
            refresh_paths: Vec::new(),
            is_active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn wildcard_path_matching_works() {
        assert!(path_matches(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"
        ));
        assert!(!path_matches(
            "InternetGatewayDevice.WANDevice.1.WANPPPConnection.*.Username",
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"
        ));
    }

    #[test]
    fn resolves_by_priority_and_specificity() {
        let store = ProfileStore::new();
        store.set_profiles_for_test(vec![
            dummy_profile(1, "ZTE Generic", None, Some("ZTE"), None, 50, "TR-098"),
            dummy_profile(2, "ZTE F670L", None, Some("ZTE"), Some("F670L"), 50, "TR-098"),
            dummy_profile(3, "TR-181", None, None, None, 10, "TR-181"),
        ]);

        let p = store
            .resolve(Some("001E73"), Some("ZTE"), Some("F670L"), DataModel::Tr098)
            .expect("should match F670L");
        assert_eq!(p.name, "ZTE F670L");

        let p2 = store
            .resolve(None, Some("Unknown"), None, DataModel::Tr181)
            .expect("should match TR-181");
        assert_eq!(p2.name, "TR-181");
    }

    #[test]
    fn expands_wlan_template() {
        assert_eq!(
            expand_wlan_template("Device.WiFi.SSID.{i}.SSID", 2),
            "Device.WiFi.SSID.2.SSID"
        );
    }

    #[test]
    fn resolves_capabilities_and_builtin_fallbacks() {
        let mut prof = dummy_profile(10, "ZTE", None, Some("ZTE"), None, 50, "TR-098");
        prof.param_map.capabilities.insert(
            "web_user_password".to_string(),
            vec![
                "InternetGatewayDevice.User.2.Password".to_string(),
                "InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword".to_string(),
            ],
        );

        let paths = prof.capability_paths("WEB_USER_PASSWORD");
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], "InternetGatewayDevice.User.2.Password");

        let fb = builtin_capability_fallbacks("web_admin_password", DataModel::Tr098);
        assert!(fb.contains(&"InternetGatewayDevice.User.1.Password"));
        assert!(builtin_capability_fallbacks("unknown_cap", DataModel::Tr098).is_empty());
    }
}
