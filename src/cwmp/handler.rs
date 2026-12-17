use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::buffer::BufferedDeviceUpdate;
use crate::cwmp::builder::{
    build_get_parameter_names, build_get_parameter_values, build_inform_response, build_reboot,
    build_set_parameter_values, build_transfer_complete_response, profile_refresh_parameters,
    profile_wifi_paths,
};
use crate::cwmp::conn_req::{md5_hex, parse_auth_kv};
use crate::cwmp::parser::{
    extract_telemetry_with_profile, is_sensitive_param_name, parse_cwmp_message, CwmpBody,
    DataModel,
};
use crate::cwmp::{ActiveRpc, CwmpSession, RefreshTaskContext, WifiTaskContext};
use crate::db;
use crate::presets::PlannedPresetRpc;
use crate::settings::AcsSettings;
use crate::state::AppState;

pub async fn cwmp_endpoint(
    State(state): State<AppState>,
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let debug = state.config.debug_cwmp;
    if debug {
        tracing::info!(
            peer = %peer_addr,
            body = %String::from_utf8_lossy(&body),
            "CWMP << incoming"
        );
    }

    let settings = state.settings.get();
    let session_cookie = extract_session_cookie(&headers);
    if !verify_cwmp_auth(&settings, &headers, session_cookie.as_deref(), &state) {
        let nonce = state.cwmp_sessions.issue_nonce();
        let opaque = Uuid::new_v4().simple().to_string();
        let challenge = format!(
            "Digest realm=\"ACS\", qop=\"auth\", nonce=\"{nonce}\", opaque=\"{opaque}\""
        );
        if debug {
            tracing::info!(peer = %peer_addr, "CWMP >> 401 Unauthorized");
        }
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
        )
            .into_response();
    }

    let peer_ip = Some(peer_addr.ip().to_string());
    let response = if body.is_empty() {
        handle_empty_post(&state, &settings, session_cookie.as_deref()).await
    } else {
        handle_soap_message(
            &state,
            &settings,
            &headers,
            peer_ip,
            session_cookie.as_deref(),
            &body,
        )
        .await
    };

    if debug {
        tracing::info!(
            peer = %peer_addr,
            status = %response.status(),
            "CWMP >> outgoing"
        );
    }

    response
}

async fn handle_empty_post(
    state: &AppState,
    settings: &AcsSettings,
    session_cookie: Option<&str>,
) -> Response {
    let Some(token) = session_cookie else {
        return StatusCode::NO_CONTENT.into_response();
    };
    dispatch_next_action(state, settings, token, None).await
}

