use std::sync::RwLock;
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::auth::ApiAuth;
use crate::error::AppError;
use crate::profiles::ProfileParamMap;
use crate::state::AppState;

const MODELS_CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenRouterModelSummary {
    pub id: String,
    pub name: String,
    pub context_length: Option<u64>,
    pub prompt_price: Option<String>,
    pub completion_price: Option<String>,
    pub is_free: bool,
    pub supports_tools: bool,
}

#[derive(Debug, Default)]
pub struct OpenRouterModelCache {
    inner: RwLock<Option<(Instant, Vec<OpenRouterModelSummary>)>>,
}

impl OpenRouterModelCache {
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(None),
        }
    }

    pub fn get_fresh(&self) -> Option<Vec<OpenRouterModelSummary>> {
        let guard = self.inner.read().ok()?;
        let (ts, list) = guard.as_ref()?;
        if ts.elapsed() < MODELS_CACHE_TTL {
            Some(list.clone())
        } else {
            None
        }
    }

    pub fn set(&self, models: Vec<OpenRouterModelSummary>) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = Some((Instant::now(), models));
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ListModelsQuery {
    pub refresh: Option<bool>,
    pub q: Option<String>,
    pub free_only: Option<bool>,
    pub tools_only: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct ModelsListResponse {
    pub configured: bool,
    pub default_model: String,
    pub models: Vec<OpenRouterModelSummary>,
}

#[derive(Debug, Deserialize)]
pub struct AiSuggestRequest {
    pub model: Option<String>,
    pub modem_hint: Option<String>,
    pub raw_xml: Option<String>,
    pub discovered_params: Option<String>,
    pub device_id: Option<i64>,
    pub notes: Option<String>,
    pub api_key_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedProfile {
    pub name: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default = "default_data_model")]
    pub data_model: String,
    #[serde(default)]
    pub param_map: ProfileParamMap,
    #[serde(default)]
    pub refresh_paths: Vec<String>,
}

fn default_priority() -> i32 {
    80
}

fn default_data_model() -> String {
    "TR-098".to_string()
}

#[derive(Debug, Serialize)]
pub struct AiSuggestResponse {
    pub model_used: String,
    pub profile: SuggestedProfile,
    pub explanation: String,
}

#[derive(Debug, Deserialize)]
struct AiJsonOutput {
    profile: SuggestedProfile,
    #[serde(default)]
    explanation: String,
}

