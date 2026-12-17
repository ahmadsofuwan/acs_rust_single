use std::time::Duration;

use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::auth::ApiAuth;
use crate::api::devices::{sanitize_device_for_api, spawn_connection_request};
use crate::api::presets::{
    create_preset, delete_preset, list_presets, reset_preset_runs, update_preset,
    CreatePresetRequest, UpdatePresetRequest,
};
use crate::db::{self, Device};
use crate::error::AppError;
use crate::profiles::{DeviceProfile, DeviceProfileRow, ProfileParamMap};
use crate::state::AppState;

const MAX_TOOL_ROUNDS: usize = 8;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChatMessageInput {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct AiChatRequest {
    pub model: Option<String>,
    pub messages: Vec<ChatMessageInput>,
    pub api_key_override: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCallTrace {
    pub name: String,
    pub arguments: Value,
    pub ok: bool,
    pub result_summary: String,
    pub result: Value,
}

#[derive(Debug, Serialize)]
pub struct AiChatResponse {
    pub model_used: String,
    pub reply: String,
    pub tool_calls_trace: Vec<ToolCallTrace>,
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "get_system_stats",
                "description": "Ambil ringkasan statistik sistem ACS (jumlah ONT online/offline/sinyal lemah, task pending/failed, jumlah profil, inform_interval, dan status auth CWMP).",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_devices",
                "description": "Daftar perangkat ONT dengan filter opsional.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "search": { "type": "string" },
                        "status": { "type": "string", "enum": ["ONLINE", "OFFLINE"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_device_detail",
                "description": "Ambil detail lengkap sebuah ONT berdasarkan serial_number (termasuk telemetri, last_gpv, dan discovered_params).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "serial_number": { "type": "string" }
                    },
                    "required": ["serial_number"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_device_tasks",
                "description": "Ambil riwayat task terakhir untuk sebuah ONT termasuk status, error_message, dan hasil payload.result.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "serial_number": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 20 }
                    },
                    "required": ["serial_number"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_profiles",
                "description": "Daftar semua device_profiles TR-069 yang aktif dan nonaktif.",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "create_profile",
                "description": "Buat device_profile baru untuk merek/model ONT tertentu dan langsung muat ulang ke cache RAM. Mendukung param_map.capabilities (mapping logical capability seperti web_admin_name, web_admin_password, web_user_name, web_user_password, atau key kustom ke daftar kandidat path), param_map.custom_fields, dan param_map.rx_power_formula ('sff8472_0_1uw').",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "oui": { "type": "string" },
                        "manufacturer": { "type": "string" },
                        "product_class": { "type": "string" },
                        "priority": { "type": "integer" },
                        "data_model": { "type": "string", "enum": ["TR-098", "TR-181", "ANY"] },
                        "param_map": { "type": "object" },
                        "refresh_paths": { "type": "array", "items": { "type": "string" } },
                        "is_active": { "type": "boolean" }
                    },
                    "required": ["name", "param_map"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "update_profile",
                "description": "Perbarui device_profile yang sudah ada berdasarkan id dan muat ulang ke cache RAM. Mendukung param_map.capabilities, param_map.custom_fields, dan param_map.rx_power_formula ('sff8472_0_1uw').",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" },
                        "name": { "type": "string" },
                        "oui": { "type": "string" },
                        "manufacturer": { "type": "string" },
                        "product_class": { "type": "string" },
                        "priority": { "type": "integer" },
                        "data_model": { "type": "string" },
                        "param_map": { "type": "object" },
                        "refresh_paths": { "type": "array", "items": { "type": "string" } },
                        "is_active": { "type": "boolean" }
                    },
                    "required": ["id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "discover_device",
                "description": "Kirim RPC GetParameterNames ke ONT untuk menemukan daftar path parameter TR-069.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "serial_number": { "type": "string" },
                        "path": { "type": "string" },
                        "next_level": { "type": "boolean" }
                    },
                    "required": ["serial_number"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "refresh_device",
                "description": "Kirim RPC GetParameterValues ke ONT untuk menarik telemetri terbaru.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "serial_number": { "type": "string" },
                        "parameters": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["serial_number"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_device_params",
                "description": "Kirim RPC SetParameterValues ke ONT untuk mengubah parameter TR-069 tertentu.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "serial_number": { "type": "string" },
                        "parameters": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "value": { "type": "string" },
                                    "type": { "type": "string" }
                                },
                                "required": ["name", "value"]
                            }
                        }
                    },
                    "required": ["serial_number", "parameters"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_presets",
                "description": "Daftar semua provisioning_presets (auto-setup saat Inform/Bootstrap/Boot) beserta statistik eksekusi dan sample error.",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "create_preset",
                "description": "Buat provisioning_preset baru (auto-provisioning saat Inform/Bootstrap/Boot) dan langsung aktifkan di cache RAM. Mendukung placeholder {cap:<key>} (di-resolve dari DeviceProfile.param_map.capabilities + built-in fallback) serta fallback_names: [...] pada item SET_PARAMS untuk auto-retry saat Fault 9005/9007/9008 & per-model variant learning.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "description": { "type": "string" },
                        "priority": { "type": "integer" },
                        "is_active": { "type": "boolean" },
                        "events": { "type": "array", "items": { "type": "string" } },
                        "match_filter": { "type": "object" },
                        "cooldown_secs": { "type": "integer" },
                        "force_on_bootstrap": { "type": "boolean" },
                        "actions": { "type": "array", "items": { "type": "object" } }
                    },
                    "required": ["name", "events", "actions"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "update_preset",
                "description": "Perbarui provisioning_preset yang sudah ada berdasarkan id. Mendukung placeholder {cap:<key>} dan fallback_names: [...] pada item SET_PARAMS.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" },
                        "name": { "type": "string" },
                        "description": { "type": "string" },
                        "priority": { "type": "integer" },
                        "is_active": { "type": "boolean" },
                        "events": { "type": "array", "items": { "type": "string" } },
                        "match_filter": { "type": "object" },
                        "cooldown_secs": { "type": "integer" },
                        "force_on_bootstrap": { "type": "boolean" },
                        "actions": { "type": "array", "items": { "type": "object" } }
                    },
                    "required": ["id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "delete_preset",
                "description": "Hapus provisioning_preset berdasarkan id dan muat ulang cache RAM. Hanya panggil jika user meminta eksplisit.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" }
                    },
                    "required": ["id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "reset_preset_runs",
                "description": "Reset cooldown dan fault backoff untuk provisioning_preset tertentu agar langsung dijalankan ulang ke ONT pada Inform berikutnya.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" }
                    },
                    "required": ["id"]
                }
            }
        }
    ])
}

