//! End-to-end identity flow against a real PostgreSQL database:
//! OTP request → verify → session → refresh rotation → replay detection →
//! adult eligibility.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_identity::{router, AppState};
use chummatag_test_utils::TestDb;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn setup() -> Option<(TestDb, axum::Router)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        sms: Arc::new(chummatag_platform_adapters::LogSms),
    };
    Some((db, router(state)))
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let req = match body {
        Some(body) => req
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let value: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

#[tokio::test]
async fn full_auth_flow_with_refresh_replay_detection() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let phone = "+15550199888";

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/request",
        None,
        Some(json!({ "phone": phone })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let code = body["dev_code"]
        .as_str()
        .expect("dev code in development")
        .to_string();

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": code, "platform": "test" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let access = body["tokens"]["access_token"].as_str().unwrap().to_string();
    let refresh = body["tokens"]["refresh_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(body["user"]["phone_masked"]
        .as_str()
        .unwrap()
        .ends_with("88"));

    let (status, body) = call(&app, "GET", "/v1/auth/me", Some(&access), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user"]["phone_masked"], "••••88");

    // Wrong code is rejected and counted.
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": "000000" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Refresh rotates the token.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        Some(json!({ "refresh_token": refresh })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let access2 = body["access_token"].as_str().unwrap().to_string();
    let refresh2 = body["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(refresh, refresh2);

    // Replaying the old token is detected and kills the session.
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        Some(json!({ "refresh_token": refresh })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "GET", "/v1/auth/me", Some(&access2), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "session must be revoked");

    db.drop().await.unwrap();
}

#[tokio::test]
async fn minors_are_refused() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let phone = "+15550197777";
    let (_, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/request",
        None,
        Some(json!({ "phone": phone })),
    )
    .await;
    let code = body["dev_code"].as_str().unwrap().to_string();
    let (_, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": code })),
    )
    .await;
    let access = body["tokens"]["access_token"].as_str().unwrap().to_string();

    let today = chrono::Utc::now().date_naive();
    let minor = chrono::NaiveDate::from_ymd_opt(today.year() - 16, 1, 1).unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/birthdate",
        Some(&access),
        Some(json!({ "birthdate": minor })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let adult = chrono::NaiveDate::from_ymd_opt(today.year() - 25, 1, 1).unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/birthdate",
        Some(&access),
        Some(json!({ "birthdate": adult })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["user"]["adult_verified"].as_bool().unwrap());

    db.drop().await.unwrap();
}

#[tokio::test]
async fn otp_requests_are_rate_limited() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let phone = "+15550196666";
    let mut last = StatusCode::OK;
    for _ in 0..4 {
        let (status, _) = call(
            &app,
            "POST",
            "/v1/auth/otp/request",
            None,
            Some(json!({ "phone": phone })),
        )
        .await;
        last = status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    db.drop().await.unwrap();
}

async fn sign_in(app: &axum::Router, phone: &str) -> (String, String) {
    let (_, body) = call(
        app,
        "POST",
        "/v1/auth/otp/request",
        None,
        Some(json!({ "phone": phone })),
    )
    .await;
    let code = body["dev_code"].as_str().unwrap().to_string();
    let (status, body) = call(
        app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["tokens"]["access_token"].as_str().unwrap().to_string(),
        body["tokens"]["refresh_token"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

#[tokio::test]
async fn otp_cannot_be_verified_twice_concurrently() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let phone = "+15550195555";
    let (_, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/request",
        None,
        Some(json!({ "phone": phone })),
    )
    .await;
    let code = body["dev_code"].as_str().unwrap().to_string();

    let verify = || {
        let app = app.clone();
        let code = code.clone();
        async move {
            call(
                &app,
                "POST",
                "/v1/auth/otp/verify",
                None,
                Some(json!({ "phone": phone, "code": code })),
            )
            .await
            .0
        }
    };
    let (first, second) = tokio::join!(verify(), verify());
    let successes = [first, second]
        .iter()
        .filter(|status| **status == StatusCode::OK)
        .count();
    assert_eq!(
        successes, 1,
        "exactly one verification may consume the code"
    );

    // Replaying the consumed code later fails too.
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn otp_attempt_limit_is_enforced_atomically() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let phone = "+15550194444";
    let (_, body) = call(
        &app,
        "POST",
        "/v1/auth/otp/request",
        None,
        Some(json!({ "phone": phone })),
    )
    .await;
    let code = body["dev_code"].as_str().unwrap().to_string();

    // Five wrong attempts exhaust the code (max_attempts = 5).
    for _ in 0..5 {
        let (status, _) = call(
            &app,
            "POST",
            "/v1/auth/otp/verify",
            None,
            Some(json!({ "phone": phone, "code": "000000" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/otp/verify",
        None,
        Some(json!({ "phone": phone, "code": code })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the correct code cannot be used after the attempt limit"
    );
    db.drop().await.unwrap();
}

#[tokio::test]
async fn concurrent_refresh_succeeds_once_and_reuse_revokes_the_session() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let (_access, refresh) = sign_in(&app, "+15550193333").await;

    let rotate = || {
        let app = app.clone();
        let refresh = refresh.clone();
        async move {
            call(
                &app,
                "POST",
                "/v1/auth/refresh",
                None,
                Some(json!({ "refresh_token": refresh })),
            )
            .await
        }
    };
    let (first, second) = tokio::join!(rotate(), rotate());
    let winners = [(first.0, &first.1), (second.0, &second.1)]
        .iter()
        .filter(|(status, _)| *status == StatusCode::OK)
        .count();
    assert_eq!(winners, 1, "only one concurrent refresh may rotate");

    // The loser is a replay: the whole session is revoked, including the
    // winner's fresh access token.
    let winner_access = [first.1, second.1]
        .iter()
        .find_map(|body| body["access_token"].as_str().map(str::to_string))
        .expect("one response has tokens");
    let (status, _) = call(&app, "GET", "/v1/auth/me", Some(&winner_access), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "session must be revoked");
    db.drop().await.unwrap();
}

use chrono::Datelike;

#[tokio::test]
async fn account_deletion_is_durable_and_revokes_access() {
    // A stand-in for every service's internal purge endpoint.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let purge = axum::Router::new().route(
        "/internal/users/{id}/data",
        axum::routing::delete(|| async { axum::http::StatusCode::OK }),
    );
    tokio::spawn(async move { axum::serve(listener, purge).await.unwrap() });
    let keys = [
        "PROFILE_SERVICE_URL",
        "MATCHING_SERVICE_URL",
        "CHAT_SERVICE_URL",
        "TRUST_SAFETY_SERVICE_URL",
        "NOTIFICATION_SERVICE_URL",
        "DISCOVERY_SERVICE_URL",
    ];
    for key in keys {
        std::env::set_var(key, format!("http://{addr}"));
    }

    let Some((db, app)) = setup().await else {
        return;
    };
    chummatag_observability::init("identity-test", "debug");
    let (access, _refresh) = sign_in(&app, "+15550191111").await;
    let (_, me) = call(&app, "GET", "/v1/auth/me", Some(&access), None).await;
    let user_id = me["user"]["id"].as_str().unwrap().to_string();

    let (status, body) = call(
        &app,
        "DELETE",
        "/v1/auth/account",
        Some(&access),
        Some(json!({ "confirmation": "DELETE" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "completed", "all purge endpoints acked");
    let job_id = body["job_id"].as_str().unwrap().to_string();
    let status_token = body["status_token"].as_str().unwrap().to_string();

    // Access is gone immediately and cannot be restored.
    let (status, _) = call(&app, "GET", "/v1/auth/me", Some(&access), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The identity row is really gone, not just flagged.
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM identity.users WHERE id = $1::uuid")
            .bind(&user_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(remaining, 0);

    // Status is queryable with the one-time token, and the job keeps no
    // mapping to the deleted person.
    let req = Request::builder()
        .method("GET")
        .uri(format!("/v1/auth/deletion/{job_id}"))
        .header("x-deletion-token", &status_token)
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["complete"], true);
    let subject: Option<String> = sqlx::query_scalar(
        "SELECT subject_id::text FROM identity.deletion_jobs WHERE id = $1::uuid",
    )
    .bind(&job_id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert!(subject.is_none(), "no permanent person-to-job mapping");

    for key in keys {
        std::env::remove_var(key);
    }
    db.drop().await.unwrap();
}

async fn call_internal(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header("x-internal-token", token);
    }
    let req = match body {
        Some(body) => req
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let value: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

#[tokio::test]
async fn internal_routes_accept_only_scoped_callers() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let settings = Settings::load().expect("settings");
    let credential = |service: &str| {
        settings
            .internal_credential(service)
            .expect("development credential")
            .to_string()
    };
    let (discovery, admin, chat) = (
        credential("discovery-service"),
        credential("admin-service"),
        credential("chat-service"),
    );

    let (access, _) = sign_in(&app, "+15550197777").await;
    let (_, me) = call(&app, "GET", "/v1/auth/me", Some(&access), None).await;
    let user_id = me["user"]["id"].as_str().unwrap().to_string();
    let uri = format!("/internal/users/{user_id}/status");

    // No credential, and a caller this service does not accept.
    for token in [None, Some(chat.as_str())] {
        let (status, _) = call_internal(&app, "GET", &uri, token, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "token {token:?}");
    }
    // The accepted read-only caller can read.
    let (status, body) = call_internal(&app, "GET", &uri, Some(&discovery), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Read does not imply write.
    let (status, _) = call_internal(
        &app,
        "POST",
        &uri,
        Some(&discovery),
        Some(json!({ "status": "active" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // The admin caller may write.
    let (status, _) = call_internal(
        &app,
        "POST",
        &uri,
        Some(&admin),
        Some(json!({ "status": "active" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    db.drop().await.unwrap();
}

/// Every request-body rejection is the project envelope with a stable code,
/// not Axum's plain-text rejection.
#[tokio::test]
async fn malformed_request_bodies_use_the_error_envelope() {
    let Some((db, app)) = setup().await else {
        return;
    };
    let cases = [
        // Malformed JSON.
        (
            "application/json",
            "{\"phone\":",
            StatusCode::BAD_REQUEST,
            "validation.invalid_format",
        ),
        // Valid JSON, wrong shape (missing required field).
        (
            "application/json",
            "{\"not_phone\":\"+15550109999\"}",
            StatusCode::BAD_REQUEST,
            "validation.invalid_format",
        ),
        // Not JSON at all.
        (
            "text/plain",
            "phone=+15550109999",
            StatusCode::BAD_REQUEST,
            "validation.invalid_format",
        ),
    ];
    for (content_type, body, expected_status, expected_code) in cases {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/otp/request")
            .header("content-type", content_type)
            .body(Body::from(body))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), expected_status, "{body}");
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&bytes).expect("envelope JSON");
        assert_eq!(value["error"]["code"], expected_code, "{body}");
        assert!(value["error"]["message"].is_string());
    }

    db.drop().await.unwrap();
}
