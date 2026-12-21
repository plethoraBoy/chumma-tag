//! API gateway: the single entry point for the mobile app (and any external
//! client). It routes by path prefix to the owning service, adds correlation
//! IDs, applies per-IP rate limits and normalizes transport failures.
//!
//! WebSocket upgrades (`/v1/chat/ws`) are tunnelled at the TCP level so the
//! gateway stays protocol-agnostic.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use uuid::Uuid;

pub const MAX_BODY_BYTES: usize = 12 * 1024 * 1024;

/// Headers that must never be forwarded between the gateway and upstreams.
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

#[derive(Clone)]
pub struct GatewayState {
    /// Longest-prefix-first `(path prefix, upstream base URL)`.
    pub routes: Arc<Vec<(String, String)>>,
    pub rate: RateLimiter,
    pub client: reqwest::Client,
    /// `host:port` of the chat service, used by the WebSocket tunnel.
    pub chat_ws: Option<String>,
}

impl GatewayState {
    pub fn new(routes: Vec<(String, String)>, chat_ws: Option<String>) -> Self {
        let mut routes = routes;
        routes.sort_by_key(|route| std::cmp::Reverse(route.0.len()));
        Self {
            routes: Arc::new(routes),
            rate: RateLimiter::new(240, Duration::from_secs(60)),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("http client"),
            chat_ws,
        }
    }

    fn upstream_for(&self, path: &str) -> Option<&str> {
        self.routes
            .iter()
            .find(|(prefix, _)| path == prefix || path.starts_with(&format!("{prefix}/")))
            .map(|(_, url)| url.as_str())
    }
}

// ---------------------------------------------------------------------------
// Rate limiting (per client IP, fixed window)
// ---------------------------------------------------------------------------

struct Window {
    started: Instant,
    count: u32,
}

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<IpAddr, Window>>>,
    limit: u32,
    window: Duration,
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            limit,
            window,
        }
    }

    pub fn check(&self, ip: IpAddr) -> bool {
        let mut map = self.inner.lock().expect("rate limiter poisoned");
        if map.len() > 10_000 {
            let window = self.window;
            map.retain(|_, entry| entry.started.elapsed() < window);
        }
        let now = Instant::now();
        let entry = map.entry(ip).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(entry.started) >= self.window {
            *entry = Window {
                started: now,
                count: 0,
            };
        }
        entry.count += 1;
        entry.count <= self.limit
    }
}

async fn rate_limit(
    State(state): State<GatewayState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    if path == "/healthz" || path == "/readyz" {
        return next.run(req).await;
    }
    if !state.rate.check(addr.ip()) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many requests. Try again in a minute.",
        );
    }
    next.run(req).await
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/v1/chat/ws", get(ws_tunnel))
        .fallback(proxy)
        .layer(middleware::from_fn_with_state(state.clone(), rate_limit))
        .with_state(state)
}

async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "status": "ok", "service": "api-gateway" })),
    )
}

/// Honest readiness: ask every configured upstream for `/healthz`.
async fn readyz(State(state): State<GatewayState>) -> Response {
    let client = state.client.clone();
    let mut upstreams: Vec<String> = state.routes.iter().map(|(_, url)| url.clone()).collect();
    upstreams.sort();
    upstreams.dedup();

    let mut checks = Vec::with_capacity(upstreams.len());
    for base in upstreams {
        let url = format!("{}/healthz", base.trim_end_matches('/'));
        let result = client.get(url).timeout(Duration::from_secs(2)).send().await;
        let (name, ok) = match result {
            Ok(resp) => (base, resp.status().is_success()),
            Err(_) => (base, false),
        };
        checks.push(json!({ "upstream": name, "ok": ok }));
    }
    let all_ok = checks.iter().all(|c| c["ok"] == true);
    let status = if all_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(json!({ "status": if all_ok { "ready" } else { "degraded" }, "upstreams": checks })),
    )
        .into_response()
}

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({ "error": { "code": code, "message": message } });
    (status, Json(body)).into_response()
}

