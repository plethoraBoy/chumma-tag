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

use chrono::Datelike;
