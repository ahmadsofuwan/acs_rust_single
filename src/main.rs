mod api;
mod buffer;
mod config;
mod cwmp;
mod db;
mod error;
mod presets;
mod profiles;
mod settings;
mod state;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

use crate::api::ai::OpenRouterModelCache;
use crate::buffer::InformWriteBuffer;
use crate::config::Config;
use crate::cwmp::CwmpSessionStore;
use crate::presets::PresetStore;
use crate::profiles::ProfileStore;
use crate::settings::SettingsStore;
use crate::state::AppState;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("acs_rust=info,tower_http=info")),
        )
        .init();

    let cfg = Config::from_env().expect("Failed to load configuration");
    let pool = db::init_pool_with_max(&cfg.database_url, cfg.db_max_connections)
        .await
        .expect("Failed to connect to PostgreSQL");

    db::run_migrations(&pool)
        .await
        .expect("Failed to run database migrations");

    let settings = Arc::new(SettingsStore::new_from_config(&cfg));
    settings
        .load_or_init(&pool, &cfg)
        .await
        .expect("Failed to load ACS settings");

    let profiles = Arc::new(ProfileStore::new());
    profiles
        .load_from_db(&pool)
        .await
        .expect("Failed to load device profiles into memory");

    let presets = Arc::new(PresetStore::new());
    presets
        .load_from_db(&pool)
        .await
        .expect("Failed to load provisioning presets into memory");
    let _preset_reaper_handle = presets.clone().spawn_reaper();

    let buffer = Arc::new(InformWriteBuffer::new());
    let known_count = buffer
        .load_known_sns(&pool)
        .await
        .expect("Failed to preload known serial numbers");
    tracing::info!(known_devices = known_count, "Loaded known devices into RAM");

    let pending_sn_count = buffer
        .sync_pending_task_sns(&pool)
        .await
        .expect("Failed to preload pending task serial numbers");
    tracing::info!(
        pending_task_devices = pending_sn_count,
        "Loaded pending task index into RAM"
    );

    let _flush_handle = buffer
        .clone()
        .spawn_flush_task(pool.clone(), cfg.buffer_flush_interval_secs);

    let cwmp_sessions = Arc::new(CwmpSessionStore::new());
    let _reaper_handle = cwmp_sessions.clone().spawn_reaper();

    let sweeper_pool = pool.clone();
    let sweeper_settings = settings.clone();
    let sweeper_buffer = buffer.clone();
    let _sweeper_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let interval = sweeper_settings.get().inform_interval;
            match db::mark_offline_devices(&sweeper_pool, interval).await {
                Ok(n) if n > 0 => tracing::info!(count = n, "Marked stale devices OFFLINE"),
                Err(e) => tracing::error!(error = %e, "Failed to mark offline devices"),
                _ => {}
            }
            match db::timeout_stale_tasks(&sweeper_pool, 300).await {
                Ok(n) if n > 0 => tracing::info!(count = n, "Timed out stale IN_PROGRESS tasks"),
                Err(e) => tracing::error!(error = %e, "Failed to timeout stale tasks"),
                _ => {}
            }
            if let Err(e) = sweeper_buffer.sync_pending_task_sns(&sweeper_pool).await {
                tracing::error!(error = %e, "Failed to sync pending task index");
            }
        }
    });

    let _pruner_handle = if cfg.task_retention_days > 0 {
        let prune_pool = pool.clone();
        let retention_days = cfg.task_retention_days;
        Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let mut ticker = tokio::time::interval(Duration::from_secs(6 * 3600));
            loop {
                ticker.tick().await;
                let mut total_deleted: u64 = 0;
                for _ in 0..50 {
                    match db::prune_old_tasks(&prune_pool, retention_days, 1000).await {
                        Ok(n) => {
                            total_deleted += n;
                            if n < 1000 {
                                break;
                            }
                        }
                        Err(e) => {
                            tracing::error!(error = %e, "Failed to prune expired tasks");
                            break;
                        }
                    }
                }
                if total_deleted > 0 {
                    tracing::info!(
                        deleted = total_deleted,
                        retention_days,
                        "Pruned expired completed/failed tasks"
                    );
                }
            }
        }))
    } else {
        None
    };

    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.conn_req_timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("Failed to build reqwest client");

    let ai_http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .expect("Failed to build AI reqwest client");

    let state = AppState {
        db: pool.clone(),
        config: Arc::new(cfg.clone()),
        settings,
        buffer: buffer.clone(),
        cwmp_sessions,
        profiles,
        presets,
        http_client,
        ai_models_cache: Arc::new(OpenRouterModelCache::new()),
        ai_http_client,
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    let ui_addr_opt = cfg
        .ui_bind_addr
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != cfg.bind_addr.as_str())
        .map(ToString::to_string);

    if let Some(ui_addr) = ui_addr_opt {
        let cwmp_listener = bind_high_backlog(&cfg.bind_addr)
            .expect("Failed to bind CWMP TCP listener");
        let ui_listener = bind_high_backlog(&ui_addr)
            .expect("Failed to bind UI/API TCP listener");

        let cwmp_app = api::cwmp_only_router().with_state(state.clone());
        let ui_app = api::ui_api_router()
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                api::cors::cors_middleware,
            ))
            .with_state(state);

        tracing::info!(
            cwmp_addr = %cfg.bind_addr,
            ui_addr = %ui_addr,
            dashboard_dir = %cfg.dashboard_dir,
            "ACS Rust standalone dual-port server listening"
        );

        let mut rx1 = shutdown_rx.clone();
        let mut rx2 = shutdown_rx;
        let cwmp_srv = axum::serve(
            cwmp_listener,
            cwmp_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = rx1.changed().await;
        });
        let ui_srv = axum::serve(
            ui_listener,
            ui_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = rx2.changed().await;
        });

        tokio::try_join!(cwmp_srv, ui_srv).expect("Server error");
    } else {
        let app = api::router()
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                api::cors::cors_middleware,
            ))
            .with_state(state);

        let listener = bind_high_backlog(&cfg.bind_addr)
            .expect("Failed to bind TCP listener");
        tracing::info!(
            addr = %cfg.bind_addr,
            dashboard_dir = %cfg.dashboard_dir,
            "ACS Rust single-tenant server listening"
        );

        let mut rx = shutdown_rx;
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = rx.changed().await;
        })
        .await
        .expect("Server error");
    }

    if let Err(e) = buffer.flush(&pool).await {
        tracing::error!(error = %e, "Failed to flush write-buffer on shutdown");
    }
}

fn bind_high_backlog(addr_str: &str) -> Result<TcpListener, String> {
    let addr: SocketAddr = addr_str
        .parse()
        .map_err(|e| format!("Invalid socket address '{addr_str}': {e}"))?;
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()
    } else {
        TcpSocket::new_v6()
    }
    .map_err(|e| format!("TcpSocket error: {e}"))?;
    let _ = socket.set_reuseaddr(true);
    let _ = socket.set_nodelay(true);
    socket
        .bind(addr)
        .map_err(|e| format!("Failed to bind '{addr_str}': {e}"))?;
    socket
        .listen(4096)
        .map_err(|e| format!("Failed to listen on '{addr_str}': {e}"))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown signal received, flushing buffer and stopping server");
}
