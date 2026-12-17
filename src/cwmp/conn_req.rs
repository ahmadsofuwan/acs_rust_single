use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use url::Url;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ConnectionRequestParams {
    pub url: String,
    pub username: String,
    pub password: String,
    pub timeout: Duration,
    pub allow_loopback: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnReqError {
    #[error("Invalid connection request URL: {0}")]
    InvalidUrl(String),
    #[error("Blocked connection request target: {0}")]
    BlockedTarget(String),
    #[error("Network/IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("DNS resolution failed for {0}")]
    Dns(String),
    #[error("Unexpected HTTP response: {0}")]
    Protocol(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub qop: Option<String>,
    pub opaque: Option<String>,
    pub algorithm: String,
}

pub fn parse_digest_challenge(header_val: &str) -> Option<DigestChallenge> {
    let trimmed = header_val.trim();
    let rest = trimmed
        .strip_prefix("Digest ")
        .or_else(|| trimmed.strip_prefix("digest "))?;

    let params = parse_auth_kv(rest);
    Some(DigestChallenge {
        realm: params.get("realm")?.clone(),
        nonce: params.get("nonce")?.clone(),
        qop: params.get("qop").cloned(),
        opaque: params.get("opaque").cloned(),
        algorithm: params
            .get("algorithm")
            .cloned()
            .unwrap_or_else(|| "MD5".to_string()),
    })
}

pub fn parse_auth_kv(input: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut rest = input.trim();

    while !rest.is_empty() {
        let Some(eq_idx) = rest.find('=') else {
            break;
        };
        let key = rest[..eq_idx].trim().to_ascii_lowercase();
        let after_eq = rest[eq_idx + 1..].trim_start();

        let (val, next) = if let Some(quoted) = after_eq.strip_prefix('"') {
            if let Some(end_q) = quoted.find('"') {
                let v = &quoted[..end_q];
                let rem = quoted[end_q + 1..].trim_start();
                let rem = rem.strip_prefix(',').unwrap_or(rem).trim_start();
                (v.to_string(), rem)
            } else {
                (quoted.to_string(), "")
            }
        } else if let Some(comma_idx) = after_eq.find(',') {
            let v = after_eq[..comma_idx].trim();
            let rem = after_eq[comma_idx + 1..].trim_start();
            (v.to_string(), rem)
        } else {
            (after_eq.trim().to_string(), "")
        };

        map.insert(key, val);
        rest = next;
    }

    map
}

pub fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}

pub fn build_digest_authorization(
    challenge: &DigestChallenge,
    username: &str,
    password: &str,
    method: &str,
    uri: &str,
    nc: &str,
    cnonce: &str,
) -> String {
    let ha1_base = md5_hex(&format!("{}:{}:{}", username, challenge.realm, password));
    let ha1 = if challenge.algorithm.eq_ignore_ascii_case("MD5-sess") {
        md5_hex(&format!("{}:{}:{}", ha1_base, challenge.nonce, cnonce))
    } else {
        ha1_base
    };

    let ha2 = md5_hex(&format!("{}:{}", method, uri));

    let qop_selected = challenge.qop.as_deref().and_then(|q| {
        q.split(',')
            .map(str::trim)
            .find(|t| t.eq_ignore_ascii_case("auth"))
    });

    let response = if let Some(qop) = qop_selected {
        md5_hex(&format!(
            "{}:{}:{}:{}:{}:{}",
            ha1, challenge.nonce, nc, cnonce, qop, ha2
        ))
    } else {
        md5_hex(&format!("{}:{}:{}", ha1, challenge.nonce, ha2))
    };

    let mut header = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{}\", algorithm={}",
        username, challenge.realm, challenge.nonce, uri, response, challenge.algorithm
    );

    if let Some(qop) = qop_selected {
        header.push_str(&format!(", qop={}, nc={}, cnonce=\"{}\"", qop, nc, cnonce));
    }
    if let Some(opaque) = &challenge.opaque {
        header.push_str(&format!(", opaque=\"{}\"", opaque));
    }

    header
}

pub fn build_basic_authorization(username: &str, password: &str) -> String {
    format!("Basic {}", BASE64.encode(format!("{username}:{password}")))
}

pub fn validate_target_ip(ip: IpAddr, allow_loopback: bool) -> Result<(), ConnReqError> {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return validate_target_ip(IpAddr::V4(v4), allow_loopback);
            }
            if v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xffc0) == 0xfe80
            {
                return Err(ConnReqError::BlockedTarget(ip.to_string()));
            }
            if v6.is_loopback() && !allow_loopback {
                return Err(ConnReqError::BlockedTarget(ip.to_string()));
            }
            Ok(())
        }
        IpAddr::V4(v4) => {
            if v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_link_local()
            {
                return Err(ConnReqError::BlockedTarget(ip.to_string()));
            }
            if v4.is_loopback() && !allow_loopback {
                return Err(ConnReqError::BlockedTarget(ip.to_string()));
            }
            Ok(())
        }
    }
}

async fn resolve_and_validate_addr(
    parsed: &Url,
    allow_loopback: bool,
) -> Result<SocketAddr, ConnReqError> {
    let host = parsed
        .host_str()
        .ok_or_else(|| ConnReqError::InvalidUrl("Missing host".to_string()))?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let clean_host = host.trim_start_matches('[').trim_end_matches(']');

    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        validate_target_ip(ip, allow_loopback)?;
        return Ok(SocketAddr::new(ip, port));
    }

    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((clean_host, port))
        .await
        .map_err(|_| ConnReqError::Dns(host.to_string()))?
        .collect();
    if addrs.is_empty() {
        return Err(ConnReqError::Dns(host.to_string()));
    }
    for addr in &addrs {
        validate_target_ip(addr.ip(), allow_loopback)?;
    }
    Ok(addrs[0])
}

