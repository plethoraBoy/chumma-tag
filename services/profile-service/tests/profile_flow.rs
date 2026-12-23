//! End-to-end profile flow against a real PostgreSQL database:
//! onboarding flags -> profile -> interests -> preferences -> validation,
//! plus the avatar upload path.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chummatag_authentication::TokenService;
use chummatag_config::Settings;
use chummatag_profile::{router, AppState};
use chummatag_test_utils::TestDb;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(TestDb, axum::Router, String)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let mut settings = Settings::load().expect("settings");
    // Never write avatar files into the repository during a test.
    settings.uploads_dir = std::env::temp_dir()
        .join(format!("chummatag-profile-test-{}", Uuid::new_v4()))
        .to_string_lossy()
        .into_owned();
    let tokens = TokenService::from_settings(&settings).expect("tokens");

    // A signed-in user session, as the identity service would have created it.
    let user_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    sqlx::query("INSERT INTO identity.users (id, phone) VALUES ($1, $2)")
        .bind(user_id)
        .bind("+15550190001")
        .execute(&db.pool)
        .await
        .expect("test user");
    sqlx::query(
        "INSERT INTO identity.device_sessions (id, user_id, platform) VALUES ($1, $2, 'test')",
    )
    .bind(session_id)
    .bind(user_id)
    .execute(&db.pool)
    .await
    .expect("test session");
    let (token, _) = tokens
        .issue_access(user_id, session_id, &[])
        .expect("access token");

    let app = router(AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
    });
    Some((db, app, token))
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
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

/// A 1x1 transparent PNG.
const TINY_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[tokio::test]
async fn onboarding_flags_follow_profile_interests_and_preferences() {
    let Some((db, app, token)) = setup().await else {
        return;
    };

    // Nothing saved yet: profile, interests and preferences are all missing.
    let (status, body) = call(&app, "GET", "/v1/profile/me", &token, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["onboarding"]["needs_profile"], true);
    assert_eq!(body["onboarding"]["needs_interests"], true);
    assert_eq!(body["onboarding"]["needs_preferences"], true);
    // The profile service never claims to know the identity birthdate step.
    assert_eq!(body["onboarding"]["needs_birthdate"], false);

    // Name and bio create the profile; interests and preferences remain.
    let (status, body) = call(
        &app,
        "PUT",
        "/v1/profile/me",
        &token,
        Some(json!({ "display_name": "Aria", "bio": "Coffee and films." })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["onboarding"]["needs_profile"], false);
    assert_eq!(body["onboarding"]["needs_interests"], true);
    assert_eq!(body["onboarding"]["needs_preferences"], true);

    // Avatar upload: validated, stored and reflected on the profile.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/profile/me/avatar",
        &token,
        Some(json!({ "mime": "image/png", "data_base64": TINY_PNG })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let avatar_url = body["avatar_url"].as_str().expect("avatar url");
    assert!(avatar_url.starts_with("/media/avatars/"));
    let (status, _) = call(
        &app,
        "POST",
        "/v1/profile/me/avatar",
        &token,
        Some(json!({ "mime": "text/html", "data_base64": TINY_PNG })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Interests clear the next flag and are capped at ten known ids.
    let (status, body) = call(
        &app,
        "PUT",
        "/v1/profile/me",
        &token,
        Some(json!({ "interests": ["coffee", "films"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["onboarding"]["needs_interests"], false);
    assert_eq!(body["onboarding"]["needs_preferences"], true);
    let eleven = json!([
        "coffee",
        "books",
        "live-music",
        "running",
        "cycling",
        "photography",
        "cooking",
        "board-games",
        "art",
        "films",
        "hiking"
    ]);
    let (status, _) = call(
        &app,
        "PUT",
        "/v1/profile/me",
        &token,
        Some(json!({ "interests": eleven })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Preferences complete onboarding, with the chosen discoverability.
    let (status, body) = call(
        &app,
        "PUT",
        "/v1/profile/me/preferences",
        &token,
        Some(json!({
            "age_min": 25,
            "age_max": 40,
            "discoverable": false,
            "looking_for": ["friends"],
            "languages": ["en", "hi"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["discoverable"], false);
    assert_eq!(body["languages"], json!(["en", "hi"]));

    let (_, body) = call(&app, "GET", "/v1/profile/me", &token, None).await;
    assert_eq!(body["onboarding"]["needs_preferences"], false);
    assert_eq!(body["preferences"]["discoverable"], false);
    assert_eq!(body["profile"]["languages"], json!(["en", "hi"]));
    assert_eq!(body["profile"]["avatar_url"], avatar_url);

    // Server-side validation of the same rules the client checks.
    let (status, _) = call(
        &app,
        "PUT",
        "/v1/profile/me/preferences",
        &token,
        Some(json!({ "age_min": 50, "age_max": 20 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        "PUT",
        "/v1/profile/me/preferences",
        &token,
        Some(json!({ "looking_for": ["aliens"] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &app,
        "PUT",
        "/v1/profile/me",
        &token,
        Some(json!({ "visibility": "hidden" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Clearing the avatar is the same field with an empty string.
    let (status, body) = call(
        &app,
        "PUT",
        "/v1/profile/me",
        &token,
        Some(json!({ "avatar_url": "" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["profile"]["avatar_url"], Value::Null);

    db.drop().await.expect("drop");
}