pub fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let unfenced = if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim_start().strip_suffix("```").unwrap_or(rest).trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim_start().strip_suffix("```").unwrap_or(rest).trim()
    } else {
        trimmed
    };

    let start = unfenced.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in unfenced[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_string {
            match ch {
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&unfenced[start..=start + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn parse_openrouter_models(payload: &Value) -> Vec<OpenRouterModelSummary> {
    let Some(arr) = payload.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(id)
            .to_string();
        let context_length = item.get("context_length").and_then(|v| v.as_u64());
        let pricing = item.get("pricing");
        let prompt_price = pricing
            .and_then(|p| p.get("prompt"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let completion_price = pricing
            .and_then(|p| p.get("completion"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let is_free = id.ends_with(":free")
            || (prompt_price.as_deref() == Some("0")
                && completion_price.as_deref() == Some("0"));
        let supports_tools = item
            .get("supported_parameters")
            .and_then(|v| v.as_array())
            .is_some_and(|arr| arr.iter().any(|p| p.as_str() == Some("tools")));

        out.push(OpenRouterModelSummary {
            id: id.to_string(),
            name,
            context_length,
            prompt_price,
            completion_price,
            is_free,
            supports_tools,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

async fn fetch_openrouter_models(
    client: &reqwest::Client,
    base_url: &str,
    api_key: Option<&str>,
) -> Result<Vec<OpenRouterModelSummary>, AppError> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut req = client.get(&url);
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menghubungi OpenRouter /models: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Internal(format!(
            "OpenRouter /models mengembalikan HTTP {status}: {body}"
        )));
    }

    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca body OpenRouter /models: {e}")))?;
    let payload: Value = serde_json::from_str(&text)
        .map_err(|e| AppError::Internal(format!("Invalid JSON dari OpenRouter /models: {e}")))?;

    Ok(parse_openrouter_models(&payload))
}

pub async fn list_ai_models(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Query(query): Query<ListModelsQuery>,
) -> Result<Json<ModelsListResponse>, AppError> {
    let force_refresh = query.refresh.unwrap_or(false);
    let mut models = if !force_refresh {
        state.ai_models_cache.get_fresh()
    } else {
        None
    };

    if models.is_none() {
        let fetched = fetch_openrouter_models(
            &state.ai_http_client,
            &state.config.openrouter_base_url,
            state.config.openrouter_api_key.as_deref(),
        )
        .await?;
        state.ai_models_cache.set(fetched.clone());
        models = Some(fetched);
    }

    let mut list = models.unwrap_or_default();
    if query.free_only.unwrap_or(false) {
        list.retain(|m| m.is_free);
    }
    if query.tools_only.unwrap_or(false) {
        list.retain(|m| m.supports_tools);
    }
    if let Some(q) = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let q_low = q.to_ascii_lowercase();
        list.retain(|m| {
            m.id.to_ascii_lowercase().contains(&q_low)
                || m.name.to_ascii_lowercase().contains(&q_low)
        });
    }

    Ok(Json(ModelsListResponse {
        configured: state.config.openrouter_api_key.is_some(),
        default_model: state.config.openrouter_default_model.clone(),
        models: list,
    }))
}

pub async fn suggest_profile(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Json(req): Json<AiSuggestRequest>,
) -> Result<Json<AiSuggestResponse>, AppError> {
    let api_key = state
        .config
        .openrouter_api_key
        .clone()
        .or_else(|| {
            req.api_key_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        })
        .ok_or_else(|| {
            AppError::BadRequest(
                "OPENROUTER_API_KEY belum dikonfigurasi di .env server (atau isi API key override)."
                    .to_string(),
            )
        })?;

    let has_hint = req
        .modem_hint
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let has_xml = req
        .raw_xml
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let has_disc = req
        .discovered_params
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    if !has_hint && !has_xml && !has_disc && req.device_id.is_none() {
        return Err(AppError::BadRequest(
            "Isi minimal salah satu: modem_hint, raw_xml, discovered_params, atau device_id."
                .to_string(),
        ));
    }

    let mut device_context = String::new();
    if let Some(dev_id) = req.device_id {
        let row = sqlx::query_as::<
            _,
            (
                String,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
                Value,
            ),
        >(
            "SELECT serial_number, oui, manufacturer, product_class, software_version, extra_params
             FROM devices WHERE id = $1",
        )
        .bind(dev_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Device id {dev_id} not found")))?;

        let extra_str = serde_json::to_string(&row.5).unwrap_or_default();
        let extra_cap: String = extra_str.chars().take(12000).collect();
        device_context = format!(
            "Registered ONT:\n- SerialNumber: {}\n- OUI: {}\n- Manufacturer: {}\n- ProductClass: {}\n- SoftwareVersion: {}\n- ExtraParams/Discovery: {}\n",
            row.0,
            row.1.as_deref().unwrap_or("-"),
            row.2.as_deref().unwrap_or("-"),
            row.3.as_deref().unwrap_or("-"),
            row.4.as_deref().unwrap_or("-"),
            extra_cap
        );
    }

    let model = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&state.config.openrouter_default_model)
        .to_string();

    let xml_cap: String = req
        .raw_xml
        .as_deref()
        .unwrap_or("")
        .chars()
        .take(16000)
        .collect();
    let disc_cap: String = req
        .discovered_params
        .as_deref()
        .unwrap_or("")
        .chars()
        .take(16000)
        .collect();

    let system_prompt = "You are a TR-069 (CWMP) ACS engineer. Generate a single JSON object with keys `profile` and `explanation` (in concise Indonesian) for `acs-rust` device_profiles.\n\
Schema for `profile`:\n\
{\n\
  \"name\": \"string (e.g. 'VSOL V2802D GPON')\",\n\
  \"oui\": \"string or null\",\n\
  \"manufacturer\": \"string or null\",\n\
  \"product_class\": \"string or null\",\n\
  \"priority\": 80,\n\
  \"data_model\": \"TR-098 or TR-181\",\n\
  \"param_map\": {\n\
    \"rx_power\": [\"TR-069 path strings, * wildcard allowed per segment\"],\n\
    \"tx_power\": [\"...\"],\n\
    \"temperature\": [\"...\"],\n\
    \"ssid_template\": \"e.g. InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID\",\n\
    \"wifi_password_template\": \"e.g. ...PreSharedKey.1.PreSharedKey or ...KeyPassphrase\",\n\
    \"wifi_password_fallback_templates\": [\"...\"],\n\
    \"pppoe_username\": [\"...\"],\n\
    \"external_ip\": [\"...\"],\n\
    \"rx_power_scale\": null,\n\
    \"tx_power_scale\": null,\n\
    \"temperature_scale\": null,\n\
    \"rx_power_formula\": \"null or 'sff8472_0_1uw'\",\n\
    \"tx_power_formula\": \"null or 'sff8472_0_1uw'\",\n\
    \"custom_fields\": {},\n\
    \"capabilities\": {\"web_admin_name\": [\"...\"], \"web_admin_password\": [\"...\"], \"web_user_name\": [\"...\"], \"web_user_password\": [\"...\"]}\n\
  },\n\
  \"refresh_paths\": [\"list of key paths to fetch via GetParameterValues\"]\n\
}\n\
Return ONLY valid JSON.";

    let user_prompt = format!(
        "Modem Hint: {}\nNotes: {}\n{}\nRaw XML:\n{}\n\nDiscovered Params:\n{}",
        req.modem_hint.as_deref().unwrap_or("-"),
        req.notes.as_deref().unwrap_or("-"),
        device_context,
        xml_cap,
        disc_cap
    );

    let url = format!(
        "{}/chat/completions",
        state.config.openrouter_base_url.trim_end_matches('/')
    );

    let body_with_rf = json!({
        "model": model,
        "temperature": 0.1,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let mut resp = state
        .ai_http_client
        .post(&url)
        .bearer_auth(&api_key)
        .header("HTTP-Referer", "https://acs-rust.local")
        .header("X-Title", "ACS Rust")
        .header("Content-Type", "application/json")
        .body(body_with_rf.to_string())
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menghubungi OpenRouter: {e}")))?;

    if resp.status() == reqwest::StatusCode::BAD_REQUEST {
        let body_no_rf = json!({
            "model": model,
            "temperature": 0.1,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });
        resp = state
            .ai_http_client
            .post(&url)
            .bearer_auth(&api_key)
            .header("HTTP-Referer", "https://acs-rust.local")
            .header("X-Title", "ACS Rust")
            .header("Content-Type", "application/json")
            .body(body_no_rf.to_string())
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghubungi OpenRouter: {e}")))?;
    }

    if !resp.status().is_success() {
        let status = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        return Err(AppError::BadRequest(format!(
            "OpenRouter error HTTP {status}: {err_body}"
        )));
    }

    let comp_text = resp
        .text()
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membaca body OpenRouter: {e}")))?;
    let completion: Value = serde_json::from_str(&comp_text)
        .map_err(|e| AppError::Internal(format!("Invalid JSON dari OpenRouter: {e}")))?;

    let content = completion
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::Internal("Response OpenRouter tidak berisi message.content".to_string()))?;

    let json_slice = extract_json_object(content).ok_or_else(|| {
        AppError::Internal("AI tidak mengembalikan objek JSON yang valid".to_string())
    })?;

    let parsed: AiJsonOutput = serde_json::from_str(json_slice).map_err(|e| {
        AppError::Internal(format!("Gagal mem-parsing JSON profil dari AI: {e}"))
    })?;

    if parsed.profile.name.trim().is_empty() {
        return Err(AppError::Internal(
            "AI mengembalikan nama profil kosong".to_string(),
        ));
    }

    Ok(Json(AiSuggestResponse {
        model_used: model,
        profile: parsed.profile,
        explanation: parsed.explanation,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::buffer::InformWriteBuffer;
    use crate::config::Config;
    use crate::cwmp::CwmpSessionStore;
    use crate::db;
    use crate::presets::PresetStore;
    use crate::profiles::ProfileStore;
    use crate::settings::SettingsStore;

    #[test]
    fn extracts_json_from_fenced_and_prose_output() {
        let fenced = "Berikut hasilnya:\n```json\n{\"profile\":{\"name\":\"VSOL\"},\"explanation\":\"ok\"}\n```\nSemoga membantu.";
        let extracted = extract_json_object(fenced).expect("should extract");
        assert!(extracted.starts_with("{\"profile\""));
        assert!(extracted.ends_with("\"ok\"}"));
    }

    #[test]
    fn parses_openrouter_models_and_free_flag() {
        let payload = json!({
            "data": [
                {
                    "id": "z-ai/model-b:free",
                    "name": "Free Model",
                    "context_length": 32768,
                    "pricing": { "prompt": "0", "completion": "0" },
                    "supported_parameters": ["temperature", "tools"]
                },
                {
                    "id": "anthropic/claude-sonnet-4",
                    "name": "Claude Sonnet 4",
                    "context_length": 200000,
                    "pricing": { "prompt": "0.000003", "completion": "0.000015" },
                    "supported_parameters": ["temperature"]
                }
            ]
        });
        let models = parse_openrouter_models(&payload);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "anthropic/claude-sonnet-4");
        assert!(!models[0].is_free);
        assert!(!models[0].supports_tools);
        assert_eq!(models[1].id, "z-ai/model-b:free");
        assert!(models[1].is_free);
        assert!(models[1].supports_tools);
    }

    #[tokio::test]
    async fn calls_mock_openrouter_models_and_completions_with_fallback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);

                if req.starts_with("GET /models") {
                    let body = r#"{"data":[{"id":"google/gemini-2.5-flash","name":"Gemini 2.5 Flash","context_length":1000000,"pricing":{"prompt":"0.0000001","completion":"0.0000004"}}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                } else if req.contains("response_format") {
                    let body = r#"{"error":"response_format not supported"}"#;
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                } else {
                    let body = json!({
                        "choices": [{
                            "message": {
                                "content": "```json\n{\"profile\":{\"name\":\"VSOL V2802D\",\"manufacturer\":\"VSOL\",\"priority\":80,\"data_model\":\"TR-098\",\"param_map\":{\"rx_power\":[\"InternetGatewayDevice.WANDevice.1.X_VSOL_PON.RxPower\"]},\"refresh_paths\":[\"InternetGatewayDevice.DeviceInfo.SoftwareVersion\"]},\"explanation\":\"Profil VSOL dibuat\"}\n```"
                            }
                        }]
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            }
        });

        let pool = db::init_pool("postgres://postgres:postgres@127.0.0.1:5432/acs_rust")
            .await;
        // Build AppState without requiring live DB for pure HTTP mock test
        if let Ok(pool) = pool {
            let cfg = Arc::new(Config {
                database_url: String::new(),
                bind_addr: "127.0.0.1:0".to_string(),
                ui_bind_addr: None,
                dashboard_dir: "dashboard".to_string(),
                api_key: "test".to_string(),
                cwmp_username: String::new(),
                cwmp_password: String::new(),
                conn_req_username: String::new(),
                conn_req_password: String::new(),
                inform_interval: 300,
                debug_cwmp: false,
                buffer_flush_interval_secs: 30,
                conn_req_timeout_secs: 5,
                cors_allow_origin: "*".to_string(),
                allow_loopback_conn_req: false,
                db_max_connections: 20,
                task_retention_days: 30,
                openrouter_api_key: Some("or-test-key".to_string()),
                openrouter_base_url: format!("http://{addr}"),
                openrouter_default_model: "google/gemini-2.5-flash".to_string(),
            });
            let settings = Arc::new(SettingsStore::new_from_config(&cfg));
            let state = AppState {
                db: pool,
                config: cfg,
                settings,
                buffer: Arc::new(InformWriteBuffer::new()),
                cwmp_sessions: Arc::new(CwmpSessionStore::new()),
                profiles: Arc::new(ProfileStore::new()),
                presets: Arc::new(PresetStore::new()),
                http_client: reqwest::Client::new(),
                ai_models_cache: Arc::new(OpenRouterModelCache::new()),
                ai_http_client: reqwest::Client::new(),
            };

            let models_resp = list_ai_models(
                ApiAuth,
                State(state.clone()),
                Query(ListModelsQuery {
                    refresh: Some(true),
                    q: None,
                    free_only: None,
                    tools_only: None,
                }),
            )
            .await
            .expect("list_ai_models should succeed");
            assert_eq!(models_resp.0.models.len(), 1);

            let suggest_resp = suggest_profile(
                ApiAuth,
                State(state),
                Json(AiSuggestRequest {
                    model: None,
                    modem_hint: Some("VSOL V2802D".to_string()),
                    raw_xml: None,
                    discovered_params: None,
                    device_id: None,
                    notes: None,
                    api_key_override: None,
                }),
            )
            .await
            .expect("suggest_profile should succeed on fallback");
            assert_eq!(suggest_resp.0.profile.name, "VSOL V2802D");
            let _ = server_task.await;
        } else {
            // If PostgreSQL is not running in CI, still test fetch_openrouter_models directly
            let client = reqwest::Client::new();
            let models = fetch_openrouter_models(&client, &format!("http://{addr}"), Some("k"))
                .await
                .unwrap();
            assert_eq!(models.len(), 1);
            server_task.abort();
        }
    }
}