// ---------------------------------------------------------------------------
// HTTP proxy
// ---------------------------------------------------------------------------

async fn proxy(State(state): State<GatewayState>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let Some(base) = state.upstream_for(&path).map(str::to_string) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", "No such endpoint.");
    };

    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 128)
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let (parts, body) = req.into_parts();
    let body = match axum::body::to_bytes(body, MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "Request body is too large.",
            );
        }
    };

    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| path.clone());
    let url = format!("{}{}", base.trim_end_matches('/'), path_and_query);

    let method = match reqwest::Method::from_bytes(parts.method.as_str().as_bytes()) {
        Ok(method) => method,
        Err(_) => return error_response(StatusCode::BAD_REQUEST, "bad_request", "Bad method."),
    };
    let mut upstream = state
        .client
        .request(method, url)
        .header("x-request-id", &request_id);
    for (name, value) in parts.headers.iter() {
        if HOP_BY_HOP.contains(&name.as_str())
            || name == "x-request-id"
            || name == "x-internal-token"
        {
            continue;
        }
        upstream = upstream.header(name, value);
    }
    if !body.is_empty() {
        upstream = upstream.body(body);
    }

    match upstream.send().await {
        Ok(resp) => {
            let status =
                StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let headers = resp.headers().clone();
            let bytes = match resp.bytes().await {
                Ok(bytes) => bytes,
                Err(err) => {
                    tracing::warn!(error = %err, %request_id, "upstream body read failed");
                    return error_response(
                        StatusCode::BAD_GATEWAY,
                        "bad_gateway",
                        "Upstream returned an unreadable response.",
                    );
                }
            };
            let mut response = Response::new(Body::from(bytes));
            *response.status_mut() = status;
            let out = response.headers_mut();
            for (name, value) in headers.iter() {
                if HOP_BY_HOP.contains(&name.as_str()) {
                    continue;
                }
                out.append(name, value.clone());
            }
            if let Ok(value) = HeaderValue::from_str(&request_id) {
                out.insert(HeaderName::from_static("x-request-id"), value);
            }
            response
        }
        Err(err) => {
            tracing::warn!(error = %err, %request_id, upstream = %base, "upstream unreachable");
            error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "That service is temporarily unavailable.",
            )
        }
    }
}

// ---------------------------------------------------------------------------
// WebSocket tunnel
// ---------------------------------------------------------------------------

