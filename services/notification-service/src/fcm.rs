//! Firebase Cloud Messaging (HTTP v1) push sender.
//!
//! Authentication uses the service-account JSON that FCM requires: a
//! short-lived RS256 JWT is exchanged for an OAuth2 access token, cached until
//! shortly before it expires. The sender is only constructed when FCM_MODE is
//! not `log`, so development never needs credentials.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use chummatag_contracts::NotificationItem;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{PushError, PushSender};

/// The subset of a Firebase service-account file this sender needs.
#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
    project_id: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".to_string()
}

struct CachedToken {
    token: String,
    expires_at: Instant,
}

pub struct FcmPushSender {
    client: reqwest::Client,
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
    api_base: String,
    cached: tokio::sync::Mutex<Option<CachedToken>>,
}

impl FcmPushSender {
    pub fn new(credentials: &str) -> anyhow::Result<Self> {
        let account: ServiceAccount = serde_json::from_str(credentials).map_err(|e| {
            anyhow::anyhow!("FCM credentials are not valid service-account JSON: {e}")
        })?;
        if account.project_id.trim().is_empty() || account.client_email.trim().is_empty() {
            anyhow::bail!("FCM credentials need project_id and client_email");
        }
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()?,
            project_id: account.project_id,
            client_email: account.client_email,
            private_key: account.private_key,
            token_uri: account.token_uri,
            api_base: "https://fcm.googleapis.com".into(),
            cached: tokio::sync::Mutex::new(None),
        })
    }

    pub fn from_credentials_path(path: &str) -> anyhow::Result<Self> {
        let contents = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("cannot read FCM credentials at {path}: {e}"))?;
        Self::new(&contents)
    }

    /// Point at a different FCM-compatible endpoint (tests, emulators).
    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into();
        self
    }

    /// A cached OAuth2 access token, refreshed a minute before it expires.
    async fn access_token(&self) -> Result<String, String> {
        let mut cached = self.cached.lock().await;
        if let Some(token) = cached.as_ref() {
            if token.expires_at > Instant::now() {
                return Ok(token.token.clone());
            }
        }
        let now = chrono::Utc::now().timestamp();
        let claims = json!({
            "iss": self.client_email,
            "sub": self.client_email,
            "aud": self.token_uri,
            "scope": "https://www.googleapis.com/auth/firebase.messaging",
            "iat": now,
            "exp": now + 3600,
        });
        let key = jsonwebtoken::EncodingKey::from_rsa_pem(self.private_key.as_bytes())
            .map_err(|e| format!("bad FCM private key: {e}"))?;
        let assertion = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
            &claims,
            &key,
        )
        .map_err(|e| format!("could not sign the FCM assertion: {e}"))?;
        let resp = self
            .client
            .post(&self.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("token endpoint unreachable: {e}"))?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("token endpoint returned {status}: {body}"));
        }
        let token = body["access_token"]
            .as_str()
            .ok_or("token endpoint returned no access_token")?
            .to_string();
        let expires_in = body["expires_in"].as_u64().unwrap_or(3600);
        let lifetime = Duration::from_secs(expires_in.saturating_sub(60).max(30));
        *cached = Some(CachedToken {
            token: token.clone(),
            expires_at: Instant::now() + lifetime,
        });
        Ok(token)
    }
}

/// The FCM HTTP v1 message for one device.
pub fn message_body(token: &str, platform: &str, notification: &NotificationItem) -> Value {
    let mut message = json!({
        "token": token,
        "notification": { "title": notification.title, "body": notification.body },
        "data": {
            "notification_id": notification.id.to_string(),
            "kind": notification.kind,
        },
    });
    match platform {
        "android" => message["android"] = json!({ "priority": "high" }),
        "ios" => message["apns"] = json!({ "headers": { "apns-priority": "10" } }),
        _ => {}
    }
    json!({ "message": message })
}

/// Map an FCM error response onto retry policy. A token FCM no longer knows
/// must be revoked, never retried forever.
pub fn classify_error(status: u16, body: &Value) -> PushError {
    let status_text = body["error"]["status"].as_str().unwrap_or("");
    let message = body["error"]["message"].as_str().unwrap_or("push failed");
    let token_error = status == 400
        && status_text == "INVALID_ARGUMENT"
        && message.to_lowercase().contains("token");
    if status == 404 || status_text == "UNREGISTERED" || status_text == "NOT_FOUND" || token_error {
        PushError::Unregistered(format!("fcm {status}: {message}"))
    } else {
        PushError::Retryable(format!("fcm {status}: {message}"))
    }
}

#[async_trait]
impl PushSender for FcmPushSender {
    async fn send(
        &self,
        token: &str,
        platform: &str,
        notification: &NotificationItem,
    ) -> Result<(), PushError> {
        let access = self.access_token().await.map_err(PushError::Retryable)?;
        let url = format!(
            "{}/v1/projects/{}/messages:send",
            self.api_base.trim_end_matches('/'),
            self.project_id
        );
        let resp = self
            .client
            .post(url)
            .bearer_auth(access)
            .json(&message_body(token, platform, notification))
            .send()
            .await
            .map_err(|e| PushError::Retryable(format!("fcm unreachable: {e}")))?;
        let status = resp.status().as_u16();
        if resp.status().is_success() {
            return Ok(());
        }
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        Err(classify_error(status, &body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn item() -> NotificationItem {
        NotificationItem {
            id: Uuid::new_v4(),
            kind: "match".into(),
            title: "New tag".into(),
            body: "Say hi".into(),
            read_at: None,
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn message_carries_token_text_and_platform_hints() {
        let item = item();
        let body = message_body("tok", "android", &item);
        assert_eq!(body["message"]["token"], "tok");
        assert_eq!(body["message"]["notification"]["title"], "New tag");
        assert_eq!(body["message"]["data"]["kind"], "match");
        assert_eq!(body["message"]["android"]["priority"], "high");

        let ios = message_body("tok", "ios", &item);
        assert_eq!(ios["message"]["apns"]["headers"]["apns-priority"], "10");

        let desktop = message_body("tok", "desktop", &item);
        assert!(desktop["message"].get("android").is_none());
    }

    #[test]
    fn dead_tokens_are_classified_apart_from_transient_errors() {
        let dead = classify_error(
            404,
            &json!({ "error": { "status": "NOT_FOUND", "message": "not found" } }),
        );
        assert!(matches!(dead, PushError::Unregistered(_)));

        let bad_token = classify_error(
            400,
            &json!({ "error": { "status": "INVALID_ARGUMENT", "message": "The registration token is not valid" } }),
        );
        assert!(matches!(bad_token, PushError::Unregistered(_)));

        let bad_payload = classify_error(
            400,
            &json!({ "error": { "status": "INVALID_ARGUMENT", "message": "bad payload" } }),
        );
        assert!(matches!(bad_payload, PushError::Retryable(_)));

        let busy = classify_error(
            429,
            &json!({ "error": { "status": "RESOURCE_EXHAUSTED", "message": "quota" } }),
        );
        assert!(matches!(busy, PushError::Retryable(_)));

        let down = classify_error(
            503,
            &json!({ "error": { "status": "UNAVAILABLE", "message": "try again" } }),
        );
        assert!(matches!(down, PushError::Retryable(_)));
    }
}
