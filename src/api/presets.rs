use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::auth::ApiAuth;
use crate::error::AppError;
use crate::presets::{
    normalize_and_validate_events, validate_actions, PresetAction, PresetMatchFilter,
    ProvisioningPreset, ProvisioningPresetRow, ProvisioningPresetWithStats,
};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreatePresetRequest {
    pub name: String,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub is_active: Option<bool>,
    pub events: Vec<String>,
    pub match_filter: Option<PresetMatchFilter>,
    pub cooldown_secs: Option<i32>,
    pub force_on_bootstrap: Option<bool>,
    pub actions: Vec<PresetAction>,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePresetRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub is_active: Option<bool>,
    pub events: Option<Vec<String>>,
    pub match_filter: Option<PresetMatchFilter>,
    pub cooldown_secs: Option<i32>,
    pub force_on_bootstrap: Option<bool>,
    pub actions: Option<Vec<PresetAction>>,
}

pub async fn list_presets(
    _auth: ApiAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<ProvisioningPresetWithStats>>, AppError> {
    let rows = sqlx::query_as::<_, ProvisioningPresetRow>(
        "SELECT id, name, description, priority, is_active, events, match_filter,
                cooldown_secs, force_on_bootstrap, actions, created_at, updated_at
         FROM provisioning_presets
         ORDER BY priority DESC, id ASC",
    )
    .fetch_all(&state.db)
    .await?;

    let out = rows
        .into_iter()
        .map(|r| {
            let preset = ProvisioningPreset::from(r);
            let stats = state.presets.stats_for(preset.id);
            ProvisioningPresetWithStats { preset, stats }
        })
        .collect();
    Ok(Json(out))
}

pub async fn get_preset(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<ProvisioningPresetWithStats>, AppError> {
    let row = sqlx::query_as::<_, ProvisioningPresetRow>(
        "SELECT id, name, description, priority, is_active, events, match_filter,
                cooldown_secs, force_on_bootstrap, actions, created_at, updated_at
         FROM provisioning_presets WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Preset {id} not found")))?;

    let preset = ProvisioningPreset::from(row);
    let stats = state.presets.stats_for(preset.id);
    Ok(Json(ProvisioningPresetWithStats { preset, stats }))
}

pub async fn create_preset(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Json(req): Json<CreatePresetRequest>,
) -> Result<(StatusCode, Json<ProvisioningPresetWithStats>), AppError> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".to_string()));
    }
    let events = normalize_and_validate_events(&req.events).map_err(AppError::BadRequest)?;
    validate_actions(&req.actions).map_err(AppError::BadRequest)?;

    let events_val = serde_json::to_value(&events)
        .map_err(|e| AppError::BadRequest(format!("Invalid events: {e}")))?;
    let filter_val = serde_json::to_value(req.match_filter.unwrap_or_default())
        .map_err(|e| AppError::BadRequest(format!("Invalid match_filter: {e}")))?;
    let actions_val = serde_json::to_value(&req.actions)
        .map_err(|e| AppError::BadRequest(format!("Invalid actions: {e}")))?;

    let row = sqlx::query_as::<_, ProvisioningPresetRow>(
        "INSERT INTO provisioning_presets (
            name, description, priority, is_active, events, match_filter,
            cooldown_secs, force_on_bootstrap, actions
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING id, name, description, priority, is_active, events, match_filter,
                   cooldown_secs, force_on_bootstrap, actions, created_at, updated_at",
    )
    .bind(req.name.trim())
    .bind(req.description.unwrap_or_default().trim().to_string())
    .bind(req.priority.unwrap_or(100))
    .bind(req.is_active.unwrap_or(true))
    .bind(events_val)
    .bind(filter_val)
    .bind(req.cooldown_secs.unwrap_or(0))
    .bind(req.force_on_bootstrap.unwrap_or(true))
    .bind(actions_val)
    .fetch_one(&state.db)
    .await?;

    state.presets.load_from_db(&state.db).await?;
    let preset = ProvisioningPreset::from(row);
    let stats = state.presets.stats_for(preset.id);
    Ok((
        StatusCode::CREATED,
        Json(ProvisioningPresetWithStats { preset, stats }),
    ))
}

pub async fn update_preset(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdatePresetRequest>,
) -> Result<Json<ProvisioningPresetWithStats>, AppError> {
    let existing = sqlx::query_as::<_, ProvisioningPresetRow>(
        "SELECT id, name, description, priority, is_active, events, match_filter,
                cooldown_secs, force_on_bootstrap, actions, created_at, updated_at
         FROM provisioning_presets WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Preset {id} not found")))?;

    let new_name = match req.name {
        Some(n) => {
            if n.trim().is_empty() {
                return Err(AppError::BadRequest("name cannot be empty".to_string()));
            }
            n.trim().to_string()
        }
        None => existing.name,
    };
    let new_desc = req
        .description
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.description);
    let new_prio = req.priority.unwrap_or(existing.priority);
    let new_active = req.is_active.unwrap_or(existing.is_active);
    let new_events = match req.events {
        Some(ev) => {
            let norm = normalize_and_validate_events(&ev).map_err(AppError::BadRequest)?;
            serde_json::to_value(norm)
                .map_err(|e| AppError::BadRequest(format!("Invalid events: {e}")))?
        }
        None => existing.events,
    };
    let new_filter = match req.match_filter {
        Some(f) => serde_json::to_value(f)
            .map_err(|e| AppError::BadRequest(format!("Invalid match_filter: {e}")))?,
        None => existing.match_filter,
    };
    let new_cooldown = req.cooldown_secs.unwrap_or(existing.cooldown_secs);
    let new_force = req.force_on_bootstrap.unwrap_or(existing.force_on_bootstrap);
    let new_actions = match req.actions {
        Some(act) => {
            validate_actions(&act).map_err(AppError::BadRequest)?;
            serde_json::to_value(act)
                .map_err(|e| AppError::BadRequest(format!("Invalid actions: {e}")))?
        }
        None => existing.actions,
    };

    let updated = sqlx::query_as::<_, ProvisioningPresetRow>(
        "UPDATE provisioning_presets
         SET name = $2, description = $3, priority = $4, is_active = $5, events = $6,
             match_filter = $7, cooldown_secs = $8, force_on_bootstrap = $9, actions = $10,
             updated_at = NOW()
         WHERE id = $1
         RETURNING id, name, description, priority, is_active, events, match_filter,
                   cooldown_secs, force_on_bootstrap, actions, created_at, updated_at",
    )
    .bind(id)
    .bind(new_name)
    .bind(new_desc)
    .bind(new_prio)
    .bind(new_active)
    .bind(new_events)
    .bind(new_filter)
    .bind(new_cooldown)
    .bind(new_force)
    .bind(new_actions)
    .fetch_one(&state.db)
    .await?;

    state.presets.load_from_db(&state.db).await?;
    state.presets.invalidate_preset_runs(id);

    let preset = ProvisioningPreset::from(updated);
    let stats = state.presets.stats_for(preset.id);
    Ok(Json(ProvisioningPresetWithStats { preset, stats }))
}

pub async fn delete_preset(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let res = sqlx::query("DELETE FROM provisioning_presets WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("Preset {id} not found")));
    }
    state.presets.load_from_db(&state.db).await?;
    state.presets.invalidate_preset_runs(id);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reset_preset_runs(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM provisioning_presets WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("Preset {id} not found")));
    }
    state.presets.invalidate_preset_runs(id);
    Ok(Json(json!({ "id": id, "reset": true })))
}
