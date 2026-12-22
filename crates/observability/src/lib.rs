//! Structured logging, health endpoints, request metrics and the shared
//! server bootstrap.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use sqlx::postgres::PgPool;
use tracing_subscriber::{fmt, EnvFilter};

/// The service name attached to every metric, set once at startup.
static SERVICE: OnceLock<String> = OnceLock::new();

static REQUESTS: AtomicU64 = AtomicU64::new(0);
static CLIENT_ERRORS: AtomicU64 = AtomicU64::new(0);
static SERVER_ERRORS: AtomicU64 = AtomicU64::new(0);
static IN_FLIGHT: AtomicI64 = AtomicI64::new(0);
static DURATION_NANOS: AtomicU64 = AtomicU64::new(0);

/// Initialize tracing. Every service uses the same JSON format.
pub fn init(service: &str, log_level: &str) {
    let _ = SERVICE.set(service.to_string());
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("{log_level},chummatag=debug,sqlx=warn")));
    let _ = fmt()
        .with_env_filter(filter)
        .with_target(true)
        .json()
        .with_current_span(true)
        .try_init();
    tracing::info!(service, "telemetry initialized");
}

/// Count one request and its outcome. Only aggregates are kept: no paths,
/// query strings, bodies or headers ever reach the metrics.
pub async fn track_requests(request: Request, next: Next) -> Response {
    IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    let response = next.run(request).await;
    IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    REQUESTS.fetch_add(1, Ordering::Relaxed);
    match response.status().as_u16() {
        400..=499 => {
            CLIENT_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
        500..=599 => {
            SERVER_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
    DURATION_NANOS.fetch_add(
        started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
        Ordering::Relaxed,
    );
    response
}

async fn metrics() -> impl IntoResponse {
    let service = SERVICE.get().map(String::as_str).unwrap_or("unknown");
    let requests = REQUESTS.load(Ordering::Relaxed);
    let client_errors = CLIENT_ERRORS.load(Ordering::Relaxed);
    let server_errors = SERVER_ERRORS.load(Ordering::Relaxed);
    let in_flight = IN_FLIGHT.load(Ordering::Relaxed);
    let seconds = DURATION_NANOS.load(Ordering::Relaxed) as f64 / 1e9;
    let body = format!(
        "# HELP chummatag_http_requests_total HTTP requests handled by this process.\n\
         # TYPE chummatag_http_requests_total counter\n\
         chummatag_http_requests_total{{service=\"{service}\"}} {requests}\n\
         # HELP chummatag_http_client_errors_total Responses with a 4xx status.\n\
         # TYPE chummatag_http_client_errors_total counter\n\
         chummatag_http_client_errors_total{{service=\"{service}\"}} {client_errors}\n\
         # HELP chummatag_http_server_errors_total Responses with a 5xx status.\n\
         # TYPE chummatag_http_server_errors_total counter\n\
         chummatag_http_server_errors_total{{service=\"{service}\"}} {server_errors}\n\
         # HELP chummatag_http_in_flight Requests currently being handled.\n\
         # TYPE chummatag_http_in_flight gauge\n\
         chummatag_http_in_flight{{service=\"{service}\"}} {in_flight}\n\
         # HELP chummatag_http_request_seconds Time spent handling requests.\n\
         # TYPE chummatag_http_request_seconds summary\n\
         chummatag_http_request_seconds_sum{{service=\"{service}\"}} {seconds}\n\
         chummatag_http_request_seconds_count{{service=\"{service}\"}} {requests}\n"
    );
    (
        StatusCode::OK,
        [("content-type", "text/plain; version=0.0.4")],
        body,
    )
}

/// `/metrics` in the Prometheus text exposition format.
pub fn metrics_router() -> Router {
    Router::new().route("/metrics", get(metrics))
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

async fn readyz(State(pool): State<PgPool>) -> impl IntoResponse {
    match sqlx::query("SELECT 1").execute(&pool).await {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "status": "ready", "database": "ok" })),
        ),
        Err(err) => {
            tracing::warn!(error = %err, "readiness check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unavailable", "database": "unreachable" })),
            )
        }
    }
}

/// `/healthz` (liveness) and `/readyz` (database readiness).
pub fn health_router(pool: PgPool) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .with_state(pool)
}

/// Bind `addr`, serve until SIGINT/SIGTERM, then shut down gracefully.
///
/// Serves with connect info so services (the gateway in particular) can see
/// the peer address for rate limiting. Every service also exposes `/metrics`.
pub async fn serve(service: &str, addr: SocketAddr, app: Router) -> anyhow::Result<()> {
    let _ = SERVICE.set(service.to_string());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(service, %addr, "listening");
    // The layer wraps the application routes only, so scraping /metrics does
    // not count itself; the exposition carries aggregates, never content.
    let app = app
        .layer(axum::middleware::from_fn(track_requests))
        .merge(metrics_router());
    let service = service.to_string();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(service))
    .await?;
    Ok(())
}

async fn shutdown_signal(service: String) {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.expect("ctrl-c handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!(service, "shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use tower::ServiceExt;

    #[tokio::test]
    async fn requests_are_counted_and_metrics_carry_no_content() {
        let app = Router::new()
            .route("/hello", get(|| async { "hi" }))
            .layer(axum::middleware::from_fn(track_requests))
            .merge(metrics_router());
        let response = app
            .clone()
            .oneshot(
                HttpRequest::get("/hello?token=super-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let response = app
            .oneshot(HttpRequest::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("chummatag_http_requests_total"));
        assert!(body.contains("chummatag_http_in_flight"));
        assert!(body.contains("chummatag_http_request_seconds_count"));
        assert!(
            !body.contains("super-secret"),
            "no request content is exposed"
        );
    }
}
