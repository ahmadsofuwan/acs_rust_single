use std::sync::RwLock;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::config::Config;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct AcsSettings {
    pub cwmp_username: String,
    #[serde(skip_serializing)]
    pub cwmp_password: String,
    pub conn_req_username: String,
    #[serde(skip_serializing)]
    pub conn_req_password: String,
    pub inform_interval: i32,
    pub updated_at: DateTime<Utc>,
}

impl AcsSettings {
    pub fn auth_enabled(&self) -> bool {
        !self.cwmp_password.is_empty()
    }
}

#[derive(Debug)]
pub struct SettingsStore {
    inner: RwLock<AcsSettings>,
}

impl SettingsStore {
    pub fn new_from_config(cfg: &Config) -> Self {
        Self {
            inner: RwLock::new(AcsSettings {
                cwmp_username: cfg.cwmp_username.clone(),
                cwmp_password: cfg.cwmp_password.clone(),
                conn_req_username: cfg.conn_req_username.clone(),
                conn_req_password: cfg.conn_req_password.clone(),
                inform_interval: cfg.inform_interval.max(10),
                updated_at: Utc::now(),
            }),
        }
    }

    pub async fn load_or_init(&self, pool: &PgPool, cfg: &Config) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO acs_settings (id, cwmp_username, cwmp_password, conn_req_username, conn_req_password, inform_interval)
             VALUES (1, $1, $2, $3, $4, $5)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(&cfg.cwmp_username)
        .bind(&cfg.cwmp_password)
        .bind(&cfg.conn_req_username)
        .bind(&cfg.conn_req_password)
        .bind(cfg.inform_interval.max(10))
        .execute(pool)
        .await?;

        if !cfg.conn_req_username.is_empty() || !cfg.conn_req_password.is_empty() {
            sqlx::query(
                "UPDATE acs_settings
                 SET conn_req_username = $1, conn_req_password = $2
                 WHERE id = 1 AND conn_req_username = '' AND conn_req_password = ''",
            )
            .bind(&cfg.conn_req_username)
            .bind(&cfg.conn_req_password)
            .execute(pool)
            .await?;
        }

        let row = sqlx::query_as::<_, AcsSettings>(
            "SELECT cwmp_username, cwmp_password, conn_req_username, conn_req_password, inform_interval, updated_at
             FROM acs_settings WHERE id = 1",
        )
        .fetch_one(pool)
        .await?;

        if let Ok(mut guard) = self.inner.write() {
            *guard = row;
        }
        Ok(())
    }

    pub fn get(&self) -> AcsSettings {
        self.inner
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| AcsSettings {
                cwmp_username: String::new(),
                cwmp_password: String::new(),
                conn_req_username: String::new(),
                conn_req_password: String::new(),
                inform_interval: 300,
                updated_at: Utc::now(),
            })
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        cwmp_username: String,
        cwmp_password: String,
        conn_req_username: String,
        conn_req_password: String,
        inform_interval: i32,
    ) -> Result<AcsSettings, sqlx::Error> {
        let interval = inform_interval.max(10);
        let updated = sqlx::query_as::<_, AcsSettings>(
            "INSERT INTO acs_settings (id, cwmp_username, cwmp_password, conn_req_username, conn_req_password, inform_interval, updated_at)
             VALUES (1, $1, $2, $3, $4, $5, NOW())
             ON CONFLICT (id) DO UPDATE SET
                cwmp_username = EXCLUDED.cwmp_username,
                cwmp_password = EXCLUDED.cwmp_password,
                conn_req_username = EXCLUDED.conn_req_username,
                conn_req_password = EXCLUDED.conn_req_password,
                inform_interval = EXCLUDED.inform_interval,
                updated_at = NOW()
             RETURNING cwmp_username, cwmp_password, conn_req_username, conn_req_password, inform_interval, updated_at",
        )
        .bind(cwmp_username)
        .bind(cwmp_password)
        .bind(conn_req_username)
        .bind(conn_req_password)
        .bind(interval)
        .fetch_one(pool)
        .await?;

        if let Ok(mut guard) = self.inner.write() {
            *guard = updated.clone();
        }
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(user: &str, pass: &str, interval: i32) -> Config {
        Config {
            database_url: String::new(),
            bind_addr: "127.0.0.1:0".to_string(),
            ui_bind_addr: None,
            dashboard_dir: "dashboard".to_string(),
            api_key: "test".to_string(),
            cwmp_username: user.to_string(),
            cwmp_password: pass.to_string(),
            conn_req_username: String::new(),
            conn_req_password: String::new(),
            inform_interval: interval,
            debug_cwmp: false,
            buffer_flush_interval_secs: 30,
            conn_req_timeout_secs: 10,
            cors_allow_origin: "*".to_string(),
            allow_loopback_conn_req: false,
            db_max_connections: 20,
            task_retention_days: 30,
            openrouter_api_key: None,
            openrouter_base_url: "https://openrouter.ai/api/v1".to_string(),
            openrouter_default_model: "google/gemini-2.5-flash".to_string(),
        }
    }

    #[test]
    fn auth_enabled_reflects_cwmp_password_and_conn_req_init() {
        let open_store = SettingsStore::new_from_config(&test_config("", "", 300));
        assert!(!open_store.get().auth_enabled());
        assert_eq!(open_store.get().conn_req_username, "");

        let mut cfg = test_config("acs", "secret", 5);
        cfg.conn_req_username = "bbn".to_string();
        cfg.conn_req_password = "bbnet".to_string();
        let locked_store = SettingsStore::new_from_config(&cfg);
        let s = locked_store.get();
        assert!(s.auth_enabled());
        assert_eq!(s.inform_interval, 10);
        assert_eq!(s.conn_req_username, "bbn");
        assert_eq!(s.conn_req_password, "bbnet");
    }
}