pub async fn trigger_connection_request(
    client: &reqwest::Client,
    params: &ConnectionRequestParams,
) -> Result<u16, ConnReqError> {
    let parsed = Url::parse(&params.url)
        .map_err(|e| ConnReqError::InvalidUrl(format!("{}: {e}", params.url)))?;

    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ConnReqError::InvalidUrl(format!(
            "Unsupported scheme: {}",
            parsed.scheme()
        )));
    }

    let _addr = resolve_and_validate_addr(&parsed, params.allow_loopback).await?;

    send_via_reqwest(client, &parsed, params).await
}

async fn send_via_reqwest(
    client: &reqwest::Client,
    parsed: &Url,
    params: &ConnectionRequestParams,
) -> Result<u16, ConnReqError> {
    let resp = client
        .get(parsed.as_str())
        .timeout(params.timeout)
        .send()
        .await?;

    if resp.status() != reqwest::StatusCode::UNAUTHORIZED {
        return Ok(resp.status().as_u16());
    }

    let Some(www_auth) = resp
        .headers()
        .get(reqwest::header::WWW_AUTHENTICATE)
        .and_then(|v| v.to_str().ok())
    else {
        return Ok(401);
    };

    let auth_header = build_auth_response_header(www_auth, parsed, params)?;
    let retry = client
        .get(parsed.as_str())
        .header(reqwest::header::AUTHORIZATION, auth_header)
        .timeout(params.timeout)
        .send()
        .await?;

    Ok(retry.status().as_u16())
}

fn build_auth_response_header(
    www_auth: &str,
    parsed: &Url,
    params: &ConnectionRequestParams,
) -> Result<String, ConnReqError> {
    if let Some(challenge) = parse_digest_challenge(www_auth) {
        let cnonce = Uuid::new_v4().simple().to_string()[..16].to_string();
        Ok(build_digest_authorization(
            &challenge,
            &params.username,
            &params.password,
            "GET",
            &request_uri(parsed),
            "00000001",
            &cnonce,
        ))
    } else if www_auth.trim().to_ascii_lowercase().starts_with("basic") {
        Ok(build_basic_authorization(&params.username, &params.password))
    } else {
        Err(ConnReqError::Protocol(format!(
            "Unsupported WWW-Authenticate scheme: {www_auth}"
        )))
    }
}

fn request_uri(parsed: &Url) -> String {
    match parsed.query() {
        Some(q) => format!("{}?{}", parsed.path(), q),
        None => parsed.path().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn digest_auth_rfc2617_computation() {
        let hdr = r#"Digest realm="ACS", qop="auth", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;
        let ch = parse_digest_challenge(hdr).expect("should parse Digest challenge");
        assert_eq!(ch.realm, "ACS");
        assert_eq!(ch.qop.as_deref(), Some("auth"));

        let auth = build_digest_authorization(&ch, "admin", "secret", "GET", "/cr", "00000001", "0a4f113b");
        assert!(auth.contains("username=\"admin\""));
        assert!(auth.contains("qop=auth"));
        assert!(auth.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""));
    }

    async fn spawn_mock_cpe() -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                if req.contains("authorization: digest") {
                    sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await
                        .unwrap();
                } else {
                    sock.write_all(
                        b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"CPE\", qop=\"auth\", nonce=\"abc123\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await
                    .unwrap();
                }
            }
        });
        (addr, handle)
    }

    #[test]
    fn ssrf_guard_blocks_metadata_and_loopback() {
        assert!(matches!(
            validate_target_ip("169.254.169.254".parse().unwrap(), false),
            Err(ConnReqError::BlockedTarget(_))
        ));
        assert!(matches!(
            validate_target_ip("::ffff:169.254.169.254".parse().unwrap(), false),
            Err(ConnReqError::BlockedTarget(_))
        ));
        assert!(matches!(
            validate_target_ip("0.0.0.0".parse().unwrap(), false),
            Err(ConnReqError::BlockedTarget(_))
        ));
        assert!(matches!(
            validate_target_ip("fe80::1".parse().unwrap(), false),
            Err(ConnReqError::BlockedTarget(_))
        ));
        assert!(matches!(
            validate_target_ip("127.0.0.1".parse().unwrap(), false),
            Err(ConnReqError::BlockedTarget(_))
        ));

        assert!(validate_target_ip("127.0.0.1".parse().unwrap(), true).is_ok());
        assert!(validate_target_ip("10.10.1.50".parse().unwrap(), false).is_ok());
        assert!(validate_target_ip("192.168.1.1".parse().unwrap(), false).is_ok());
        assert!(validate_target_ip("100.64.1.2".parse().unwrap(), false).is_ok());
    }

    #[tokio::test]
    async fn triggers_conn_req_via_reqwest() {
        let (addr1, h1) = spawn_mock_cpe().await;
        let client = reqwest::Client::new();
        let status1 = trigger_connection_request(
            &client,
            &ConnectionRequestParams {
                url: format!("http://{addr1}/cr"),
                username: "cpe".to_string(),
                password: "pass".to_string(),
                timeout: Duration::from_secs(3),
                allow_loopback: true,
            },
        )
        .await
        .expect("reqwest path should succeed");
        assert_eq!(status1, 200);
        let _ = h1.await;
    }
}