pub async fn ai_chat(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Json(req): Json<AiChatRequest>,
) -> Result<Json<AiChatResponse>, AppError> {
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

    if req.messages.is_empty() {
        return Err(AppError::BadRequest("messages tidak boleh kosong".to_string()));
    }

    let model = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&state.config.openrouter_default_model)
        .to_string();

    let system_prompt = "Kamu adalah AI Assistant untuk server ACS TR-069 (CWMP) single-tenant `acs-rust`.\n\
Kamu memiliki akses langsung ke data live dan fungsi operasional melalui tools:\n\
- Gunakan tools (`get_system_stats`, `list_devices`, `get_device_detail`, `list_device_tasks`, `list_profiles`, `list_presets`) untuk memeriksa data nyata sebelum menjawab.\n\
- Untuk mengonfigurasi modem/ONT baru: periksa detail ONT (`get_device_detail`), jalankan `discover_device` jika belum ada discovery tree, lalu buat/update profil via `create_profile`/`update_profile` (gunakan `param_map.capabilities` untuk mapping path logis seperti `web_admin_name`, `web_admin_password`, `web_user_name`, `web_user_password` atau key kustom) atau kelola auto-provisioning preset via `create_preset`/`update_preset`/`reset_preset_runs`/`delete_preset` (gunakan `{cap:<key>}` atau `fallback_names` pada `SET_PARAMS` agar 1 preset berlaku lintas merk/firmware; panggil `delete_preset` hanya jika diminta eksplisit).\n\
- JANGAN pernah mengarang angka, serial number, atau status database. Jawab ringkas, akurat, dan dalam Bahasa Indonesia.";

    let mut messages: Vec<Value> = Vec::with_capacity(req.messages.len() + 1);
    messages.push(json!({ "role": "system", "content": system_prompt }));

    let start_idx = req.messages.len().saturating_sub(30);
    for m in &req.messages[start_idx..] {
        let role = if m.role == "assistant" { "assistant" } else { "user" };
        messages.push(json!({ "role": role, "content": m.content }));
    }

    let url = format!(
        "{}/chat/completions",
        state.config.openrouter_base_url.trim_end_matches('/')
    );
    let tools = tool_definitions();
    let mut tool_calls_trace: Vec<ToolCallTrace> = Vec::new();

    for _round in 0..MAX_TOOL_ROUNDS {
        let body = json!({
            "model": model,
            "temperature": 0.2,
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto"
        });

        let resp = state
            .ai_http_client
            .post(&url)
            .bearer_auth(&api_key)
            .header("HTTP-Referer", "https://acs-rust.local")
            .header("X-Title", "ACS Rust")
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("Gagal menghubungi OpenRouter: {e}")))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| AppError::Internal(format!("Gagal membaca response OpenRouter: {e}")))?;

        if !status.is_success() {
            let lower = text.to_ascii_lowercase();
            if (status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::NOT_FOUND)
                && (lower.contains("tool") || lower.contains("no endpoints"))
            {
                return Err(AppError::BadRequest(format!(
                    "Model `{model}` tidak mendukung Function Calling / Tools di OpenRouter. Centang filter 'Support Tools' dan pilih model lain. Detail: {text}"
                )));
            }
            return Err(AppError::BadRequest(format!(
                "OpenRouter error HTTP {status}: {text}"
            )));
        }

        let completion: Value = serde_json::from_str(&text)
            .map_err(|e| AppError::Internal(format!("Invalid JSON dari OpenRouter: {e}")))?;

        let msg = completion
            .get("choices")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|c| c.get("message"))
            .cloned()
            .ok_or_else(|| AppError::Internal("Response OpenRouter tidak berisi choices[0].message".to_string()))?;

        let tool_calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let reply = msg
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            return Ok(Json(AiChatResponse {
                model_used: model,
                reply,
                tool_calls_trace,
            }));
        }

        messages.push(msg);

        for tc in tool_calls {
            let tc_id = tc
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("call_0")
                .to_string();
            let func = tc.get("function").cloned().unwrap_or(Value::Null);
            let name = func
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let args_raw = func
                .get("arguments")
                .and_then(|v| v.as_str())
                .unwrap_or("{}");
            let args: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));

            let (ok, summary, result_val) = execute_tool(&state, &name, args.clone()).await;
            tool_calls_trace.push(ToolCallTrace {
                name: name.clone(),
                arguments: args,
                ok,
                result_summary: summary,
                result: result_val.clone(),
            });

            let mut result_str = serde_json::to_string(&result_val).unwrap_or_else(|_| "{}".to_string());
            if result_str.len() > 12000 {
                result_str = result_str.chars().take(12000).collect::<String>() + "...(truncated)";
            }

            messages.push(json!({
                "role": "tool",
                "tool_call_id": tc_id,
                "name": name,
                "content": result_str
            }));
        }
    }

    // Final summary turn without tools
    let final_body = json!({
        "model": model,
        "temperature": 0.2,
        "messages": messages
    });
    let final_resp = state
        .ai_http_client
        .post(&url)
        .bearer_auth(&api_key)
        .header("HTTP-Referer", "https://acs-rust.local")
        .header("X-Title", "ACS Rust Multi-Tenant")
        .header("Content-Type", "application/json")
        .body(final_body.to_string())
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menghubungi OpenRouter: {e}")))?;

    let final_text = final_resp.text().await.unwrap_or_default();
    let final_json: Value = serde_json::from_str(&final_text).unwrap_or(Value::Null);
    let reply = final_json
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .unwrap_or("Selesai menjalankan tool.")
        .to_string();

    Ok(Json(AiChatResponse {
        model_used: model,
        reply,
        tool_calls_trace,
    }))
}

