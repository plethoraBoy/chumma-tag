//! Provider interfaces for cross-service communication, with HTTP adapters
//! for the real deployment and trait objects so tests can substitute fakes.
//!
//! Services depend on these traits, never on another service's crate.

use async_trait::async_trait;
use uuid::Uuid;

use chummatag_common::ApiError;
use chummatag_contracts::{
    InternalConversationMembers, InternalCreateConversationRequest, InternalNotifyRequest,
    InternalPairView, InternalProfileView,
};

pub mod http;
pub mod sms;

pub use http::{
    HttpChatOpener, HttpConversationLookup, HttpDiscoveryLookup, HttpMatchCloser, HttpNotifier,
    HttpProfileLookup, HttpSocialEvents,
};
pub use sms::{LogSms, SmsSender, TwilioSms};

/// Read a user's profile through the profile service's internal API.
#[async_trait]
pub trait ProfileLookup: Send + Sync {
    async fn profile(&self, user_id: Uuid) -> Result<InternalProfileView, ApiError>;
}

/// Look up an encounter pair through the discovery service's internal API.
#[async_trait]
pub trait DiscoveryLookup: Send + Sync {
    async fn pair(&self, pair_id: Uuid) -> Result<InternalPairView, ApiError>;
}

/// Deliver a push/inbox notification.
#[async_trait]
pub trait Notifier: Send + Sync {
    /// `idempotency_key` lets the notification service deduplicate retries.
    async fn notify(
        &self,
        idempotency_key: &str,
        request: &InternalNotifyRequest,
    ) -> Result<(), ApiError>;
}

/// Ask the chat service to open a conversation for a new match.
#[async_trait]
pub trait ChatOpener: Send + Sync {
    async fn open_conversation(
        &self,
        request: &InternalCreateConversationRequest,
    ) -> Result<(), ApiError>;

    /// Close the conversation belonging to a match (unmatch / block).
    async fn close_conversation(&self, match_id: Uuid) -> Result<(), ApiError>;
}

/// Read a conversation's participants through the chat service's internal
/// API, so a service can validate a client-supplied conversation id.
#[async_trait]
pub trait ConversationLookup: Send + Sync {
    async fn members(&self, conversation_id: Uuid)
        -> Result<InternalConversationMembers, ApiError>;
}

/// Report a social event (tag sent, match made) for quests and badges.
#[async_trait]
pub trait SocialEvents: Send + Sync {
    async fn event(&self, user_id: Uuid, event: &str) -> Result<(), ApiError>;
}

/// Close any active connection (match and its conversation) between two
/// users, for example after one of them blocks the other.
#[async_trait]
pub trait MatchCloser: Send + Sync {
    async fn close_between(&self, user_a: Uuid, user_b: Uuid) -> Result<(), ApiError>;
}