/// Relay a WebSocket upgrade to the chat service at the TCP level.
async fn ws_tunnel(State(state): State<GatewayState>, req: Request) -> Response {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let Some(target) = state.chat_ws.clone() else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Chat is not configured.",
        );
    };
    let (mut parts, _body) = req.into_parts();
    let Some(upgrade) = parts.extensions.remove::<hyper::upgrade::OnUpgrade>() else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Expected a WebSocket upgrade request.",
        );
    };
    let path = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/v1/chat/ws".to_string());

    let mut tcp = match tokio::net::TcpStream::connect(&target).await {
        Ok(tcp) => tcp,
        Err(err) => {
            tracing::warn!(error = %err, %target, "chat ws upstream unreachable");
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "Chat is temporarily unavailable.",
            );
        }
    };

    let mut request = format!(
        "GET {path} HTTP/1.1\r\nHost: {target}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n"
    );
    for name in [
        "sec-websocket-key",
        "sec-websocket-version",
        "sec-websocket-protocol",
        "sec-websocket-extensions",
        "origin",
        "authorization",
        "user-agent",
        "cookie",
    ] {
        if let Some(value) = parts.headers.get(name).and_then(|v| v.to_str().ok()) {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    request.push_str("\r\n");
    if let Err(err) = tcp.write_all(request.as_bytes()).await {
        tracing::warn!(error = %err, "chat ws request write failed");
        return error_response(
            StatusCode::BAD_GATEWAY,
            "bad_gateway",
            "Chat upgrade failed.",
        );
    }

    // Read the upstream response head (status line + headers).
    let mut buf = Vec::new();
    let head_end = loop {
        let mut chunk = [0u8; 4096];
        match tcp.read(&mut chunk).await {
            Ok(0) => break None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err) => {
                tracing::warn!(error = %err, "chat ws response read failed");
                break None;
            }
        }
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break Some(pos + 4);
        }
        if buf.len() > 64 * 1024 {
            break None;
        }
    };
    let Some(head_end) = head_end else {
        return error_response(
            StatusCode::BAD_GATEWAY,
            "bad_gateway",
            "Chat upgrade failed.",
        );
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let leftover = buf[head_end..].to_vec();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    if !status_line.contains(" 101") {
        tracing::warn!(%status_line, "chat ws upstream did not switch protocols");
        return error_response(
            StatusCode::BAD_GATEWAY,
            "bad_gateway",
            "Chat upgrade failed.",
        );
    }

    let mut response = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "sec-websocket-accept" | "sec-websocket-protocol" | "sec-websocket-extensions"
        ) {
            response = response.header(name, value.trim());
        }
    }
    response = response.header(header::CONNECTION, "Upgrade");
    response = response.header(header::UPGRADE, "websocket");
    let response = response.body(Body::empty()).unwrap_or_else(|_| {
        error_response(
            StatusCode::BAD_GATEWAY,
            "bad_gateway",
            "Chat upgrade failed.",
        )
    });

    tokio::spawn(async move {
        match upgrade.await {
            Ok(upgraded) => {
                let mut upgraded = hyper_util::rt::tokio::WithTokioIo::new(upgraded);
                if !leftover.is_empty() {
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut upgraded, &leftover).await;
                }
                if let Err(err) = tokio::io::copy_bidirectional(&mut upgraded, &mut tcp).await {
                    tracing::debug!(error = %err, "ws tunnel closed with error");
                }
            }
            Err(err) => tracing::debug!(error = %err, "client ws upgrade failed"),
        }
    });
    response
}

/// `http://host:port` -> `host:port` for the TCP tunnel.
pub fn ws_target(service_url: &str) -> String {
    service_url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_string()
}

/// Read the service URLs from the environment into a prefix routing table.
pub fn routes_from_env() -> Vec<(String, String)> {
    let var = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    let mut routes = Vec::new();
    let mut add = |prefix: &str, key: &str| {
        if let Some(url) = var(key) {
            routes.push((prefix.to_string(), url));
        }
    };
    add("/v1/auth", "IDENTITY_SERVICE_URL");
    add("/v1/identity", "IDENTITY_SERVICE_URL");
    add("/v1/profile", "PROFILE_SERVICE_URL");
    add("/v1/profiles", "PROFILE_SERVICE_URL");
    add("/v1/interests", "PROFILE_SERVICE_URL");
    add("/v1/social", "PROFILE_SERVICE_URL");
    add("/media/avatars", "PROFILE_SERVICE_URL");
    add("/v1/discovery", "DISCOVERY_SERVICE_URL");
    add("/v1/matching", "MATCHING_SERVICE_URL");
    add("/v1/chat", "CHAT_SERVICE_URL");
    add("/media/chat", "CHAT_SERVICE_URL");
    add("/v1/safety", "TRUST_SAFETY_SERVICE_URL");
    add("/v1/notifications", "NOTIFICATION_SERVICE_URL");
    add("/v1/admin", "ADMIN_SERVICE_URL");
    add("/admin", "ADMIN_SERVICE_URL");
    routes
}

/// Build the gateway state from the environment.
pub fn state_from_env() -> GatewayState {
    let chat_ws = std::env::var("CHAT_SERVICE_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|url| ws_target(&url));
    GatewayState::new(routes_from_env(), chat_ws)
}
