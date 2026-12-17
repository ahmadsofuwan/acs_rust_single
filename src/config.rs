use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    pub ui_bind_addr: Option<String>,
    pub dashboard_dir: String,
    pub api_key: String,
    pub cwmp_username: String,
    pub cwmp_password: String,
    pub conn_req_username: String,
    pub conn_req_password: String,
    pub inform_interval: i32,
    pub debug_cwmp: bool,
    pub buffer_flush_interval_secs: u64,
    pub conn_req_timeout_secs: u64,
    pub cors_allow_origin: String,
    pub allow_loopback_conn_req: bool,
    pub db_max_connections: u32,
    pub task_retention_days: u64,
    pub openrouter_api_key: Option<String>,
    pub openrouter_base_url: String,
    pub openrouter_default_model: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        dotenvy::dotenv().ok();

        let database_url = env::var("DATABASE_URL")
            .map_err(|_| "DATABASE_URL environment variable is required".to_string())?;
        let bind_addr = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:7547".to_string());
        let ui_bind_addr = env::var("UI_BIND_ADDR")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let dashboard_dir = env::var("DASHBOARD_DIR")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "dashboard".to_string());
        let api_key = env::var("API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                env::var("ADMIN_API_KEY")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .ok_or_else(|| "API_KEY (or ADMIN_API_KEY) environment variable is required".to_string())?;
        let cwmp_username = env::var("CWMP_USERNAME")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let cwmp_password = env::var("CWMP_PASSWORD")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let conn_req_username = env::var("CONN_REQ_USERNAME")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let conn_req_password = env::var("CONN_REQ_PASSWORD")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let inform_interval = env::var("INFORM_INTERVAL")
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(300)
            .max(10);
        let debug_cwmp = env::var("DEBUG_CWMP")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
            .unwrap_or(false);
        let buffer_flush_interval_secs = env::var("BUFFER_FLUSH_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(30);
        let conn_req_timeout_secs = env::var("CONN_REQ_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(10);
        let cors_allow_origin = env::var("CORS_ALLOW_ORIGIN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "*".to_string());
        let allow_loopback_conn_req = env::var("ALLOW_LOOPBACK_CONN_REQ")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
            .unwrap_or(false);
        let db_max_connections = env::var("DB_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(20)
            .clamp(2, 100);
        let task_retention_days = env::var("TASK_RETENTION_DAYS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(30);
        let openrouter_api_key = env::var("OPENROUTER_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let openrouter_base_url = env::var("OPENROUTER_BASE_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://openrouter.ai/api/v1".to_string());
        let openrouter_default_model = env::var("OPENROUTER_DEFAULT_MODEL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "google/gemini-2.5-flash".to_string());

        Ok(Self {
            database_url,
            bind_addr,
            ui_bind_addr,
            dashboard_dir,
            api_key,
            cwmp_username,
            cwmp_password,
            conn_req_username,
            conn_req_password,
            inform_interval,
            debug_cwmp,
            buffer_flush_interval_secs,
            conn_req_timeout_secs,
            cors_allow_origin,
            allow_loopback_conn_req,
            db_max_connections,
            task_retention_days,
            openrouter_api_key,
            openrouter_base_url,
            openrouter_default_model,
        })
    }
}