async fn execute_tool(state: &AppState, name: &str, args: Value) -> (bool, String, Value) {
    match run_tool_inner(state, name, args).await {
        Ok((summary, val)) => (true, summary, val),
        Err(e) => {
            let msg = e.to_string();
            (false, msg.clone(), json!({ "error": msg }))
        }
    }
}

async fn run_tool_inner(
    state: &AppState,
    name: &str,
    args: Value,
) -> Result<(String, Value), AppError> {
    match name {
        "get_system_stats" => {
            let online_ont: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE status = 'ONLINE'")
                    .fetch_one(&state.db)
                    .await?;
            let offline_ont: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE status = 'OFFLINE'")
                    .fetch_one(&state.db)
                    .await?;
            let weak_ont: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE rx_power < -25.0")
                    .fetch_one(&state.db)
                    .await?;
            let pending_tasks: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE status = 'PENDING'")
                    .fetch_one(&state.db)
                    .await?;
            let failed_tasks: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE status = 'FAILED'")
                    .fetch_one(&state.db)
                    .await?;
            let profiles_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM device_profiles")
                .fetch_one(&state.db)
                .await?;
            let settings = state.settings.get();

            let val = json!({
                "devices_online": online_ont,
                "devices_offline": offline_ont,
                "devices_weak_signal": weak_ont,
                "tasks_pending": pending_tasks,
                "tasks_failed": failed_tasks,
                "profiles_total": profiles_total,
                "inform_interval": settings.inform_interval,
                "cwmp_auth_enabled": settings.auth_enabled()
            });
            Ok(("Statistik sistem diambil".to_string(), val))
        }
        "list_devices" => {
            let status = args
                .get("status")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let search = args
                .get("search")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("%{s}%"));
            let limit = args
                .get("limit")
                .and_then(|v| v.as_i64())
                .unwrap_or(30)
                .clamp(1, 50);

            let rows = sqlx::query_as::<_, Device>(
                "SELECT id, serial_number, oui, manufacturer, product_class, software_version,
                        ip_address, connection_request_url, rx_power, tx_power, temperature, ssid_1,
                        pppoe_username, extra_params, status, last_inform_at, created_at
                 FROM devices
                 WHERE ($1::text IS NULL OR status = $1)
                   AND ($2::text IS NULL OR serial_number ILIKE $2 OR ip_address ILIKE $2 OR manufacturer ILIKE $2 OR product_class ILIKE $2)
                 ORDER BY last_inform_at DESC NULLS LAST, id DESC
                 LIMIT $3",
            )
            .bind(status)
            .bind(search)
            .bind(limit)
            .fetch_all(&state.db)
            .await?;

            let list: Vec<Value> = rows
                .into_iter()
                .map(|d| {
                    let has_disc = d.extra_params.get("discovered_params").is_some();
                    json!({
                        "id": d.id,
                        "serial_number": d.serial_number,
                        "oui": d.oui,
                        "manufacturer": d.manufacturer,
                        "product_class": d.product_class,
                        "software_version": d.software_version,
                        "ip_address": d.ip_address,
                        "rx_power": d.rx_power,
                        "tx_power": d.tx_power,
                        "temperature": d.temperature,
                        "ssid_1": d.ssid_1,
                        "pppoe_username": d.pppoe_username,
                        "status": d.status,
                        "has_discovery": has_disc,
                        "last_inform_at": d.last_inform_at
                    })
                })
                .collect();
            Ok((format!("{} ONT ditemukan", list.len()), Value::Array(list)))
        }
        "get_device_detail" => {
            let sn = req_str(&args, "serial_number")?;
            let dev = resolve_device(state, &sn).await?;
            let sanitized = sanitize_device_for_api(dev);
            Ok((
                format!("Detail ONT {} diambil", sanitized.serial_number),
                serde_json::to_value(sanitized).unwrap_or(Value::Null),
            ))
        }
        "list_device_tasks" => {
            let sn = req_str(&args, "serial_number")?;
            let dev = resolve_device(state, &sn).await?;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_i64())
                .unwrap_or(10)
                .clamp(1, 20);
            let tasks = db::list_device_tasks(&state.db, &dev.serial_number, limit).await?;
            Ok((
                format!("{} task untuk {}", tasks.len(), dev.serial_number),
                serde_json::to_value(tasks).unwrap_or(Value::Null),
            ))
        }
        "list_profiles" => {
            let rows = sqlx::query_as::<_, DeviceProfileRow>(
                "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                        param_map, refresh_paths, is_active, created_at, updated_at
                 FROM device_profiles ORDER BY priority DESC, id ASC",
            )
            .fetch_all(&state.db)
            .await?;
            let list: Vec<DeviceProfile> = rows.into_iter().map(DeviceProfile::from).collect();
            Ok((
                format!("{} profil ditemukan", list.len()),
                serde_json::to_value(list).unwrap_or(Value::Null),
            ))
        }
        "create_profile" => {
            let name = req_str(&args, "name")?;
            let pm: ProfileParamMap = args
                .get("param_map")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| AppError::BadRequest(format!("Invalid param_map: {e}")))?
                .unwrap_or_default();
            let refresh_paths: Vec<String> = args
                .get("refresh_paths")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| AppError::BadRequest(format!("Invalid refresh_paths: {e}")))?
                .unwrap_or_default();

            let row = sqlx::query_as::<_, DeviceProfileRow>(
                "INSERT INTO device_profiles (name, oui, manufacturer, product_class, priority, data_model, param_map, refresh_paths, is_active)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                 RETURNING id, name, oui, manufacturer, product_class, priority, data_model,
                           param_map, refresh_paths, is_active, created_at, updated_at",
            )
            .bind(&name)
            .bind(opt_str(&args, "oui"))
            .bind(opt_str(&args, "manufacturer"))
            .bind(opt_str(&args, "product_class"))
            .bind(args.get("priority").and_then(|v| v.as_i64()).unwrap_or(80) as i32)
            .bind(opt_str(&args, "data_model").unwrap_or_else(|| "TR-098".to_string()))
            .bind(serde_json::to_value(pm).unwrap_or(json!({})))
            .bind(serde_json::to_value(refresh_paths).unwrap_or(json!([])))
            .bind(args.get("is_active").and_then(|v| v.as_bool()).unwrap_or(true))
            .fetch_one(&state.db)
            .await?;

            state.profiles.load_from_db(&state.db).await?;
            state.presets.invalidate_all_learned_variants();
            let prof = DeviceProfile::from(row);
            Ok((
                format!("Profil '{}' (id={}) berhasil dibuat", prof.name, prof.id),
                serde_json::to_value(prof).unwrap_or(Value::Null),
            ))
        }
        "update_profile" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| AppError::BadRequest("id wajib diisi".to_string()))?;

            let existing = sqlx::query_as::<_, DeviceProfileRow>(
                "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                        param_map, refresh_paths, is_active, created_at, updated_at
                 FROM device_profiles WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Profile {id} not found")))?;

            let new_name = opt_str(&args, "name").unwrap_or(existing.name);
            let new_oui = if args.get("oui").is_some() { opt_str(&args, "oui") } else { existing.oui };
            let new_mfg = if args.get("manufacturer").is_some() { opt_str(&args, "manufacturer") } else { existing.manufacturer };
            let new_pc = if args.get("product_class").is_some() { opt_str(&args, "product_class") } else { existing.product_class };
            let new_prio = args.get("priority").and_then(|v| v.as_i64()).map(|n| n as i32).unwrap_or(existing.priority);
            let new_dm = opt_str(&args, "data_model").unwrap_or(existing.data_model);
            let new_pm = if let Some(v) = args.get("param_map") {
                let parsed: ProfileParamMap = serde_json::from_value(v.clone())
                    .map_err(|e| AppError::BadRequest(format!("Invalid param_map: {e}")))?;
                serde_json::to_value(parsed).unwrap_or(existing.param_map)
            } else {
                existing.param_map
            };
            let new_rp = if let Some(v) = args.get("refresh_paths") {
                let parsed: Vec<String> = serde_json::from_value(v.clone())
                    .map_err(|e| AppError::BadRequest(format!("Invalid refresh_paths: {e}")))?;
                serde_json::to_value(parsed).unwrap_or(existing.refresh_paths)
            } else {
                existing.refresh_paths
            };
            let new_active = args.get("is_active").and_then(|v| v.as_bool()).unwrap_or(existing.is_active);

            let updated = sqlx::query_as::<_, DeviceProfileRow>(
                "UPDATE device_profiles
                 SET name = $2, oui = $3, manufacturer = $4, product_class = $5, priority = $6,
                     data_model = $7, param_map = $8, refresh_paths = $9, is_active = $10, updated_at = NOW()
                 WHERE id = $1
                 RETURNING id, name, oui, manufacturer, product_class, priority, data_model,
                           param_map, refresh_paths, is_active, created_at, updated_at",
            )
            .bind(id)
            .bind(new_name)
            .bind(new_oui)
            .bind(new_mfg)
            .bind(new_pc)
            .bind(new_prio)
            .bind(new_dm)
            .bind(new_pm)
            .bind(new_rp)
            .bind(new_active)
            .fetch_one(&state.db)
            .await?;

            state.profiles.load_from_db(&state.db).await?;
            state.presets.invalidate_all_learned_variants();
            let prof = DeviceProfile::from(updated);
            Ok((
                format!("Profil '{}' (id={}) diperbarui", prof.name, prof.id),
                serde_json::to_value(prof).unwrap_or(Value::Null),
            ))
        }
        "discover_device" => {
            let sn = req_str(&args, "serial_number")?;
            let dev = resolve_device(state, &sn).await?;
            let path = opt_str(&args, "path").unwrap_or_default();
            let next_level = args.get("next_level").and_then(|v| v.as_bool()).unwrap_or(true);
            let task = db::insert_pending_task(
                &state.db,
                dev.id,
                "DISCOVER",
                json!({ "path": path, "next_level": next_level }),
            )
            .await?;
            state.buffer.mark_pending_task(&dev.serial_number);
            let triggered = spawn_connection_request(state, &dev);
            let polled = quick_poll_task(state, task.id).await;
            Ok((
                format!("Task DISCOVER #{} untuk {} ({})", task.id, dev.serial_number, polled.get("status").and_then(|v| v.as_str()).unwrap_or("PENDING")),
                json!({ "task_id": task.id, "connection_request_triggered": triggered, "task": polled }),
            ))
        }
        "refresh_device" => {
            let sn = req_str(&args, "serial_number")?;
            let dev = resolve_device(state, &sn).await?;
            let params = args.get("parameters").cloned().unwrap_or(Value::Null);
            let task = db::insert_pending_task(
                &state.db,
                dev.id,
                "REFRESH",
                json!({ "parameters": params }),
            )
            .await?;
            state.buffer.mark_pending_task(&dev.serial_number);
            let triggered = spawn_connection_request(state, &dev);
            let polled = quick_poll_task(state, task.id).await;
            Ok((
                format!("Task REFRESH #{} untuk {}", task.id, dev.serial_number),
                json!({ "task_id": task.id, "connection_request_triggered": triggered, "task": polled }),
            ))
        }
        "set_device_params" => {
            let sn = req_str(&args, "serial_number")?;
            let dev = resolve_device(state, &sn).await?;
            let parameters = args
                .get("parameters")
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
                .ok_or_else(|| AppError::BadRequest("parameters array wajib diisi".to_string()))?;
            let task = db::insert_pending_task(
                &state.db,
                dev.id,
                "SET_PARAMS",
                json!({ "parameters": parameters }),
            )
            .await?;
            state.buffer.mark_pending_task(&dev.serial_number);
            let triggered = spawn_connection_request(state, &dev);
            Ok((
                format!("Task SET_PARAMS #{} dijadwalkan untuk {}", task.id, dev.serial_number),
                json!({ "task_id": task.id, "status": task.status, "connection_request_triggered": triggered }),
            ))
        }
        "list_presets" => {
            let res = list_presets(ApiAuth, State(state.clone())).await?;
            let count = res.0.len();
            Ok((
                format!("{count} provisioning presets ditemukan"),
                serde_json::to_value(res.0).unwrap_or(Value::Null),
            ))
        }
        "create_preset" => {
            let req: CreatePresetRequest = serde_json::from_value(args)
                .map_err(|e| AppError::BadRequest(format!("Argumen create_preset tidak valid: {e}")))?;
            let (_, res) = create_preset(ApiAuth, State(state.clone()), Json(req)).await?;
            Ok((
                format!("Preset '{}' (#{}) dibuat", res.0.preset.name, res.0.preset.id),
                serde_json::to_value(res.0).unwrap_or(Value::Null),
            ))
        }
        "update_preset" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| AppError::BadRequest("id wajib diisi".to_string()))?;
            let req: UpdatePresetRequest = serde_json::from_value(args)
                .map_err(|e| AppError::BadRequest(format!("Argumen update_preset tidak valid: {e}")))?;
            let res = update_preset(
                ApiAuth,
                State(state.clone()),
                axum::extract::Path(id),
                Json(req),
            )
            .await?;
            Ok((
                format!("Preset #{} diperbarui", res.0.preset.id),
                serde_json::to_value(res.0).unwrap_or(Value::Null),
            ))
        }
        "delete_preset" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| AppError::BadRequest("id wajib diisi".to_string()))?;
            delete_preset(ApiAuth, State(state.clone()), axum::extract::Path(id)).await?;
            Ok((
                format!("Preset #{id} dihapus"),
                json!({ "id": id, "deleted": true }),
            ))
        }
        "reset_preset_runs" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| AppError::BadRequest("id wajib diisi".to_string()))?;
            let res = reset_preset_runs(ApiAuth, State(state.clone()), axum::extract::Path(id)).await?;
            Ok((
                format!("Cooldown & fault backoff preset #{id} direset"),
                res.0,
            ))
        }
        other => Err(AppError::BadRequest(format!("Unknown tool: {other}"))),
    }
}

