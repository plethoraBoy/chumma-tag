//! Gateway tests: prefix routing, header hygiene, error normalization,
//! request IDs and per-IP rate limiting (no database required).

use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use axum::routing::any;
use axum::{Json, Router};
use chummatag_gateway::{router, ws_target, GatewayState, RateLimiter};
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
