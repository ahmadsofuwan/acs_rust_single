use axum::extract::State;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::auth::ApiAuth;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct SettingsResponse {
    pub cwmp_username: String,
    pub cwmp_auth_enabled: bool,
    pub cwmp_password_set: bool,
    pub conn_req_username: String,
    pub conn_req_password_set: bool,
    pub inform_interval: i32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSettingsRequest {
    pub cwmp_auth_enabled: Option<bool>,
    pub cwmp_username: Option<String>,
    pub cwmp_password: Option<String>,
    pub conn_req_username: Option<String>,
    pub conn_req_password: Option<String>,
    pub clear_conn_req_auth: Option<bool>,
    pub inform_interval: Option<i32>,
}

pub async fn get_settings(
    _auth: ApiAuth,
    State(state): State<AppState>,
) -> Result<Json<SettingsResponse>, AppError> {
    let s = state.settings.get();
    Ok(Json(SettingsResponse {
        cwmp_username: s.cwmp_username.clone(),
        cwmp_auth_enabled: s.auth_enabled(),
        cwmp_password_set: !s.cwmp_password.is_empty(),
        conn_req_username: s.conn_req_username.clone(),
        conn_req_password_set: !s.conn_req_password.is_empty(),
        inform_interval: s.inform_interval,
        updated_at: s.updated_at,
    }))
}

pub async fn update_settings(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Json(req): Json<UpdateSettingsRequest>,
) -> Result<Json<SettingsResponse>, AppError> {
    let current = state.settings.get();
    let interval = req.inform_interval.unwrap_or(current.inform_interval);
    if interval < 10 {
        return Err(AppError::BadRequest(
            "inform_interval minimal 10 detik".to_string(),
        ));
    }

    let auth_enabled = req.cwmp_auth_enabled.unwrap_or_else(|| current.auth_enabled());
    let (new_user, new_pass) = if !auth_enabled {
        (String::new(), String::new())
    } else {
        let user = req
            .cwmp_username
            .as_deref()
            .map(str::trim)
            .map(ToString::to_string)
            .unwrap_or_else(|| current.cwmp_username.clone());
        let pass = match req.cwmp_password.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => current.cwmp_password.clone(),
        };
        if user.is_empty() || pass.is_empty() {
            return Err(AppError::BadRequest(
                "cwmp_username dan cwmp_password wajib diisi jika autentikasi CWMP diaktifkan"
                    .to_string(),
            ));
        }
        (user, pass)
    };

    let (new_cr_user, new_cr_pass) = if req.clear_conn_req_auth == Some(true) {
        (String::new(), String::new())
    } else {
        let user = req
            .conn_req_username
            .as_deref()
            .map(str::trim)
            .map(ToString::to_string)
            .unwrap_or_else(|| current.conn_req_username.clone());
        let pass = match req.conn_req_password.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => current.conn_req_password.clone(),
        };
        (user, pass)
    };

    let updated = state
        .settings
        .update(
            &state.db,
            new_user,
            new_pass,
            new_cr_user,
            new_cr_pass,
            interval,
        )
        .await?;

    if updated.inform_interval != current.inform_interval {
        state
            .presets
            .invalidate_runs_for_placeholder("{inform_interval}");
    }
    if updated.conn_req_username != current.conn_req_username
        || updated.conn_req_password != current.conn_req_password
    {
        state.presets.invalidate_runs_for_placeholder("{conn_req_");
    }
    if updated.cwmp_username != current.cwmp_username
        || updated.cwmp_password != current.cwmp_password
    {
        state.presets.invalidate_runs_for_placeholder("{cwmp_");
    }

    Ok(Json(SettingsResponse {
        cwmp_username: updated.cwmp_username.clone(),
        cwmp_auth_enabled: updated.auth_enabled(),
        cwmp_password_set: !updated.cwmp_password.is_empty(),
        conn_req_username: updated.conn_req_username.clone(),
        conn_req_password_set: !updated.conn_req_password.is_empty(),
        inform_interval: updated.inform_interval,
        updated_at: updated.updated_at,
    }))
}
