use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::api::auth::ApiAuth;
use crate::error::AppError;
use crate::profiles::{DeviceProfile, DeviceProfileRow, ProfileParamMap};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateProfileRequest {
    pub name: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub priority: Option<i32>,
    pub data_model: Option<String>,
    pub param_map: Option<ProfileParamMap>,
    pub refresh_paths: Option<Vec<String>>,
    pub is_active: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    pub name: Option<String>,
    pub oui: Option<Option<String>>,
    pub manufacturer: Option<Option<String>>,
    pub product_class: Option<Option<String>>,
    pub priority: Option<i32>,
    pub data_model: Option<String>,
    pub param_map: Option<ProfileParamMap>,
    pub refresh_paths: Option<Vec<String>>,
    pub is_active: Option<bool>,
}

pub async fn list_profiles(
    _auth: ApiAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<DeviceProfile>>, AppError> {
    let rows = sqlx::query_as::<_, DeviceProfileRow>(
        "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                param_map, refresh_paths, is_active, created_at, updated_at
         FROM device_profiles
         ORDER BY priority DESC, id ASC",
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows.into_iter().map(DeviceProfile::from).collect()))
}

pub async fn get_profile(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<DeviceProfile>, AppError> {
    let row = sqlx::query_as::<_, DeviceProfileRow>(
        "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                param_map, refresh_paths, is_active, created_at, updated_at
         FROM device_profiles WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Profile {id} not found")))?;

    Ok(Json(DeviceProfile::from(row)))
}

pub async fn create_profile(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Json(req): Json<CreateProfileRequest>,
) -> Result<(StatusCode, Json<DeviceProfile>), AppError> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".to_string()));
    }

    let param_map_val = serde_json::to_value(req.param_map.unwrap_or_default())
        .map_err(|e| AppError::BadRequest(format!("Invalid param_map: {e}")))?;
    let refresh_paths_val = serde_json::to_value(req.refresh_paths.unwrap_or_default())
        .map_err(|e| AppError::BadRequest(format!("Invalid refresh_paths: {e}")))?;

    let row = sqlx::query_as::<_, DeviceProfileRow>(
        "INSERT INTO device_profiles (name, oui, manufacturer, product_class, priority, data_model, param_map, refresh_paths, is_active)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING id, name, oui, manufacturer, product_class, priority, data_model,
                   param_map, refresh_paths, is_active, created_at, updated_at",
    )
    .bind(req.name.trim())
    .bind(req.oui.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    .bind(req.manufacturer.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    .bind(req.product_class.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    .bind(req.priority.unwrap_or(100))
    .bind(req.data_model.unwrap_or_else(|| "TR-098".to_string()))
    .bind(param_map_val)
    .bind(refresh_paths_val)
    .bind(req.is_active.unwrap_or(true))
    .fetch_one(&state.db)
    .await?;

    state.profiles.load_from_db(&state.db).await?;
    state.presets.invalidate_all_learned_variants();
    Ok((StatusCode::CREATED, Json(DeviceProfile::from(row))))
}

pub async fn update_profile(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateProfileRequest>,
) -> Result<Json<DeviceProfile>, AppError> {
    let existing = sqlx::query_as::<_, DeviceProfileRow>(
        "SELECT id, name, oui, manufacturer, product_class, priority, data_model,
                param_map, refresh_paths, is_active, created_at, updated_at
         FROM device_profiles WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Profile {id} not found")))?;

    let new_name = req.name.unwrap_or(existing.name);
    let new_oui = match req.oui {
        Some(opt) => opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        None => existing.oui,
    };
    let new_mfg = match req.manufacturer {
        Some(opt) => opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        None => existing.manufacturer,
    };
    let new_pc = match req.product_class {
        Some(opt) => opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        None => existing.product_class,
    };
    let new_prio = req.priority.unwrap_or(existing.priority);
    let new_dm = req.data_model.unwrap_or(existing.data_model);
    let new_param_map = match req.param_map {
        Some(pm) => serde_json::to_value(pm)
            .map_err(|e| AppError::BadRequest(format!("Invalid param_map: {e}")))?,
        None => existing.param_map,
    };
    let new_refresh = match req.refresh_paths {
        Some(rp) => serde_json::to_value(rp)
            .map_err(|e| AppError::BadRequest(format!("Invalid refresh_paths: {e}")))?,
        None => existing.refresh_paths,
    };
    let new_active = req.is_active.unwrap_or(existing.is_active);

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
    .bind(new_param_map)
    .bind(new_refresh)
    .bind(new_active)
    .fetch_one(&state.db)
    .await?;

    state.profiles.load_from_db(&state.db).await?;
    state.presets.invalidate_all_learned_variants();
    Ok(Json(DeviceProfile::from(updated)))
}

pub async fn delete_profile(
    _auth: ApiAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let res = sqlx::query("DELETE FROM device_profiles WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("Profile {id} not found")));
    }
    state.profiles.load_from_db(&state.db).await?;
    state.presets.invalidate_all_learned_variants();
    Ok(StatusCode::NO_CONTENT)
}