async fn handle_soap_message(
    state: &AppState,
    settings: &AcsSettings,
    headers: &HeaderMap,
    peer_ip: Option<String>,
    session_cookie: Option<&str>,
    body: &[u8],
) -> Response {
    let envelope = match parse_cwmp_message(body) {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!(error = %e, "Failed to parse CWMP SOAP message");
            return (StatusCode::BAD_REQUEST, format!("Invalid CWMP XML: {e}")).into_response();
        }
    };

    match envelope.body {
        CwmpBody::Inform(mut inform) => {
            let is_new = state.buffer.mark_known(&inform.serial_number);

            let profile = state.profiles.resolve(
                inform.oui.as_deref(),
                inform.manufacturer.as_deref(),
                inform.product_class.as_deref(),
                inform.telemetry.data_model,
            );
            inform.telemetry =
                extract_telemetry_with_profile(&inform.parameters, profile.as_ref());

            let resolved_ip = inform
                .telemetry
                .ip_address
                .clone()
                .or_else(|| extract_client_ip(headers))
                .or(peer_ip);
            state.buffer.record(BufferedDeviceUpdate {
                serial_number: inform.serial_number.clone(),
                oui: inform.oui.clone(),
                manufacturer: inform.manufacturer.clone(),
                product_class: inform.product_class.clone(),
                software_version: inform.telemetry.software_version.clone(),
                ip_address: resolved_ip,
                connection_request_url: inform.telemetry.connection_request_url.clone(),
                rx_power: inform.telemetry.rx_power,
                tx_power: inform.telemetry.tx_power,
                temperature: inform.telemetry.temperature,
                ssid_1: inform.telemetry.ssid_1.clone(),
                pppoe_username: inform.telemetry.pppoe_username.clone(),
                extra_params: inform.telemetry.extra_params.clone(),
                status: "ONLINE".to_string(),
                last_inform_at: Utc::now(),
            });

            let token = Uuid::new_v4().simple().to_string();
            let pending_presets = state.presets.plan_session_actions(
                &inform,
                is_new,
                profile.as_ref(),
                settings,
                &state.config,
            );

            state.cwmp_sessions.insert(
                token.clone(),
                CwmpSession {
                    serial_number: inform.serial_number,
                    oui: inform.oui,
                    manufacturer: inform.manufacturer,
                    product_class: inform.product_class,
                    software_version: inform.telemetry.software_version.clone(),
                    cwmp_ns: envelope.cwmp_ns.clone(),
                    data_model: inform.telemetry.data_model,
                    pending_presets,
                    active_rpc: None,
                    last_activity: Instant::now(),
                },
            );

            let xml = build_inform_response(envelope.cwmp_id.as_deref(), &envelope.cwmp_ns);
            if state.config.debug_cwmp {
                tracing::info!(xml = %xml, "CWMP >> InformResponse");
            }
            let cookie_val = format!("acs_session={token}; Path=/; HttpOnly");
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, HeaderValue::from_static("text/xml; charset=\"utf-8\"")),
                    (
                        header::SET_COOKIE,
                        HeaderValue::from_str(&cookie_val)
                            .unwrap_or_else(|_| HeaderValue::from_static("acs_session=invalid")),
                    ),
                ],
                xml,
            )
                .into_response()
        }
        CwmpBody::SetParameterValuesResponse { status } => {
            if let Some(token) = session_cookie {
                let (sn, mfg, pc, sw, active_task) =
                    if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                        sess.last_activity = Instant::now();
                        (
                            Some(sess.serial_number.clone()),
                            sess.manufacturer.clone(),
                            sess.product_class.clone(),
                            sess.software_version.clone(),
                            sess.active_rpc.take(),
                        )
                    } else {
                        (None, None, None, None, None)
                    };

                if let Some(ActiveRpc::Task {
                    task_id,
                    wifi_ctx: Some(ctx),
                    ..
                }) = active_task
                {
                    if ctx.wlan_index == 1 {
                        if let (Some(serial_number), Some((_, new_ssid))) =
                            (sn, ctx.ssid.as_ref())
                        {
                            state.buffer.record(BufferedDeviceUpdate {
                                serial_number,
                                oui: None,
                                manufacturer: None,
                                product_class: None,
                                software_version: None,
                                ip_address: None,
                                connection_request_url: None,
                                rx_power: None,
                                tx_power: None,
                                temperature: None,
                                ssid_1: Some(new_ssid.clone()),
                                pppoe_username: None,
                                extra_params: serde_json::Map::new(),
                                status: "ONLINE".to_string(),
                                last_inform_at: Utc::now(),
                            });
                        }
                    }
                    let result = serde_json::json!({
                        "status": status,
                        "wlan_index": ctx.wlan_index,
                        "ssid_path": ctx.ssid.as_ref().map(|(p, _)| p),
                        "password_path": ctx.current_password_path,
                        "retries": ctx.retry_count,
                    });
                    if let Err(e) = db::complete_task_with_result(&state.db, task_id, result).await {
                        tracing::error!(task_id, error = %e, "Failed to mark SET_WIFI task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::Task { task_id, .. }) = active_task {
                    if let Err(e) = db::complete_task(&state.db, task_id).await {
                        tracing::error!(task_id, error = %e, "Failed to mark task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::PresetAction {
                    preset_id,
                    mark_preset_done,
                    current_variant_idx,
                    ..
                }) = active_task
                {
                    state.presets.record_learned_variant(
                        preset_id,
                        mfg.as_deref(),
                        pc.as_deref(),
                        sw.as_deref(),
                        current_variant_idx,
                    );
                    if mark_preset_done {
                        if let Some(serial_number) = sn {
                            state.presets.record_success(&serial_number, preset_id);
                        }
                    }
                }
                return dispatch_next_action(state, settings, token, envelope.cwmp_id.as_deref()).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        CwmpBody::RebootResponse => {
            if let Some(token) = session_cookie {
                let active_task = if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                    sess.last_activity = Instant::now();
                    sess.active_rpc.take()
                } else {
                    None
                };

                if let Some(ActiveRpc::Task { task_id, .. }) = active_task {
                    if let Err(e) = db::complete_task(&state.db, task_id).await {
                        tracing::error!(task_id, error = %e, "Failed to mark task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                }
                return dispatch_next_action(state, settings, token, envelope.cwmp_id.as_deref()).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        CwmpBody::GetParameterValuesResponse { parameters, .. } => {
            if let Some(token) = session_cookie {
                let (sn, oui, mfg, pc, dm, active_task, cwmp_ns) =
                    if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                        sess.last_activity = Instant::now();
                        (
                            Some(sess.serial_number.clone()),
                            sess.oui.clone(),
                            sess.manufacturer.clone(),
                            sess.product_class.clone(),
                            sess.data_model,
                            sess.active_rpc.take(),
                            sess.cwmp_ns.clone(),
                        )
                    } else {
                        (None, None, None, None, DataModel::Tr098, None, envelope.cwmp_ns.clone())
                    };

                let profile = state.profiles.resolve(
                    oui.as_deref(),
                    mfg.as_deref(),
                    pc.as_deref(),
                    dm,
                );
                let mut telemetry =
                    extract_telemetry_with_profile(&parameters, profile.as_ref());

                let mut safe_raw = serde_json::Map::new();
                for (k, v) in parameters.iter().take(300) {
                    if is_sensitive_param_name(k) {
                        continue;
                    }
                    safe_raw.insert(k.clone(), serde_json::Value::String(v.clone()));
                }
                let raw_val = serde_json::Value::Object(safe_raw);
                telemetry
                    .extra_params
                    .insert("last_gpv".to_string(), raw_val.clone());

                if let Some(serial_number) = sn.as_deref() {
                    if let Some(ActiveRpc::PresetAction {
                        preset_id,
                        mark_preset_done,
                        ..
                    }) = &active_task
                    {
                        if *mark_preset_done {
                            state.presets.record_success(serial_number, *preset_id);
                        }
                    }
                }

                if let Some(serial_number) = sn {
                    state.buffer.record(BufferedDeviceUpdate {
                        serial_number,
                        oui: None,
                        manufacturer: None,
                        product_class: None,
                        software_version: telemetry.software_version,
                        ip_address: telemetry.ip_address,
                        connection_request_url: telemetry.connection_request_url,
                        rx_power: telemetry.rx_power,
                        tx_power: telemetry.tx_power,
                        temperature: telemetry.temperature,
                        ssid_1: telemetry.ssid_1,
                        pppoe_username: telemetry.pppoe_username,
                        extra_params: telemetry.extra_params,
                        status: "ONLINE".to_string(),
                        last_inform_at: Utc::now(),
                    });
                }

                if let Some(ActiveRpc::Task {
                    task_id,
                    refresh_ctx: Some(mut rctx),
                    ..
                }) = active_task
                {
                    for (k, v) in &parameters {
                        if rctx.accumulated.len() >= 2000 {
                            break;
                        }
                        if !rctx.include_sensitive && is_sensitive_param_name(k) {
                            continue;
                        }
                        rctx.accumulated
                            .insert(k.clone(), serde_json::Value::String(v.clone()));
                    }

                    if let Some(next_names) = rctx.remaining_groups.pop_front() {
                        rctx.batch_index += 1;
                        let next_id = envelope
                            .cwmp_id
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .unwrap_or_else(|| rctx.batch_index.to_string());
                        let xml = build_get_parameter_values(&next_id, &cwmp_ns, &next_names);
                        if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                            sess.active_rpc = Some(ActiveRpc::Task {
                                task_id,
                                wifi_ctx: None,
                                refresh_ctx: Some(rctx),
                            });
                        }
                        return xml_ok_response(xml, state.config.debug_cwmp);
                    }

                    if !rctx.faults.is_empty() {
                        rctx.accumulated.insert(
                            "_faults".to_string(),
                            serde_json::Value::Array(
                                rctx.faults
                                    .into_iter()
                                    .map(serde_json::Value::String)
                                    .collect(),
                            ),
                        );
                    }
                    if let Err(e) = db::complete_task_with_result(
                        &state.db,
                        task_id,
                        serde_json::Value::Object(rctx.accumulated),
                    )
                    .await
                    {
                        tracing::error!(task_id, error = %e, "Failed to mark REFRESH task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::Task { task_id, .. }) = active_task {
                    if let Err(e) =
                        db::complete_task_with_result(&state.db, task_id, raw_val).await
                    {
                        tracing::error!(task_id, error = %e, "Failed to mark REFRESH task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                }
                return dispatch_next_action(state, settings, token, envelope.cwmp_id.as_deref()).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        CwmpBody::GetParameterNamesResponse { parameters } => {
            if let Some(token) = session_cookie {
                let (sn, active_task) = if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                    sess.last_activity = Instant::now();
                    (Some(sess.serial_number.clone()), sess.active_rpc.take())
                } else {
                    (None, None)
                };

                let capped: Vec<_> = parameters.into_iter().take(500).collect();
                let result_val = serde_json::to_value(&capped).unwrap_or(serde_json::Value::Null);

                if let Some(serial_number) = sn {
                    let mut extra = serde_json::Map::new();
                    extra.insert("discovered_params".to_string(), result_val.clone());
                    state.buffer.record(BufferedDeviceUpdate {
                        serial_number,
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
                        extra_params: extra,
                        status: "ONLINE".to_string(),
                        last_inform_at: Utc::now(),
                    });
                }

                if let Some(ActiveRpc::Task { task_id, .. }) = active_task {
                    if let Err(e) =
                        db::complete_task_with_result(&state.db, task_id, result_val).await
                    {
                        tracing::error!(task_id, error = %e, "Failed to mark DISCOVER task DONE");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                }
                return dispatch_next_action(state, settings, token, envelope.cwmp_id.as_deref()).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        CwmpBody::Fault(fault) => {
            if let Some(token) = session_cookie {
                let (sn, mfg, pc, active_task, cwmp_ns) =
                    if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                        sess.last_activity = Instant::now();
                        (
                            Some(sess.serial_number.clone()),
                            sess.manufacturer.clone(),
                            sess.product_class.clone(),
                            sess.active_rpc.take(),
                            sess.cwmp_ns.clone(),
                        )
                    } else {
                        (None, None, None, None, envelope.cwmp_ns.clone())
                    };

                if let Some(ActiveRpc::Task {
                    task_id,
                    wifi_ctx: Some(mut ctx),
                    ..
                }) = active_task
                {
                    if let (Some(cur_pw_path), Some(pw)) = (
                        ctx.current_password_path.as_deref(),
                        ctx.password.as_deref(),
                    ) {
                        if fault.is_retryable_param_fault(cur_pw_path)
                            && !ctx.remaining_password_paths.is_empty()
                        {
                            let next_path = ctx.remaining_password_paths.remove(0);
                            ctx.current_password_path = Some(next_path.clone());
                            ctx.retry_count += 1;

                            let mut params = Vec::new();
                            if let Some(ref s) = ctx.ssid {
                                params.push((s.0.clone(), s.1.clone(), "xsd:string"));
                            }
                            params.push((next_path.clone(), pw.to_string(), "xsd:string"));
                            let refs: Vec<(&str, &str, &str)> = params
                                .iter()
                                .map(|(k, v, t)| (k.as_str(), v.as_str(), *t))
                                .collect();
                            let rpc_id = (ctx.retry_count + 1).to_string();
                            let xml = build_set_parameter_values(
                                &rpc_id,
                                &cwmp_ns,
                                &refs,
                                &format!("wifi-{task_id}"),
                            );

                            if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                                sess.active_rpc = Some(ActiveRpc::Task {
                                    task_id,
                                    wifi_ctx: Some(ctx),
                                    refresh_ctx: None,
                                });
                            }
                            tracing::info!(
                                task_id,
                                next_path = %next_path,
                                fault = %fault.summary(),
                                "Retrying SET_WIFI with fallback password path"
                            );
                            return xml_ok_response(xml, state.config.debug_cwmp);
                        }
                    }
                    if let Err(e) = db::fail_task(&state.db, task_id, &fault.summary()).await {
                        tracing::error!(task_id, error = %e, "Failed to mark task FAILED");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::Task {
                    task_id,
                    refresh_ctx: Some(mut rctx),
                    ..
                }) = active_task
                {
                    rctx.faults.push(fault.summary());
                    if let Some(next_names) = rctx.remaining_groups.pop_front() {
                        rctx.batch_index += 1;
                        let next_id = envelope
                            .cwmp_id
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .unwrap_or_else(|| rctx.batch_index.to_string());
                        let xml = build_get_parameter_values(&next_id, &cwmp_ns, &next_names);
                        if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                            sess.active_rpc = Some(ActiveRpc::Task {
                                task_id,
                                wifi_ctx: None,
                                refresh_ctx: Some(rctx),
                            });
                        }
                        return xml_ok_response(xml, state.config.debug_cwmp);
                    }
                    if !rctx.accumulated.is_empty() {
                        rctx.accumulated.insert(
                            "_faults".to_string(),
                            serde_json::Value::Array(
                                rctx.faults
                                    .into_iter()
                                    .map(serde_json::Value::String)
                                    .collect(),
                            ),
                        );
                        if let Err(e) = db::complete_task_with_result(
                            &state.db,
                            task_id,
                            serde_json::Value::Object(rctx.accumulated),
                        )
                        .await
                        {
                            tracing::error!(task_id, error = %e, "Failed to mark partial REFRESH task DONE");
                        }
                    } else if let Err(e) =
                        db::fail_task(&state.db, task_id, &rctx.faults.join(" | ")).await
                    {
                        tracing::error!(task_id, error = %e, "Failed to mark REFRESH task FAILED");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::Task { task_id, .. }) = active_task {
                    if let Err(e) = db::fail_task(&state.db, task_id, &fault.summary()).await {
                        tracing::error!(task_id, error = %e, "Failed to mark task FAILED");
                    }
                    state.cwmp_sessions.notify_task_done(task_id);
                } else if let Some(ActiveRpc::PresetAction {
                    preset_id,
                    preset_name,
                    mark_preset_done,
                    mut remaining_attempts,
                    ..
                }) = active_task
                {
                    if fault.is_retryable_preset_fault() {
                        if let Some((next_variant_idx, next_params)) = remaining_attempts.pop_front()
                        {
                            let refs: Vec<(&str, &str, &str)> = next_params
                                .iter()
                                .map(|(k, v, t)| (k.as_str(), v.as_str(), t.as_str()))
                                .collect();
                            let rpc_id = envelope
                                .cwmp_id
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string)
                                .unwrap_or_else(|| format!("p{}", next_variant_idx + 1));
                            let xml = build_set_parameter_values(
                                &rpc_id,
                                &cwmp_ns,
                                &refs,
                                &format!("preset-{preset_id}"),
                            );
                            if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                                sess.active_rpc = Some(ActiveRpc::PresetAction {
                                    preset_id,
                                    preset_name,
                                    mark_preset_done,
                                    current_variant_idx: next_variant_idx,
                                    remaining_attempts,
                                });
                            }
                            tracing::debug!(
                                sn = ?sn,
                                preset_id,
                                next_variant_idx,
                                fault = %fault.summary(),
                                "Retrying preset SET_PARAMS with fallback path"
                            );
                            return xml_ok_response(xml, state.config.debug_cwmp);
                        }
                    }
                    let summary = fault.summary();
                    if let Some(serial_number) = sn.as_deref() {
                        state.presets.record_failure(
                            serial_number,
                            preset_id,
                            mfg.as_deref(),
                            pc.as_deref(),
                            &summary,
                        );
                    }
                    if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                        sess.pending_presets.retain(|p| match p {
                            PlannedPresetRpc::SetParams { preset_id: pid, .. }
                            | PlannedPresetRpc::Refresh { preset_id: pid, .. } => *pid != preset_id,
                        });
                    }
                    tracing::warn!(
                        sn = ?sn,
                        preset_id,
                        preset_name = %preset_name,
                        fault = %summary,
                        "Preset CWMP action faulted"
                    );
                }
                return dispatch_next_action(state, settings, token, envelope.cwmp_id.as_deref()).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        CwmpBody::TransferComplete { .. } => {
            let xml =
                build_transfer_complete_response(envelope.cwmp_id.as_deref(), &envelope.cwmp_ns);
            xml_ok_response(xml, state.config.debug_cwmp)
        }
        CwmpBody::Unknown(op) => {
            tracing::warn!(op = %op, "Unhandled CWMP SOAP operation");
            StatusCode::NO_CONTENT.into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
struct ParamSpec {
    name: String,
    value: String,
    #[serde(rename = "type")]
    xsd_type: Option<String>,
}

async fn dispatch_next_action(
    state: &AppState,
    _settings: &AcsSettings,
    token: &str,
    cwmp_id_opt: Option<&str>,
) -> Response {
    let (sn, oui, manufacturer, product_class, cwmp_ns, data_model, next_preset) = {
        let Some(mut sess) = state.cwmp_sessions.get_mut(token) else {
            return StatusCode::NO_CONTENT.into_response();
        };
        sess.last_activity = Instant::now();
        let next_preset = sess.pending_presets.pop_front();
        (
            sess.serial_number.clone(),
            sess.oui.clone(),
            sess.manufacturer.clone(),
            sess.product_class.clone(),
            sess.cwmp_ns.clone(),
            sess.data_model,
            next_preset,
        )
    };

    let rpc_id = cwmp_id_opt
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| "1".to_string());

    let profile = state.profiles.resolve(
        oui.as_deref(),
        manufacturer.as_deref(),
        product_class.as_deref(),
        data_model,
    );

    if let Some(preset_rpc) = next_preset {
        match preset_rpc {
            PlannedPresetRpc::SetParams {
                preset_id,
                preset_name,
                attempts,
                mark_preset_done,
            } => {
                let mut queue: VecDeque<(usize, Vec<(String, String, String)>)> =
                    attempts.into_iter().collect();
                if let Some((first_variant_idx, first_params)) = queue.pop_front() {
                    if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                        sess.active_rpc = Some(ActiveRpc::PresetAction {
                            preset_id,
                            preset_name,
                            mark_preset_done,
                            current_variant_idx: first_variant_idx,
                            remaining_attempts: queue,
                        });
                    }
                    let refs: Vec<(&str, &str, &str)> = first_params
                        .iter()
                        .map(|(k, v, t)| (k.as_str(), v.as_str(), t.as_str()))
                        .collect();
                    let xml = build_set_parameter_values(
                        &rpc_id,
                        &cwmp_ns,
                        &refs,
                        &format!("preset-{preset_id}"),
                    );
                    return xml_ok_response(xml, state.config.debug_cwmp);
                }
            }
            PlannedPresetRpc::Refresh {
                preset_id,
                preset_name,
                custom_params,
                mark_preset_done,
            } => {
                if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                    sess.active_rpc = Some(ActiveRpc::PresetAction {
                        preset_id,
                        preset_name,
                        mark_preset_done,
                        current_variant_idx: 0,
                        remaining_attempts: VecDeque::new(),
                    });
                }
                let names = if custom_params.is_empty() {
                    profile_refresh_parameters(
                        profile.as_ref(),
                        data_model,
                        manufacturer.as_deref(),
                    )
                } else {
                    custom_params
                };
                let xml = build_get_parameter_values(&rpc_id, &cwmp_ns, &names);
                return xml_ok_response(xml, state.config.debug_cwmp);
            }
        }
    }

    let Some(pending_gen) = state.buffer.pending_task_gen(&sn) else {
        state.cwmp_sessions.remove(token);
        return StatusCode::NO_CONTENT.into_response();
    };

    match db::pop_next_pending_task(&state.db, &sn).await {
        Ok(Some(task)) => {
            let mut wifi_ctx: Option<WifiTaskContext> = None;
            let mut refresh_ctx: Option<RefreshTaskContext> = None;

            let xml = match task.task_type.as_str() {
                "REBOOT" => build_reboot(&rpc_id, &cwmp_ns, &format!("reboot-{}", task.id)),
                "REFRESH" => {
                    let include_sensitive = task
                        .payload
                        .get("include_sensitive")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let groups: Vec<Vec<String>> = task
                        .payload
                        .get("parameter_groups")
                        .and_then(|v| serde_json::from_value::<Vec<Vec<String>>>(v.clone()).ok())
                        .map(|gs| {
                            gs.into_iter()
                                .filter(|g| !g.is_empty())
                                .collect::<Vec<Vec<String>>>()
                        })
                        .unwrap_or_default();

                    if !groups.is_empty() {
                        let mut queue: VecDeque<Vec<String>> = groups.into_iter().collect();
                        let first_names = queue.pop_front().unwrap_or_default();
                        refresh_ctx = Some(RefreshTaskContext {
                            remaining_groups: queue,
                            accumulated: serde_json::Map::new(),
                            faults: Vec::new(),
                            include_sensitive,
                            batch_index: 1,
                        });
                        build_get_parameter_values(&rpc_id, &cwmp_ns, &first_names)
                    } else {
                        let custom_params: Option<Vec<String>> = task
                            .payload
                            .get("parameters")
                            .and_then(|v| serde_json::from_value(v.clone()).ok());
                        let names = custom_params.filter(|v| !v.is_empty()).unwrap_or_else(|| {
                            profile_refresh_parameters(
                                profile.as_ref(),
                                data_model,
                                manufacturer.as_deref(),
                            )
                        });
                        refresh_ctx = Some(RefreshTaskContext {
                            remaining_groups: VecDeque::new(),
                            accumulated: serde_json::Map::new(),
                            faults: Vec::new(),
                            include_sensitive,
                            batch_index: 1,
                        });
                        build_get_parameter_values(&rpc_id, &cwmp_ns, &names)
                    }
                }
                "DISCOVER" => {
                    let path = task
                        .payload
                        .get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let next_level = task
                        .payload
                        .get("next_level")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    build_get_parameter_names(&rpc_id, &cwmp_ns, path, next_level)
                }
                "SET_WIFI" => {
                    let wlan_idx = task
                        .payload
                        .get("wlan_index")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1) as u32;
                    let ssid = task.payload.get("ssid").and_then(|v| v.as_str());
                    let password = task.payload.get("password").and_then(|v| v.as_str());
                    let password_path = task.payload.get("password_path").and_then(|v| v.as_str());
                    let (ssid_path, mut pw_candidates) = profile_wifi_paths(
                        profile.as_ref(),
                        data_model,
                        manufacturer.as_deref(),
                        wlan_idx,
                        password_path,
                    );

                    let mut params: Vec<(String, String, &'static str)> = Vec::new();
                    let ssid_pair = ssid.map(|s| (ssid_path.clone(), s.to_string()));
                    if let Some((ref sp, ref sv)) = ssid_pair {
                        params.push((sp.clone(), sv.clone(), "xsd:string"));
                    }
                    let mut current_password_path = None;
                    if let Some(pw) = password {
                        if !pw_candidates.is_empty() {
                            let first_pw_path = pw_candidates.remove(0);
                            current_password_path = Some(first_pw_path.clone());
                            params.push((first_pw_path, pw.to_string(), "xsd:string"));
                        }
                    }

                    wifi_ctx = Some(WifiTaskContext {
                        wlan_index: wlan_idx,
                        ssid: ssid_pair,
                        password: password.map(ToString::to_string),
                        current_password_path,
                        remaining_password_paths: pw_candidates,
                        retry_count: 0,
                    });

                    if params.is_empty() {
                        let _ = db::fail_task(&state.db, task.id, "Empty SET_WIFI parameters").await;
                        state.cwmp_sessions.remove(token);
                        return StatusCode::NO_CONTENT.into_response();
                    }
                    let refs: Vec<(&str, &str, &str)> = params
                        .iter()
                        .map(|(k, v, t)| (k.as_str(), v.as_str(), *t))
                        .collect();
                    build_set_parameter_values(&rpc_id, &cwmp_ns, &refs, &format!("wifi-{}", task.id))
                }
                "SET_PARAMS" => {
                    let specs: Vec<ParamSpec> = task
                        .payload
                        .get("parameters")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    if specs.is_empty() {
                        let _ = db::fail_task(&state.db, task.id, "Empty SET_PARAMS parameters").await;
                        state.cwmp_sessions.remove(token);
                        return StatusCode::NO_CONTENT.into_response();
                    }
                    let refs: Vec<(&str, &str, &str)> = specs
                        .iter()
                        .map(|p| {
                            (
                                p.name.as_str(),
                                p.value.as_str(),
                                p.xsd_type.as_deref().unwrap_or("xsd:string"),
                            )
                        })
                        .collect();
                    build_set_parameter_values(&rpc_id, &cwmp_ns, &refs, &format!("params-{}", task.id))
                }
                other => {
                    tracing::warn!(task_id = task.id, task_type = %other, "Unknown task_type");
                    let _ = db::fail_task(&state.db, task.id, "Unsupported task_type").await;
                    state.cwmp_sessions.remove(token);
                    return StatusCode::NO_CONTENT.into_response();
                }
            };

            if let Some(mut sess) = state.cwmp_sessions.get_mut(token) {
                sess.active_rpc = Some(ActiveRpc::Task {
                    task_id: task.id,
                    wifi_ctx,
                    refresh_ctx,
                });
            }

            xml_ok_response(xml, state.config.debug_cwmp)
        }
        Ok(None) => {
            state.buffer.clear_pending_task_if_gen(&sn, pending_gen);
            state.cwmp_sessions.remove(token);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "Failed to pop pending task");
            state.cwmp_sessions.remove(token);
            StatusCode::NO_CONTENT.into_response()
        }
    }
}

fn xml_ok_response(xml: String, debug: bool) -> Response {
    if debug {
        tracing::info!(xml = %xml, "CWMP >> outgoing XML");
    }
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/xml; charset=\"utf-8\""),
        )],
        xml,
    )
        .into_response()
}

fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == "acs_session" && !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn extract_client_ip(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn verify_cwmp_auth(
    settings: &AcsSettings,
    headers: &HeaderMap,
    session_cookie: Option<&str>,
    state: &AppState,
) -> bool {
    if !settings.auth_enabled() {
        return true;
    }

    if let Some(token) = session_cookie {
        if state.cwmp_sessions.get_mut(token).is_some() {
            return true;
        }
    }

    let Some(auth_hdr) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };

    verify_auth_header_with_nonce_check(
        auth_hdr,
        &settings.cwmp_username,
        &settings.cwmp_password,
        |n| state.cwmp_sessions.is_valid_nonce(n),
    )
}

#[cfg(test)]
#[allow(dead_code)]
pub fn verify_auth_header(auth_hdr: &str, expected_user: &str, expected_pass: &str) -> bool {
    verify_auth_header_with_nonce_check(auth_hdr, expected_user, expected_pass, |_| true)
}

pub fn verify_auth_header_with_nonce_check<F>(
    auth_hdr: &str,
    expected_user: &str,
    expected_pass: &str,
    is_valid_nonce: F,
) -> bool
where
    F: Fn(&str) -> bool,
{
    let trimmed = auth_hdr.trim();
    if let Some(b64) = trimmed
        .strip_prefix("Basic ")
        .or_else(|| trimmed.strip_prefix("basic "))
    {
        if let Ok(decoded) = BASE64.decode(b64.trim()) {
            if let Ok(creds) = String::from_utf8(decoded) {
                if let Some((u, p)) = creds.split_once(':') {
                    return u == expected_user && p == expected_pass;
                }
            }
        }
        return false;
    }

    if let Some(rest) = trimmed
        .strip_prefix("Digest ")
        .or_else(|| trimmed.strip_prefix("digest "))
    {
        let kv = parse_auth_kv(rest);
        let Some(username) = kv.get("username") else {
            return false;
        };
        if username != expected_user {
            return false;
        }
        let (Some(realm), Some(nonce), Some(uri), Some(response)) = (
            kv.get("realm"),
            kv.get("nonce"),
            kv.get("uri"),
            kv.get("response"),
        ) else {
            return false;
        };

        if !is_valid_nonce(nonce) {
            return false;
        }

        let ha1 = md5_hex(&format!("{username}:{realm}:{expected_pass}"));
        let ha2 = md5_hex(&format!("POST:{uri}"));
        let expected = if let (Some(qop), Some(nc), Some(cnonce)) =
            (kv.get("qop"), kv.get("nc"), kv.get("cnonce"))
        {
            md5_hex(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}"))
        } else {
            md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
        };

        return expected.eq_ignore_ascii_case(response);
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_basic_and_digest_inbound_auth() {
        let basic = format!("Basic {}", BASE64.encode("isp1:secret123"));
        assert!(verify_auth_header(&basic, "isp1", "secret123"));
        assert!(!verify_auth_header(&basic, "isp1", "wrong"));

        let ha1 = md5_hex("isp1:ACS:secret123");
        let ha2 = md5_hex("POST:/cwmp/isp1");
        let resp = md5_hex(&format!("{ha1}:n1:00000001:cn1:auth:{ha2}"));
        let digest = format!(
            "Digest username=\"isp1\", realm=\"ACS\", nonce=\"n1\", uri=\"/cwmp/isp1\", qop=auth, nc=00000001, cnonce=\"cn1\", response=\"{resp}\""
        );
        assert!(verify_auth_header(&digest, "isp1", "secret123"));
        assert!(!verify_auth_header(&digest, "isp1", "wrong"));

        let store = crate::cwmp::CwmpSessionStore::new();
        let issued = store.issue_nonce();
        let resp_issued = md5_hex(&format!("{ha1}:{issued}:00000001:cn1:auth:{ha2}"));
        let digest_issued = format!(
            "Digest username=\"isp1\", realm=\"ACS\", nonce=\"{issued}\", uri=\"/cwmp/isp1\", qop=auth, nc=00000001, cnonce=\"cn1\", response=\"{resp_issued}\""
        );
        assert!(verify_auth_header_with_nonce_check(
            &digest_issued,
            "isp1",
            "secret123",
            |n| store.is_valid_nonce(n)
        ));
        assert!(!verify_auth_header_with_nonce_check(
            &digest,
            "isp1",
            "secret123",
            |n| store.is_valid_nonce(n)
        ));
    }
}
