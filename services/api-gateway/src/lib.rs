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
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use redis::aio::MultiplexedConnection;
use serde_json::json;
use uuid::Uuid;

/// Hard ceiling for a proxied request body. The largest legitimate payload is
/// a 10 MB moderation-evidence upload, which is base64-encoded in JSON
/// (~13.4 MB); services apply their own, tighter per-route limits below this.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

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

/// Headers that describe the client's network origin. A client must never be
/// able to set them: the gateway strips them and writes its own `x-client-ip`.
const FORWARDING_HEADERS: &[&str] = &["x-client-ip", "x-forwarded-for", "x-real-ip", "forwarded"];

/// A single CIDR block (IPv4 or IPv6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cidr {
    base: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn parse(raw: &str) -> Option<Self> {
        let (addr, prefix) = raw.trim().split_once('/')?;
        let base: IpAddr = addr.trim().parse().ok()?;
        let prefix: u8 = prefix.trim().parse().ok()?;
        let max = if base.is_ipv4() { 32 } else { 128 };
        (prefix <= max).then_some(Self { base, prefix })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.base, ip) {
            (IpAddr::V4(base), IpAddr::V4(ip)) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                u32::from(base) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(base), IpAddr::V6(ip)) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix))
                    .unwrap_or(0);
                u128::from(base) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

/// Which reverse proxies may influence the client address. Empty (the
/// default) trusts nobody: the direct peer address is always used.
#[derive(Clone, Debug, Default)]
pub struct ProxyTrust {
    trusted: Vec<Cidr>,
}

impl ProxyTrust {
    pub fn parse(list: &str) -> Result<Self, String> {
        let mut trusted = Vec::new();
        for entry in list.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            trusted.push(Cidr::parse(entry).ok_or_else(|| format!("invalid CIDR {entry:?}"))?);
        }
        Ok(Self { trusted })
    }

    pub fn from_env() -> Self {
        match std::env::var("TRUSTED_PROXY_CIDRS") {
            Ok(raw) if !raw.trim().is_empty() => Self::parse(&raw).unwrap_or_else(|err| {
                tracing::warn!(
                    error = %err,
                    "invalid TRUSTED_PROXY_CIDRS; trusting no proxy"
                );
                Self::default()
            }),
            _ => Self::default(),
        }
    }

    pub fn is_trusted(&self, ip: IpAddr) -> bool {
        self.trusted.iter().any(|cidr| cidr.contains(ip))
    }

    /// The real client address: the direct peer unless it is a trusted proxy,
    /// in which case the rightmost untrusted hop of `X-Forwarded-For` is used.
    /// A malformed chain falls back to the last address that parsed (or the
    /// peer), never to a client-supplied value further left.
    pub fn client_ip(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        if !self.is_trusted(peer) {
            return peer;
        }
        let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) else {
            return peer;
        };
        let mut current = peer;
        for hop in xff.split(',').rev() {
            let Ok(ip) = hop.trim().parse::<IpAddr>() else {
                return current;
            };
            current = ip;
            if !self.is_trusted(ip) {
                return ip;
            }
        }
        current
    }
}

/// Endpoint-specific limits, matched by longest path prefix and keyed by the
/// trusted client address. Every request is also checked against the general
/// limiter.
#[derive(Clone)]
pub struct RatePolicies {
    entries: Vec<(String, RateLimiter)>,
}

impl RatePolicies {
    pub fn new(entries: Vec<(String, RateLimiter)>) -> Self {
        let mut entries = entries;
        entries.sort_by_key(|(prefix, _)| std::cmp::Reverse(prefix.len()));
        Self { entries }
    }

    pub fn production_defaults() -> Self {
        let per_minute = |limit: u32| RateLimiter::new(limit, Duration::from_secs(60));
        Self::new(vec![
            // OTP is the most abuse-sensitive endpoint.
            ("/v1/auth/otp".into(), per_minute(6)),
            ("/v1/auth/refresh".into(), per_minute(30)),
            ("/v1/auth".into(), per_minute(60)),
            ("/v1/chat/ws".into(), per_minute(10)),
            ("/v1/chat".into(), per_minute(120)),
            ("/v1/discovery".into(), per_minute(120)),
            ("/v1/matching".into(), per_minute(120)),
            ("/v1/safety".into(), per_minute(60)),
            ("/admin".into(), per_minute(60)),
        ])
    }

    pub async fn check(&self, path: &str, ip: IpAddr) -> bool {
        match self
            .entries
            .iter()
            .find(|(prefix, _)| path == prefix || path.starts_with(&format!("{prefix}/")))
        {
            Some((_, limiter)) => limiter.check(ip).await,
            None => true,
        }
    }

    /// Count every policy through one shared store, namespaced per policy.
    pub fn with_shared(mut self, limiter: &RedisLimiter) -> Self {
        self.entries = self
            .entries
            .into_iter()
            .map(|(prefix, rate)| {
                let rate = rate.shared(limiter, format!("rl:{prefix}"));
                (prefix, rate)
            })
            .collect();
        self
    }
}

#[derive(Clone)]
pub struct GatewayState {
    /// Longest-prefix-first `(path prefix, upstream base URL)`.
    pub routes: Arc<Vec<(String, String)>>,
    pub rate: RateLimiter,
    pub limits: RatePolicies,
    pub proxy: ProxyTrust,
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
            limits: RatePolicies::production_defaults(),
            proxy: ProxyTrust::default(),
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

    /// Switch every limiter to a shared store, for multi-instance deployments.
    pub fn with_shared_rate_store(mut self, limiter: &RedisLimiter) -> Self {
        self.rate = self.rate.shared(limiter, "rl:global");
        self.limits = self.limits.with_shared(limiter);
        self
    }
}

