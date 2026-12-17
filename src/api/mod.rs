pub mod ai;
pub mod ai_chat;
pub mod auth;
pub mod cors;
pub mod devices;
pub mod presets;
pub mod profiles;
pub mod settings;
pub mod static_ui;

use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::cwmp::handler::cwmp_endpoint;
use crate::state::AppState;

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

pub async fn cwmp_fallback(
    method: Method,
    uri: Uri,
    state: State<AppState>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::POST && !uri.path().starts_with("/api/") {
        return cwmp_endpoint(state, peer, headers, body).await;
    }
    StatusCode::NOT_FOUND.into_response()
}

pub fn cwmp_only_router() -> Router<AppState> {
    Router::new()
        .route("/", post(cwmp_endpoint))
        .route("/cwmp", post(cwmp_endpoint))
        .route("/cwmp/", post(cwmp_endpoint))
        .route("/health", get(health))
        .fallback(cwmp_fallback)
}

fn attach_api_and_ui_routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/index.html", get(static_ui::serve_index))
        .route("/app.js", get(static_ui::serve_app_js))
        .route("/styles.css", get(static_ui::serve_styles_css))
        .route("/favicon.ico", get(static_ui::serve_favicon))
        .route("/health", get(health))
        .route("/api/v1/stats", get(devices::get_stats))
        .route(
            "/api/v1/settings",
            get(settings::get_settings)
                .put(settings::update_settings)
                .patch(settings::update_settings),
        )
        .route("/api/v1/devices", get(devices::list_devices))
        .route(
            "/api/v1/devices/{sn}",
            get(devices::get_device).delete(devices::delete_device),
        )
        .route("/api/v1/devices/{sn}/wifi", post(devices::set_wifi))
        .route("/api/v1/devices/{sn}/params", post(devices::set_params))
        .route("/api/v1/devices/{sn}/reboot", post(devices::reboot_device))
        .route("/api/v1/devices/{sn}/refresh", post(devices::refresh_device))
        .route("/api/v1/devices/{sn}/discover", post(devices::discover_device))
        .route("/api/v1/devices/{sn}/tasks", get(devices::list_device_tasks))
        .route(
            "/api/v1/tasks/{id}",
            get(devices::get_task).delete(devices::delete_task),
        )
        .route(
            "/api/v1/profiles",
            post(profiles::create_profile).get(profiles::list_profiles),
        )
        .route(
            "/api/v1/profiles/{id}",
            get(profiles::get_profile)
                .patch(profiles::update_profile)
                .put(profiles::update_profile)
                .delete(profiles::delete_profile),
        )
        .route(
            "/api/v1/presets",
            post(presets::create_preset).get(presets::list_presets),
        )
        .route(
            "/api/v1/presets/{id}",
            get(presets::get_preset)
                .patch(presets::update_preset)
                .put(presets::update_preset)
                .delete(presets::delete_preset),
        )
        .route(
            "/api/v1/presets/{id}/reset-runs",
            post(presets::reset_preset_runs),
        )
        .route("/api/v1/ai/models", get(ai::list_ai_models))
        .route("/api/v1/ai/suggest-profile", post(ai::suggest_profile))
        .route("/api/v1/ai/chat", post(ai_chat::ai_chat))
}

pub fn ui_api_router() -> Router<AppState> {
    let base = Router::new()
        .route("/", get(static_ui::serve_index))
        .route("/cwmp", post(cwmp_endpoint))
        .route("/cwmp/", post(cwmp_endpoint));
    attach_api_and_ui_routes(base)
}

pub fn router() -> Router<AppState> {
    let base = Router::new()
        .route("/", get(static_ui::serve_index).post(cwmp_endpoint))
        .route("/cwmp", post(cwmp_endpoint))
        .route("/cwmp/", post(cwmp_endpoint));
    attach_api_and_ui_routes(base).fallback(cwmp_fallback)
}
