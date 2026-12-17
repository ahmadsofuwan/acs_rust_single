use std::sync::Arc;

use sqlx::PgPool;

use crate::api::ai::OpenRouterModelCache;
use crate::buffer::InformWriteBuffer;
use crate::config::Config;
use crate::cwmp::CwmpSessionStore;
use crate::presets::PresetStore;
use crate::profiles::ProfileStore;
use crate::settings::SettingsStore;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub settings: Arc<SettingsStore>,
    pub buffer: Arc<InformWriteBuffer>,
    pub cwmp_sessions: Arc<CwmpSessionStore>,
    pub profiles: Arc<ProfileStore>,
    pub presets: Arc<PresetStore>,
    pub http_client: reqwest::Client,
    pub ai_models_cache: Arc<OpenRouterModelCache>,
    pub ai_http_client: reqwest::Client,
}