fn req_str(args: &Value, key: &str) -> Result<String, AppError> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| AppError::BadRequest(format!("{key} wajib diisi")))
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

async fn resolve_device(state: &AppState, sn: &str) -> Result<Device, AppError> {
    if let Some(dev) = db::get_device_by_sn(&state.db, sn).await? {
        return Ok(dev);
    }
    let _ = state.buffer.flush(&state.db).await;
    db::get_device_by_sn(&state.db, sn)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Device {sn} not found")))
}

async fn quick_poll_task(state: &AppState, task_id: i64) -> Value {
    for _ in 0..6 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Ok(Some(t)) = db::get_task_by_id(&state.db, task_id).await {
            if t.status == "DONE" || t.status == "FAILED" {
                return serde_json::to_value(t).unwrap_or(Value::Null);
            }
        }
    }
    db::get_task_by_id(&state.db, task_id)
        .await
        .ok()
        .flatten()
        .and_then(|t| serde_json::to_value(t).ok())
        .unwrap_or_else(|| json!({ "id": task_id, "status": "PENDING" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::api::ai::OpenRouterModelCache;
    use crate::buffer::InformWriteBuffer;
    use crate::config::Config;
    use crate::cwmp::CwmpSessionStore;
    use crate::presets::PresetStore;
    use crate::profiles::ProfileStore;
    use crate::settings::SettingsStore;

    #[test]
    fn tool_definitions_are_valid_openai_schemas() {
        let tools = tool_definitions();
        let arr = tools.as_array().expect("tools must be array");
        assert_eq!(arr.len(), 15);
        for t in arr {
            assert_eq!(t.get("type").and_then(|v| v.as_str()), Some("function"));
            assert!(t.get("function").and_then(|f| f.get("name")).is_some());
        }
    }

    #[tokio::test]
    async fn chat_loop_executes_tool_calls_against_mock_openrouter() {
        let Ok(pool) = db::init_pool("postgres://postgres:postgres@127.0.0.1:5432/acs_rust").await else {
            return;
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            for step in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 16384];
                let _ = sock.read(&mut buf).await.unwrap();
                let body = if step == 0 {
                    json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": null,
                                "tool_calls": [
                                    {
                                        "id": "call_1",
                                        "type": "function",
                                        "function": { "name": "get_system_stats", "arguments": "{}" }
                                    },
                                    {
                                        "id": "call_2",
                                        "type": "function",
                                        "function": { "name": "list_profiles", "arguments": "{}" }
                                    }
                                ]
                            }
                        }]
                    })
                    .to_string()
                } else {
                    json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": "Sistem berjalan normal dan profil sudah siap."
                            }
                        }]
                    })
                    .to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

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
            openrouter_api_key: Some("or-test".to_string()),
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

        let res = ai_chat(
            ApiAuth,
            State(state),
            Json(AiChatRequest {
                model: None,
                messages: vec![ChatMessageInput {
                    role: "user".to_string(),
                    content: "Cek status sistem dan daftar profil".to_string(),
                }],
                api_key_override: None,
            }),
        )
        .await
        .expect("ai_chat should succeed");

        assert_eq!(res.0.tool_calls_trace.len(), 2);
        assert!(res.0.tool_calls_trace[0].ok);
        assert!(res.0.tool_calls_trace[1].ok);
        assert_eq!(res.0.reply, "Sistem berjalan normal dan profil sudah siap.");
        let _ = server.await;
    }
}