// ---------------------------------------------------------------------------
// Rate limiting (per client IP, fixed window)
// ---------------------------------------------------------------------------

struct Window {
    started: Instant,
    count: u64,
}

/// This instance's fallback counters, and the whole limiter without Redis.
#[derive(Default)]
pub struct MemoryLimiter {
    windows: Mutex<HashMap<String, Window>>,
}

impl MemoryLimiter {
    pub fn hit(&self, key: &str, window: Duration) -> u64 {
        let mut map = self.windows.lock().expect("rate limiter poisoned");
        if map.len() > 10_000 {
            map.retain(|_, entry| entry.started.elapsed() < window);
        }
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(entry.started) >= window {
            *entry = Window {
                started: now,
                count: 0,
            };
        }
        entry.count += 1;
        entry.count
    }
}

/// INCR and EXPIRE in one atomic step, so a counter can never outlive its
/// window (a crash between the two commands would otherwise leave a
/// permanent counter behind).
const HIT_SCRIPT: &str = r#"
local count = redis.call('INCR', KEYS[1])
if count == 1 then
  redis.call('EXPIRE', KEYS[1], ARGV[1])
end
return count
"#;

/// Counters shared by every gateway instance, so limits hold behind a load
/// balancer instead of multiplying by the number of processes.
#[derive(Clone)]
pub struct RedisLimiter {
    conn: MultiplexedConnection,
}

impl RedisLimiter {
    pub async fn connect(url: &str) -> Result<Self, String> {
        let client = redis::Client::open(url).map_err(|err| err.to_string())?;
        let conn = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|err| err.to_string())?;
        Ok(Self { conn })
    }

    async fn hit(&self, key: &str, window: Duration) -> Result<u64, String> {
        let mut conn = self.conn.clone();
        redis::Script::new(HIT_SCRIPT)
            .key(key)
            .arg(window.as_secs().max(1))
            .invoke_async(&mut conn)
            .await
            .map_err(|err| err.to_string())
    }

    /// Round-trip to the shared store, for readiness.
    pub async fn ping(&self) -> Result<(), String> {
        let mut conn = self.conn.clone();
        let reply: String = redis::cmd("PING")
            .query_async(&mut conn)
            .await
            .map_err(|err| err.to_string())?;
        if reply == "PONG" {
            Ok(())
        } else {
            Err(format!("unexpected PING reply {reply}"))
        }
    }
}

#[derive(Clone)]
pub struct RateLimiter {
    limit: u32,
    window: Duration,
    /// Namespaces this limiter's counters inside a shared store.
    prefix: String,
    local: Arc<MemoryLimiter>,
    shared: Option<Arc<RedisLimiter>>,
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            prefix: "rl".into(),
            local: Arc::new(MemoryLimiter::default()),
            shared: None,
        }
    }

    /// Also count through a shared store. Local counters stay the fallback
    /// when it is unreachable: an outage can neither open the door nor take
    /// the gateway down.
    pub fn shared(mut self, limiter: &RedisLimiter, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self.shared = Some(Arc::new(limiter.clone()));
        self
    }

    pub async fn check(&self, key: impl std::fmt::Display) -> bool {
        let key = format!("{}:{key}", self.prefix);
        let count = match &self.shared {
            Some(shared) => match shared.hit(&key, self.window).await {
                Ok(count) => count,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "shared rate limiter unavailable; using this instance's counters"
                    );
                    self.local.hit(&key, self.window)
                }
            },
            None => self.local.hit(&key, self.window),
        };
        count <= u64::from(self.limit)
    }

    /// `None` for an instance-local limiter; otherwise whether the shared
    /// store answered.
    pub async fn shared_health(&self) -> Option<bool> {
        match &self.shared {
            Some(shared) => Some(shared.ping().await.is_ok()),
            None => None,
        }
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
    // Keyed on the trusted client address, never on a client-supplied header.
    let ip = state.proxy.client_ip(addr.ip(), req.headers());
    if !state.rate.check(ip).await || !state.limits.check(path, ip).await {
        return rate_limited_response();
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
    // A configured shared limiter is a readiness dependency too.
    if let Some(ok) = state.rate.shared_health().await {
        checks.push(json!({ "upstream": "rate-limit-store", "ok": ok }));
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

fn rate_limited_response() -> Response {
    let mut response = error_response(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many requests. Try again in a minute.",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    response
}

// ---------------------------------------------------------------------------
// HTTP proxy
// ---------------------------------------------------------------------------

async fn proxy(
    State(state): State<GatewayState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let path = req.uri().path().to_string();
    let Some(base) = state.upstream_for(&path).map(str::to_string) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", "No such endpoint.");
    };
    // The only address the gateway believes is derived from the trusted peer
    // chain; it is written below and forwarded to the service.
    let client_ip = state.proxy.client_ip(addr.ip(), req.headers());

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
        .header("x-request-id", &request_id)
        .header("x-client-ip", client_ip.to_string());
    for (name, value) in parts.headers.iter() {
        if HOP_BY_HOP.contains(&name.as_str())
            || FORWARDING_HEADERS.contains(&name.as_str())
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
async fn ws_tunnel(
    State(state): State<GatewayState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let Some(target) = state.chat_ws.clone() else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Chat is not configured.",
        );
    };
    let (mut parts, _body) = req.into_parts();
    let client_ip = state.proxy.client_ip(addr.ip(), &parts.headers);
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
    request.push_str(&format!("x-client-ip: {client_ip}\r\n"));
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
    let mut state = GatewayState::new(routes_from_env(), chat_ws);
    state.proxy = ProxyTrust::from_env();
    state
}
