//! HTTP adapters used in real deployments. Every adapter is constructed from
//! a base URL and the shared internal service token; `from_env` returns
//! `None` when the service URL is not configured (single-service dev/tests).

use async_trait::async_trait;
use uuid::Uuid;

use chummatag_common::ApiError;
use chummatag_contracts::{
    InternalConversationMembers, InternalCreateConversationRequest, InternalNotifyRequest,
    InternalPairView, InternalProfileView,
};

use crate::{
    ChatOpener, ConversationLookup, DiscoveryLookup, MatchCloser, Notifier, ProfileLookup,
    SocialEvents,
};

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .expect("http client")
}

async fn expect_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    what: &str,
) -> Result<T, ApiError> {
    let status = resp.status();
    if status.is_success() {
        resp.json::<T>()
            .await
            .map_err(|e| ApiError::unavailable(format!("{what}: bad response body: {e}")))
    } else if status == reqwest::StatusCode::NOT_FOUND {
        Err(ApiError::not_found(format!("{what}: not found")))
    } else {
        Err(ApiError::unavailable(format!(
            "{what}: upstream returned {status}"
        )))
    }
}

// ---------------------------------------------------------------------------
// Profile
// ---------------------------------------------------------------------------

pub struct HttpProfileLookup {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpProfileLookup {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("PROFILE_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl ProfileLookup for HttpProfileLookup {
    async fn profile(&self, user_id: Uuid) -> Result<InternalProfileView, ApiError> {
        let url = format!(
            "{}/internal/profiles/{}",
            self.base_url.trim_end_matches('/'),
            user_id
        );
        let resp = self
            .client
            .get(url)
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("profile service unreachable: {e}")))?;
        expect_json(resp, "profile").await
    }
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

pub struct HttpDiscoveryLookup {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpDiscoveryLookup {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("DISCOVERY_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl DiscoveryLookup for HttpDiscoveryLookup {
    async fn pair(&self, pair_id: Uuid) -> Result<InternalPairView, ApiError> {
        let url = format!(
            "{}/internal/pairs/{}",
            self.base_url.trim_end_matches('/'),
            pair_id
        );
        let resp = self
            .client
            .get(url)
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("discovery service unreachable: {e}")))?;
        expect_json(resp, "pair").await
    }
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

pub struct HttpNotifier {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpNotifier {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("NOTIFICATION_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl Notifier for HttpNotifier {
    async fn notify(
        &self,
        idempotency_key: &str,
        request: &InternalNotifyRequest,
    ) -> Result<(), ApiError> {
        let url = format!("{}/internal/notify", self.base_url.trim_end_matches('/'));
        let resp = self
            .client
            .post(url)
            .header("x-internal-token", &self.internal_token)
            .header("x-idempotency-key", idempotency_key)
            .json(request)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("notification service unreachable: {e}")))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(ApiError::unavailable(format!(
                "notification service returned {}",
                resp.status()
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------

pub struct HttpChatOpener {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpChatOpener {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("CHAT_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl ChatOpener for HttpChatOpener {
    async fn open_conversation(
        &self,
        request: &InternalCreateConversationRequest,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}/internal/conversations",
            self.base_url.trim_end_matches('/')
        );
        let resp = self
            .client
            .post(url)
            .header("x-internal-token", &self.internal_token)
            .json(request)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("chat service unreachable: {e}")))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(ApiError::unavailable(format!(
                "chat service returned {}",
                resp.status()
            )))
        }
    }

    async fn close_conversation(&self, match_id: Uuid) -> Result<(), ApiError> {
        let url = format!(
            "{}/internal/conversations/{}/close",
            self.base_url.trim_end_matches('/'),
            match_id
        );
        let resp = self
            .client
            .post(url)
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("chat service unreachable: {e}")))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(ApiError::unavailable(format!(
                "chat service returned {}",
                resp.status()
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// Social events
// ---------------------------------------------------------------------------

pub struct HttpSocialEvents {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpSocialEvents {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("PROFILE_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl SocialEvents for HttpSocialEvents {
    async fn event(&self, user_id: Uuid, event: &str) -> Result<(), ApiError> {
        let url = format!(
            "{}/internal/social/{}/event",
            self.base_url.trim_end_matches('/'),
            user_id
        );
        let resp = self
            .client
            .post(url)
            .header("x-internal-token", &self.internal_token)
            .json(&serde_json::json!({ "event": event }))
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("profile service unreachable: {e}")))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(ApiError::unavailable(format!(
                "profile service returned {}",
                resp.status()
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// Matches
// ---------------------------------------------------------------------------

pub struct HttpMatchCloser {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpMatchCloser {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("MATCHING_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl MatchCloser for HttpMatchCloser {
    async fn close_between(&self, user_a: Uuid, user_b: Uuid) -> Result<(), ApiError> {
        let url = format!("{}/internal/blocks", self.base_url.trim_end_matches('/'));
        let resp = self
            .client
            .post(url)
            .header("x-internal-token", &self.internal_token)
            .json(&chummatag_contracts::BlockPairRequest { user_a, user_b })
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("matching service unreachable: {e}")))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(ApiError::unavailable(format!(
                "matching service returned {}",
                resp.status()
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// Chat conversations
// ---------------------------------------------------------------------------

pub struct HttpConversationLookup {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpConversationLookup {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("CHAT_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }
}

#[async_trait]
impl ConversationLookup for HttpConversationLookup {
    async fn members(
        &self,
        conversation_id: Uuid,
    ) -> Result<InternalConversationMembers, ApiError> {
        let url = format!(
            "{}/internal/conversations/{conversation_id}/members",
            self.base_url.trim_end_matches('/')
        );
        let resp = self
            .client
            .get(url)
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("chat service unreachable: {e}")))?;
        expect_json(resp, "conversation members").await
    }
}
