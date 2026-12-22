//! Gateway tests: prefix routing, header hygiene, error normalization,
//! request IDs and per-IP rate limiting (no database required).

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Uri};
use axum::routing::any;
use axum::{Json, Router};
use chummatag_gateway::{
    router, ws_target, Cidr, GatewayState, ProxyTrust, RateLimiter, RatePolicies,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn spawn_upstream(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

async fn echo(
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Json<Value> {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    Json(json!({
        "method": method.as_str(),
        "path": uri.path(),
        "query": uri.query(),
        "authorization": header("authorization"),
        "request_id": header("x-request-id"),
        "internal_token": header("x-internal-token"),
        "content_type": header("content-type"),
        "client_ip": header("x-client-ip"),
        "forwarded_for": header("x-forwarded-for"),
        "real_ip": header("x-real-ip"),
        "body": String::from_utf8_lossy(&body),
    }))
}

fn request(method: &str, uri: &str, body: &str) -> Request<Body> {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", "Bearer test-token")
        .header("x-internal-token", "spoofed")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    req
}

async fn json_body(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn routes_by_prefix_and_strips_internal_headers() {
    let upstream = spawn_upstream(Router::new().fallback(any(echo))).await;
    let state = GatewayState::new(
        vec![
            ("/v1/profiles".into(), upstream.clone()),
            ("/v1/matching".into(), upstream),
        ],
        None,
    );
    let app = router(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/profiles/me/avatar?size=2",
            r#"{"x":1}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    let body = json_body(response).await;
    assert_eq!(body["method"], "POST");
    assert_eq!(body["path"], "/v1/profiles/me/avatar");
    assert_eq!(body["query"], "size=2");
    assert_eq!(body["authorization"], "Bearer test-token");
    assert_eq!(body["body"], r#"{"x":1}"#);
    assert_eq!(body["content_type"], "application/json");
    // Client-supplied internal tokens are never forwarded.
    assert!(body["internal_token"].is_null());
    // The request id is generated once and shared with the response.
    assert_eq!(body["request_id"], request_id);
}

#[tokio::test]
async fn unknown_prefix_is_a_json_404() {
    let state = GatewayState::new(vec![], None);
    let app = router(state);
    let response = app.oneshot(request("GET", "/v1/nope", "")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn unreachable_upstream_is_a_503_with_a_normalized_error() {
    // Bind and immediately drop so the port is closed (fast refusal).
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let state = GatewayState::new(vec![("/v1/chat".into(), format!("http://{addr}"))], None);
    let app = router(state);
    let response = app
        .oneshot(request("GET", "/v1/chat/conversations", ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "unavailable");
}

#[tokio::test]
async fn per_ip_rate_limit_returns_429_after_the_budget() {
    let upstream = spawn_upstream(Router::new().fallback(any(echo))).await;
    let mut state = GatewayState::new(vec![("/v1/profiles".into(), upstream)], None);
    state.rate = RateLimiter::new(2, Duration::from_secs(60));
    let app = router(state);

    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(request("GET", "/v1/profiles/me", ""))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "body: {}",
            String::from_utf8_lossy(
                &axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap()
            )
        );
    }
    let response = app
        .clone()
        .oneshot(request("GET", "/v1/profiles/me", ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "rate_limited");

    // Health endpoints are exempt.
    let mut health = Request::builder()
        .uri("/healthz")
        .body(Body::empty())
        .unwrap();
    health
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let response = app.oneshot(health).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[test]
fn ws_target_strips_scheme_and_trailing_slash() {
    assert_eq!(ws_target("http://127.0.0.1:8085"), "127.0.0.1:8085");
    assert_eq!(ws_target("https://chat.example.com/"), "chat.example.com");
}

fn xff_headers(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", HeaderValue::from_str(value).unwrap());
    headers
}

#[test]
fn cidr_matches_only_its_network() {
    let v4 = Cidr::parse("10.0.0.0/8").unwrap();
    assert!(v4.contains("10.1.2.3".parse().unwrap()));
    assert!(!v4.contains("11.0.0.1".parse().unwrap()));
    assert!(Cidr::parse("0.0.0.0/0")
        .unwrap()
        .contains("203.0.113.9".parse().unwrap()));
    let v6 = Cidr::parse("2001:db8::/32").unwrap();
    assert!(v6.contains("2001:db8:1::1".parse().unwrap()));
    assert!(!v6.contains("2001:db9::1".parse().unwrap()));
    // Families never match each other and malformed blocks are rejected.
    assert!(!v4.contains("2001:db8::1".parse().unwrap()));
    assert!(Cidr::parse("10.0.0.0/33").is_none());
    assert!(Cidr::parse("not-a-cidr").is_none());
}

#[test]
fn proxy_trust_only_honours_configured_proxies() {
    let peer: IpAddr = "127.0.0.1".parse().unwrap();
    let none = ProxyTrust::default();
    assert_eq!(none.client_ip(peer, &xff_headers("9.9.9.9")), peer);

    let trust = ProxyTrust::parse("127.0.0.1/32, 10.0.0.0/8").unwrap();
    // Trusted hops are skipped from the right; the first untrusted is the client.
    assert_eq!(
        trust.client_ip(peer, &xff_headers("9.9.9.9, 10.1.2.3")),
        "9.9.9.9".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        trust.client_ip(peer, &xff_headers("9.9.9.9, 10.1.2.3, 8.8.8.8")),
        "8.8.8.8".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        trust.client_ip(peer, &xff_headers("9.9.9.9")),
        "9.9.9.9".parse::<IpAddr>().unwrap()
    );
    // A malformed chain falls back to the peer, never further left.
    assert_eq!(trust.client_ip(peer, &xff_headers("not-an-ip")), peer);
    // An untrusted direct peer cannot inject X-Forwarded-For at all.
    let direct: IpAddr = "203.0.113.5".parse().unwrap();
    assert_eq!(trust.client_ip(direct, &xff_headers("9.9.9.9")), direct);
}

#[tokio::test]
async fn forwarding_headers_are_stripped_and_replaced() {
    let upstream = spawn_upstream(Router::new().fallback(any(echo))).await;
    let state = GatewayState::new(vec![("/v1/profiles".into(), upstream)], None);
    let app = router(state);

    let mut req = request("GET", "/v1/profiles/me", "");
    req.headers_mut()
        .insert("x-forwarded-for", HeaderValue::from_static("9.9.9.9"));
    req.headers_mut()
        .insert("x-real-ip", HeaderValue::from_static("8.8.8.8"));
    req.headers_mut()
        .insert("x-client-ip", HeaderValue::from_static("7.7.7.7"));
    let response = app.oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    // Client-supplied values never reach the service...
    assert!(body["forwarded_for"].is_null());
    assert!(body["real_ip"].is_null());
    // ...and the gateway's own value is the direct peer (no trusted proxy).
    assert_eq!(body["client_ip"], "127.0.0.1");
}

#[tokio::test]
async fn otp_endpoint_has_a_stricter_limit() {
    let upstream = spawn_upstream(Router::new().fallback(any(echo))).await;
    let mut state = GatewayState::new(vec![("/v1/auth".into(), upstream)], None);
    state.limits = RatePolicies::new(vec![(
        "/v1/auth/otp".into(),
        RateLimiter::new(2, Duration::from_secs(60)),
    )]);
    let app = router(state);

    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(request("POST", "/v1/auth/otp/request", ""))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = app
        .clone()
        .oneshot(request("POST", "/v1/auth/otp/request", ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers().get("retry-after").unwrap(), "60");
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "rate_limited");

    // A different auth endpoint is not affected by the OTP bucket.
    let response = app
        .oneshot(request("POST", "/v1/auth/refresh", ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

/// Two gateway instances sharing one Redis store must see each other's
/// counters; without Redis this test skips (the in-memory path is covered by
/// the router tests).
#[tokio::test]
async fn shared_rate_limiter_counts_across_instances() {
    let Ok(url) = std::env::var("REDIS_URL") else {
        return;
    };
    let Ok(store) = chummatag_gateway::RedisLimiter::connect(&url).await else {
        return;
    };
    let prefix = format!("test:{}", uuid::Uuid::new_v4());
    let first = RateLimiter::new(2, Duration::from_secs(60)).shared(&store, &prefix);
    let second = RateLimiter::new(2, Duration::from_secs(60)).shared(&store, &prefix);

    assert!(first.check("1.2.3.4").await);
    assert!(
        second.check("1.2.3.4").await,
        "the second instance sees the first hit"
    );
    assert!(
        !first.check("1.2.3.4").await,
        "the shared window is exhausted"
    );
    assert!(
        second.check("5.6.7.8").await,
        "other clients have their own bucket"
    );

    // Readiness reports the shared store when it is configured.
    let state = GatewayState::new(vec![], None).with_shared_rate_store(&store);
    assert_eq!(state.rate.shared_health().await, Some(true));
}
