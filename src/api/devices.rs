use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::auth::ApiAuth;
use crate::cwmp::conn_req::{trigger_connection_request, ConnectionRequestParams};
use crate::db::{self, Device, Task};
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct StatsResponse {
    pub total_devices: i64,
    pub online_devices: i64,
    pub offline_devices: i64,
    pub weak_signal_devices: i64,
    pub pending_tasks: i64,
    pub failed_tasks: i64,
    pub profiles_total: i64,
    pub presets_total: i64,
    pub presets_active: i64,
    pub inform_interval: i32,
    pub cwmp_auth_enabled: bool,
}

pub async fn get_stats(
    _auth: ApiAuth,
    State(state): State<AppState>,
) -> Result<Json<StatsResponse>, AppError> {
    let total_devices: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM devices")
        .fetch_one(&state.db)
        .await?;
    let online_devices: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE status = 'ONLINE'")
            .fetch_one(&state.db)
            .await?;
    let offline_devices: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE status = 'OFFLINE'")
            .fetch_one(&state.db)
            .await?;
    let weak_signal_devices: i64 =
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
    let presets_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provisioning_presets")
        .fetch_one(&state.db)
        .await?;
    let presets_active: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provisioning_presets WHERE is_active = TRUE")
            .fetch_one(&state.db)
            .await?;

    let settings = state.settings.get();
    Ok(Json(StatsResponse {
        total_devices,
        online_devices,
        offline_devices,
        weak_signal_devices,
        pending_tasks,
        failed_tasks,
        profiles_total,
        presets_total,
        presets_active,
        inform_interval: settings.inform_interval,
        cwmp_auth_enabled: settings.auth_enabled(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct ListDevicesQuery {
    pub status: Option<String>,
    pub search: Option<String>,
    pub pppoe_username: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DeviceSummary {
    pub id: i64,
    pub serial_number: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub software_version: Option<String>,
    pub ip_address: Option<String>,
    pub rx_power: Option<f32>,
    pub tx_power: Option<f32>,
    pub temperature: Option<f32>,
    pub ssid_1: Option<String>,
    pub pppoe_username: Option<String>,
    pub status: String,
    pub last_inform_at: Option<DateTime<Utc>>,
    pub has_discovery: bool,
}

pub fn sanitize_device_for_api(mut dev: Device) -> Device {
    if let serde_json::Value::Object(ref mut map) = dev.extra_params {
        map.retain(|k, _| {
            let lower = k.to_ascii_lowercase();
            !lower.contains("password")
                && !lower.contains("presharedkey")
                && !lower.contains("keypassphrase")
        });
    }
    dev
}

pub async fn list_devices(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Query(query): Query<ListDevicesQuery>,
) -> Result<Json<Vec<DeviceSummary>>, AppError> {
    let limit = query.limit.unwrap_or(200).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let status = query.status.filter(|s| !s.trim().is_empty());
    let search = query
        .search
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("%{}%", s.trim()));
    let pppoe_username = query
        .pppoe_username
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut devices = sqlx::query_as::<_, DeviceSummary>(
        "SELECT id, serial_number, oui, manufacturer, product_class, software_version,
                ip_address, rx_power, tx_power, temperature, ssid_1, pppoe_username,
                status, last_inform_at, (extra_params ? 'discovered_params') AS has_discovery
         FROM devices
         WHERE ($1::text IS NULL OR status = $1)
           AND ($2::text IS NULL OR serial_number ILIKE $2 OR ip_address ILIKE $2
                OR pppoe_username ILIKE $2 OR manufacturer ILIKE $2
                OR product_class ILIKE $2 OR ssid_1 ILIKE $2)
           AND ($5::text IS NULL OR LOWER(pppoe_username) = LOWER($5) OR LOWER(pppoe_username) LIKE LOWER($5) || '@%')
         ORDER BY last_inform_at DESC NULLS LAST, id DESC
         LIMIT $3 OFFSET $4",
    )
    .bind(status)
    .bind(search)
    .bind(limit)
    .bind(offset)
    .bind(pppoe_username)
    .fetch_all(&state.db)
    .await?;

    for dev in &mut devices {
        if let Some(buf) = state.buffer.get(&dev.serial_number) {
            if buf.ip_address.is_some() {
                dev.ip_address = buf.ip_address;
            }
            if buf.rx_power.is_some() {
                dev.rx_power = buf.rx_power;
            }
            if buf.tx_power.is_some() {
                dev.tx_power = buf.tx_power;
            }
            if buf.temperature.is_some() {
                dev.temperature = buf.temperature;
            }
            if buf.ssid_1.is_some() {
                dev.ssid_1 = buf.ssid_1;
            }
            if buf.pppoe_username.is_some() {
                dev.pppoe_username = buf.pppoe_username;
            }
            dev.status = buf.status;
            dev.last_inform_at = Some(buf.last_inform_at);
        }
    }

    Ok(Json(devices))
}

pub async fn get_device(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
) -> Result<Json<Device>, AppError> {
    let db_dev = db::get_device_by_sn(&state.db, &sn).await?;
    let buf_dev = state.buffer.get(&sn);

    match (db_dev, buf_dev) {
        (Some(mut dev), Some(buf)) => {
            if buf.oui.is_some() {
                dev.oui = buf.oui;
            }
            if buf.manufacturer.is_some() {
                dev.manufacturer = buf.manufacturer;
            }
            if buf.product_class.is_some() {
                dev.product_class = buf.product_class;
            }
            if buf.software_version.is_some() {
                dev.software_version = buf.software_version;
            }
            if buf.ip_address.is_some() {
                dev.ip_address = buf.ip_address;
            }
            if buf.connection_request_url.is_some() {
                dev.connection_request_url = buf.connection_request_url;
            }
            if buf.rx_power.is_some() {
                dev.rx_power = buf.rx_power;
            }
            if buf.tx_power.is_some() {
                dev.tx_power = buf.tx_power;
            }
            if buf.temperature.is_some() {
                dev.temperature = buf.temperature;
            }
            if buf.ssid_1.is_some() {
                dev.ssid_1 = buf.ssid_1;
            }
            if buf.pppoe_username.is_some() {
                dev.pppoe_username = buf.pppoe_username;
            }
            if let serde_json::Value::Object(ref mut dev_extra) = dev.extra_params {
                for (k, v) in buf.extra_params {
                    dev_extra.insert(k, v);
                }
            }
            dev.status = buf.status;
            dev.last_inform_at = Some(buf.last_inform_at);
            Ok(Json(sanitize_device_for_api(dev)))
        }
        (Some(dev), None) => Ok(Json(sanitize_device_for_api(dev))),
        (None, Some(buf)) => Ok(Json(sanitize_device_for_api(Device {
            id: 0,
            serial_number: buf.serial_number,
            oui: buf.oui,
            manufacturer: buf.manufacturer,
            product_class: buf.product_class,
            software_version: buf.software_version,
            ip_address: buf.ip_address,
            connection_request_url: buf.connection_request_url,
            rx_power: buf.rx_power,
            tx_power: buf.tx_power,
            temperature: buf.temperature,
            ssid_1: buf.ssid_1,
            pppoe_username: buf.pppoe_username,
            extra_params: serde_json::Value::Object(buf.extra_params),
            status: buf.status,
            last_inform_at: Some(buf.last_inform_at),
            created_at: buf.last_inform_at,
        }))),
        (None, None) => Err(AppError::NotFound(format!("Device {sn} not found"))),
    }
}

pub async fn delete_device(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
) -> Result<StatusCode, AppError> {
    let deleted_db = db::delete_device_by_sn(&state.db, &sn).await?;
    state.buffer.remove(&sn);
    let forgot = state.buffer.forget_sn(&sn);
    state.presets.forget_device(&sn);

    if !deleted_db && !forgot {
        return Err(AppError::NotFound(format!("Device {sn} not found")));
    }

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct SetWifiRequest {
    pub ssid: Option<String>,
    pub password: Option<String>,
    pub wlan_index: Option<u32>,
    pub password_path: Option<String>,
    pub wait_secs: Option<u64>,
    pub cancel_on_timeout: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ParamItem {
    pub name: String,
    pub value: String,
    #[serde(rename = "type")]
    pub xsd_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetParamsRequest {
    pub parameters: Vec<ParamItem>,
    pub wait_secs: Option<u64>,
    pub cancel_on_timeout: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct TaskListQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
pub struct RefreshRequest {
    pub parameters: Option<Vec<String>>,
    pub parameter_groups: Option<Vec<Vec<String>>>,
    pub include_sensitive: Option<bool>,
    pub wait_secs: Option<u64>,
    pub cancel_on_timeout: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct RebootRequest {
    pub wait_secs: Option<u64>,
    pub cancel_on_timeout: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DiscoverRequest {
    pub path: Option<String>,
    pub next_level: Option<bool>,
    pub wait_secs: Option<u64>,
    pub cancel_on_timeout: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct TaskAcceptedResponse {
    pub task_id: i64,
    pub serial_number: String,
    pub task_type: String,
    pub status: String,
    pub connection_request_triggered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_request_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_request_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
}

async fn resolve_or_flush_device(state: &AppState, sn: &str) -> Result<Device, AppError> {
    if let Some(dev) = db::get_device_by_sn(&state.db, sn).await? {
        return Ok(dev);
    }
    if state.buffer.get(sn).is_some() {
        state.buffer.flush(&state.db).await?;
        if let Some(dev) = db::get_device_by_sn(&state.db, sn).await? {
            return Ok(dev);
        }
    }
    Err(AppError::NotFound(format!("Device {sn} not found")))
}

fn build_connection_request_candidates(
    state: &AppState,
    device: &Device,
) -> Vec<(String, String)> {
    let settings = state.settings.get();
    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut push_unique = |u: &str, p: &str| {
        let pair = (u.to_string(), p.to_string());
        if !candidates.contains(&pair) {
            candidates.push(pair);
        }
    };

    if let Some(dev_u) = device
        .extra_params
        .get("connection_request_username")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let dev_p = device
            .extra_params
            .get("connection_request_password")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        push_unique(dev_u, dev_p);
    }

    let global_u = settings.conn_req_username.trim();
    if !global_u.is_empty() {
        push_unique(global_u, settings.conn_req_password.trim());
    }

    let cfg_u = state.config.conn_req_username.trim();
    if !cfg_u.is_empty() {
        push_unique(cfg_u, state.config.conn_req_password.trim());
    }

    if !settings.cwmp_username.trim().is_empty() {
        push_unique(settings.cwmp_username.trim(), settings.cwmp_password.trim());
    }

    push_unique("acs", "acs");
    push_unique("", "");
    candidates
}

async fn trigger_connection_request_with_fallback(
    state: &AppState,
    device: &Device,
    timeout_override: Option<Duration>,
) -> (bool, Option<u16>, Option<String>) {
    let Some(url) = device.connection_request_url.clone() else {
        return (
            false,
            None,
            Some("Device has no ConnectionRequestURL".to_string()),
        );
    };

    let timeout = timeout_override.unwrap_or_else(|| Duration::from_secs(state.config.conn_req_timeout_secs));
    let candidates = build_connection_request_candidates(state, device);

    for (username, password) in candidates {
        let params = ConnectionRequestParams {
            url: url.clone(),
            username,
            password,
            timeout,
            allow_loopback: state.config.allow_loopback_conn_req,
        };
        match trigger_connection_request(&state.http_client, &params).await {
            Ok(401) => continue,
            Ok(status) => return (true, Some(status), None),
            Err(e) => return (true, None, Some(e.to_string())),
        }
    }

    (
        true,
        Some(401),
        Some("Connection Request returned HTTP 401".to_string()),
    )
}

pub fn spawn_connection_request(state: &AppState, device: &Device) -> bool {
    if device.connection_request_url.is_none() {
        return false;
    }
    let state_clone = state.clone();
    let device_clone = device.clone();
    let sn = device.serial_number.clone();

    tokio::spawn(async move {
        match trigger_connection_request_with_fallback(&state_clone, &device_clone, None).await {
            (true, Some(status), None) => {
                tracing::info!(sn = %sn, status, "Connection Request completed");
            }
            (true, status, Some(err)) => {
                tracing::warn!(sn = %sn, status = ?status, error = %err, "Connection Request failed");
            }
            _ => {}
        }
    });

    true
}

fn task_response_from_task(
    device: &Device,
    task: &Task,
    cr_triggered: bool,
    cr_status: Option<u16>,
    cr_error: Option<String>,
    executed: Option<bool>,
    cancelled: Option<bool>,
) -> TaskAcceptedResponse {
    let result = if task.status == "DONE" {
        task.payload.get("result").cloned()
    } else {
        None
    };
    TaskAcceptedResponse {
        task_id: task.id,
        serial_number: device.serial_number.clone(),
        task_type: task.task_type.clone(),
        status: task.status.clone(),
        connection_request_triggered: cr_triggered,
        connection_request_status: cr_status,
        connection_request_error: cr_error,
        executed,
        cancelled,
        error_message: task.error_message.clone(),
        result,
    }
}

async fn execute_or_wait_task(
    state: &AppState,
    device: &Device,
    task: Task,
    wait_secs: Option<u64>,
    cancel_on_timeout: Option<bool>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    let wait = wait_secs.unwrap_or(0).min(25);
    let cancel = cancel_on_timeout.unwrap_or(false);

    if wait == 0 {
        let triggered = spawn_connection_request(state, device);
        return Ok((
            StatusCode::ACCEPTED,
            Json(task_response_from_task(
                device,
                &task,
                triggered,
                None,
                None,
                None,
                None,
            )),
        ));
    }

    let notify = state.cwmp_sessions.register_task_waiter(task.id);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait);

    let cr_timeout = Duration::from_secs(state.config.conn_req_timeout_secs.min(wait.max(2)));
    let (cr_triggered, cr_status, mut cr_error) =
        trigger_connection_request_with_fallback(state, device, Some(cr_timeout)).await;

    if cr_error.is_none() {
        if let Some(code) = cr_status {
            if code != 200 && code != 204 {
                cr_error = Some(format!("Connection Request returned HTTP {code}"));
            }
        }
    }

    if cr_error.is_some() {
        if let Some(current) = db::get_task_by_id(&state.db, task.id).await? {
            if current.status == "PENDING" && cancel {
                let deleted = db::delete_pending_task(&state.db, task.id).await?;
                state.cwmp_sessions.unregister_task_waiter(task.id);
                if deleted {
                    let mut resp = task_response_from_task(
                        device,
                        &current,
                        cr_triggered,
                        cr_status,
                        cr_error,
                        Some(false),
                        Some(true),
                    );
                    resp.status = "CANCELLED".to_string();
                    return Ok((StatusCode::GATEWAY_TIMEOUT, Json(resp)));
                }
            }
        }
    }

    loop {
        if let Some(current) = db::get_task_by_id(&state.db, task.id).await? {
            if current.status == "DONE" {
                state.cwmp_sessions.unregister_task_waiter(task.id);
                return Ok((
                    StatusCode::OK,
                    Json(task_response_from_task(
                        device,
                        &current,
                        cr_triggered,
                        cr_status,
                        cr_error,
                        Some(true),
                        Some(false),
                    )),
                ));
            }
            if current.status == "FAILED" {
                state.cwmp_sessions.unregister_task_waiter(task.id);
                return Ok((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(task_response_from_task(
                        device,
                        &current,
                        cr_triggered,
                        cr_status,
                        cr_error,
                        Some(false),
                        Some(false),
                    )),
                ));
            }
        }

        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        let step = Duration::from_millis(250).min(deadline - now);
        tokio::select! {
            _ = notify.notified() => {},
            _ = tokio::time::sleep(step) => {},
        }
    }

    state.cwmp_sessions.unregister_task_waiter(task.id);

    if let Some(current) = db::get_task_by_id(&state.db, task.id).await? {
        if current.status == "DONE" {
            return Ok((
                StatusCode::OK,
                Json(task_response_from_task(
                    device,
                    &current,
                    cr_triggered,
                    cr_status,
                    cr_error,
                    Some(true),
                    Some(false),
                )),
            ));
        }
        if current.status == "FAILED" {
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(task_response_from_task(
                    device,
                    &current,
                    cr_triggered,
                    cr_status,
                    cr_error,
                    Some(false),
                    Some(false),
                )),
            ));
        }
        if current.status == "PENDING" && cancel {
            let deleted = db::delete_pending_task(&state.db, task.id).await?;
            if deleted {
                let mut resp = task_response_from_task(
                    device,
                    &current,
                    cr_triggered,
                    cr_status,
                    cr_error.or_else(|| Some("Timed out waiting for CPE response".to_string())),
                    Some(false),
                    Some(true),
                );
                resp.status = "CANCELLED".to_string();
                return Ok((StatusCode::GATEWAY_TIMEOUT, Json(resp)));
            }
            if let Some(latest) = db::get_task_by_id(&state.db, task.id).await? {
                let code = match latest.status.as_str() {
                    "DONE" => StatusCode::OK,
                    "FAILED" => StatusCode::UNPROCESSABLE_ENTITY,
                    _ => StatusCode::ACCEPTED,
                };
                return Ok((
                    code,
                    Json(task_response_from_task(
                        device,
                        &latest,
                        cr_triggered,
                        cr_status,
                        cr_error,
                        Some(latest.status == "DONE"),
                        Some(false),
                    )),
                ));
            }
        }
        return Ok((
            StatusCode::ACCEPTED,
            Json(task_response_from_task(
                device,
                &current,
                cr_triggered,
                cr_status,
                cr_error,
                Some(false),
                Some(false),
            )),
        ));
    }

    Ok((
        StatusCode::ACCEPTED,
        Json(task_response_from_task(
            device,
            &task,
            cr_triggered,
            cr_status,
            cr_error,
            Some(false),
            Some(false),
        )),
    ))
}

pub async fn set_wifi(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    Json(req): Json<SetWifiRequest>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    if req.ssid.is_none() && req.password.is_none() {
        return Err(AppError::BadRequest(
            "At least one of ssid or password is required".to_string(),
        ));
    }
    if let Some(ref s) = req.ssid {
        if s.is_empty() || s.len() > 32 {
            return Err(AppError::BadRequest(
                "ssid must be between 1 and 32 bytes".to_string(),
            ));
        }
    }
    if let Some(ref p) = req.password {
        if p.len() < 8 || p.len() > 63 {
            return Err(AppError::BadRequest(
                "password must be between 8 and 63 characters".to_string(),
            ));
        }
    }

    let device = resolve_or_flush_device(&state, &sn).await?;
    let payload = json!({
        "ssid": req.ssid,
        "password": req.password,
        "wlan_index": req.wlan_index.unwrap_or(1),
        "password_path": req.password_path,
    });

    let task = db::insert_pending_task(&state.db, device.id, "SET_WIFI", payload).await?;
    state.buffer.mark_pending_task(&device.serial_number);
    execute_or_wait_task(&state, &device, task, req.wait_secs, req.cancel_on_timeout).await
}

pub async fn reboot_device(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    body: Option<Json<RebootRequest>>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let device = resolve_or_flush_device(&state, &sn).await?;
    let task = db::insert_pending_task(&state.db, device.id, "REBOOT", json!({})).await?;
    state.buffer.mark_pending_task(&device.serial_number);
    execute_or_wait_task(&state, &device, task, req.wait_secs, req.cancel_on_timeout).await
}

pub async fn refresh_device(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    body: Option<Json<RefreshRequest>>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let device = resolve_or_flush_device(&state, &sn).await?;
    let payload = json!({
        "parameters": req.parameters,
        "parameter_groups": req.parameter_groups,
        "include_sensitive": req.include_sensitive.unwrap_or(false),
    });
    let task = db::insert_pending_task(&state.db, device.id, "REFRESH", payload).await?;
    state.buffer.mark_pending_task(&device.serial_number);
    execute_or_wait_task(&state, &device, task, req.wait_secs, req.cancel_on_timeout).await
}

pub async fn set_params(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    Json(req): Json<SetParamsRequest>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    if req.parameters.is_empty() {
        return Err(AppError::BadRequest(
            "parameters list must not be empty".to_string(),
        ));
    }

    let device = resolve_or_flush_device(&state, &sn).await?;
    let payload = json!({ "parameters": req.parameters });
    let task = db::insert_pending_task(&state.db, device.id, "SET_PARAMS", payload).await?;
    state.buffer.mark_pending_task(&device.serial_number);
    execute_or_wait_task(&state, &device, task, req.wait_secs, req.cancel_on_timeout).await
}

pub async fn list_device_tasks(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    Query(query): Query<TaskListQuery>,
) -> Result<Json<Vec<Task>>, AppError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let tasks = db::list_device_tasks(&state.db, &sn, limit).await?;
    Ok(Json(tasks))
}

pub async fn get_task(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Task>, AppError> {
    let task = db::get_task_by_id(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Task {id} not found")))?;
    Ok(Json(task))
}

pub async fn delete_task(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let task = db::get_task_by_id(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Task {id} not found")))?;
    if task.status != "PENDING" {
        return Err(AppError::Conflict(format!(
            "Task {id} is already {} and cannot be cancelled",
            task.status
        )));
    }
    let deleted = db::delete_pending_task(&state.db, id).await?;
    if !deleted {
        return Err(AppError::Conflict(format!(
            "Task {id} is no longer PENDING"
        )));
    }
    state.cwmp_sessions.unregister_task_waiter(id);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn discover_device(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(sn): Path<String>,
    body: Option<Json<DiscoverRequest>>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), AppError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let device = resolve_or_flush_device(&state, &sn).await?;
    let payload = json!({
        "path": req.path.unwrap_or_default(),
        "next_level": req.next_level.unwrap_or(true),
    });
    let task = db::insert_pending_task(&state.db, device.id, "DISCOVER", payload).await?;
    state.buffer.mark_pending_task(&device.serial_number);
    execute_or_wait_task(&state, &device, task, req.wait_secs, req.cancel_on_timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn redacts_sensitive_keys_in_api_response() {
        let dev = Device {
            id: 1,
            serial_number: "SN1".to_string(),
            oui: None,
            manufacturer: None,
            product_class: None,
            software_version: None,
            ip_address: None,
            connection_request_url: None,
            rx_power: None,
            tx_power: None,
            temperature: None,
            ssid_1: None,
            pppoe_username: None,
            extra_params: json!({
                "connection_request_username": "cpe",
                "connection_request_password": "secret-cpe-password",
                "last_gpv": { "Device.DeviceInfo.SoftwareVersion": "1.0" }
            }),
            status: "ONLINE".to_string(),
            last_inform_at: None,
            created_at: Utc::now(),
        };

        let sanitized = sanitize_device_for_api(dev);
        let obj = sanitized.extra_params.as_object().unwrap();
        assert!(obj.contains_key("connection_request_username"));
        assert!(obj.contains_key("last_gpv"));
        assert!(!obj.contains_key("connection_request_password"));
    }
}
