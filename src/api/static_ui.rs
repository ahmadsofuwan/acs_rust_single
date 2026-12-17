use std::path::Path;

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

pub async fn serve_index(State(state): State<AppState>) -> Response {
    serve_file_from_dir(
        &state.config.dashboard_dir,
        "index.html",
        "text/html; charset=utf-8",
    )
    .await
}

pub async fn serve_app_js(State(state): State<AppState>) -> Response {
    serve_file_from_dir(
        &state.config.dashboard_dir,
        "app.js",
        "application/javascript; charset=utf-8",
    )
    .await
}

pub async fn serve_styles_css(State(state): State<AppState>) -> Response {
    serve_file_from_dir(
        &state.config.dashboard_dir,
        "styles.css",
        "text/css; charset=utf-8",
    )
    .await
}

pub async fn serve_favicon(State(state): State<AppState>) -> Response {
    let path = Path::new(&state.config.dashboard_dir).join("favicon.ico");
    match tokio::fs::read(&path).await {
        Ok(bytes) => build_static_response(bytes, "image/x-icon"),
        Err(_) => StatusCode::NO_CONTENT.into_response(),
    }
}

pub async fn serve_file_from_dir(dir: &str, filename: &str, content_type: &'static str) -> Response {
    let path = Path::new(dir).join(filename);
    match tokio::fs::read(&path).await {
        Ok(bytes) => build_static_response(bytes, content_type),
        Err(_) => (
            StatusCode::NOT_FOUND,
            format!("Dashboard file not found: {filename}"),
        )
            .into_response(),
    }
}

fn build_static_response(bytes: Vec<u8>, content_type: &'static str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("strict-origin-when-cross-origin"),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_dashboard_files_with_security_headers() {
        let resp = serve_file_from_dir("dashboard", "index.html", "text/html; charset=utf-8").await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            resp.headers().get(header::X_FRAME_OPTIONS).unwrap(),
            "DENY"
        );

        let js_resp = serve_file_from_dir(
            "dashboard",
            "app.js",
            "application/javascript; charset=utf-8",
        )
        .await;
        assert_eq!(js_resp.status(), StatusCode::OK);

        let css_resp = serve_file_from_dir("dashboard", "styles.css", "text/css; charset=utf-8").await;
        assert_eq!(css_resp.status(), StatusCode::OK);

        let missing = serve_file_from_dir("dashboard", "does-not-exist.txt", "text/plain").await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
