use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

pub fn resolve_allow_origin(configured: &str, request_origin: Option<&str>) -> Option<String> {
    let trimmed = configured.trim();
    if trimmed == "*" {
        return Some("*".to_string());
    }
    let req_origin = request_origin?.trim();
    for entry in trimmed.split(',') {
        if entry.trim().eq_ignore_ascii_case(req_origin) {
            return Some(req_origin.to_string());
        }
    }
    None
}

pub async fn cors_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let req_origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);

    let allow_origin = resolve_allow_origin(&state.config.cors_allow_origin, req_origin.as_deref());

    if req.method() == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        let headers = res.headers_mut();
        if let Some(ref origin) = allow_origin {
            if let Ok(val) = HeaderValue::from_str(origin) {
                headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
            }
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type, X-API-Key, X-Admin-Key"),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("86400"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        return res;
    }

    let mut res = next.run(req).await;
    if let Some(ref origin) = allow_origin {
        if let Ok(val) = HeaderValue::from_str(origin) {
            res.headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
            res.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Origin"));
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_wildcard_and_explicit_origins() {
        assert_eq!(
            resolve_allow_origin("*", Some("http://127.0.0.1:8080")),
            Some("*".to_string())
        );
        assert_eq!(
            resolve_allow_origin(
                "http://localhost:8080, http://127.0.0.1:8080",
                Some("http://127.0.0.1:8080")
            ),
            Some("http://127.0.0.1:8080".to_string())
        );
        assert_eq!(
            resolve_allow_origin("http://127.0.0.1:8080", Some("https://evil.example")),
            None
        );
    }
}
