//! Typed views of the API responses used by the app. They mirror the shared
//! contracts in `crates/contracts`; unknown extra fields are ignored so a
//! backend can add fields without breaking older clients.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct UserSummary {
    pub id: Uuid,
    #[serde(default)]
    pub phone_masked: String,
    #[serde(default)]
    pub adult_verified: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Onboarding {
    pub needs_birthdate: bool,
    pub needs_profile: bool,
    pub needs_interests: bool,
    pub needs_preferences: bool,
}

impl Onboarding {
    pub fn done(&self) -> bool {
        !self.needs_birthdate
            && !self.needs_profile
            && !self.needs_interests
            && !self.needs_preferences
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct AuthTokens {
    pub access_token: String,
    pub refresh_token: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct VerifyResponse {
    pub user: UserSummary,
    pub onboarding: Onboarding,
    pub tokens: AuthTokens,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MeResponse {
    pub user: UserSummary,
    pub onboarding: Onboarding,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Profile {
    pub user_id: Uuid,
    pub display_name: String,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub interests: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub visibility: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Preferences {
    #[serde(default)]
    pub looking_for: Vec<String>,
    #[serde(default)]
    pub age_min: Option<i32>,
    #[serde(default)]
    pub age_max: Option<i32>,
    #[serde(default)]
    pub discoverable: bool,
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MyProfileResponse {
    #[serde(default)]
    pub profile: Option<Profile>,
    #[serde(default)]
    pub preferences: Option<Preferences>,
    pub onboarding: Onboarding,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Interest {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub emoji: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InterestCatalogResponse {
    pub interests: Vec<Interest>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AvatarUploadResponse {
    pub avatar_url: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EncounterCard {
    pub card_id: Uuid,
    pub pair_id: Uuid,
    #[serde(default)]
    pub shared_interests: Vec<String>,
    #[serde(default)]
    pub shared_languages: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CrossedPathsResponse {
    pub cards: Vec<EncounterCard>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RevealedProfile {
    pub user_id: Uuid,
    pub display_name: String,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub interests: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MatchSummary {
    pub id: Uuid,
    pub matched_at: DateTime<Utc>,
    pub status: String,
    pub peer: RevealedProfile,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MatchListResponse {
    pub matches: Vec<MatchSummary>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PeerSummary {
    pub user_id: Uuid,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub sender_id: Uuid,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub body: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub read_at: Option<DateTime<Utc>>,
    /// Opaque Olm ciphertext (encrypted messages only). Legacy single-device
    /// messages carry it here instead of per-device envelopes.
    #[serde(default)]
    pub ciphertext: Option<String>,
    #[serde(default)]
    pub message_type: Option<String>,
    /// The device that produced the ciphertext.
    #[serde(default)]
    pub sender_device_id: Option<Uuid>,
    /// One ciphertext per recipient device (filtered to our own devices).
    #[serde(default)]
    pub envelopes: Vec<DeviceEnvelope>,
    #[serde(default)]
    pub attachment_id: Option<Uuid>,
    #[serde(default)]
    pub attachment_url: Option<String>,
}

/// One encrypted copy of a message for a specific recipient device.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceEnvelope {
    pub recipient_device_id: Uuid,
    pub ciphertext: String,
    /// "pre_key" | "normal"
    pub message_type: String,
}

/// What the chat service returns after an attachment upload.
#[derive(Clone, Debug, Deserialize)]
pub struct AttachmentUploadResponse {
    pub attachment_id: Uuid,
    pub url: String,
    pub mime: String,
    #[serde(default)]
    pub size: i64,
}

/// The Olm-encrypted payload of an image message: where the attachment lives
/// and the one-time key that decrypts it. It never leaves the E2EE channel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AttachmentPayload {
    pub v: u8,
    pub attachment_id: Uuid,
    pub key: [u8; 32],
    pub nonce: [u8; 12],
    pub mime: String,
    pub name: String,
}

/// A user's device with its public identity key (never private keys).
#[derive(Clone, Debug, Deserialize)]
pub struct DeviceView {
    pub device_id: Uuid,
    pub identity_key: String,
    /// Revoked devices stay listed so old messages remain attributable.
    #[serde(default)]
    pub revoked_at: Option<DateTime<Utc>>,
    /// Set once an existing device approved it.
    #[serde(default)]
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DeviceListResponse {
    pub devices: Vec<DeviceView>,
    /// Whether the account has an approval PIN (self-only).
    #[serde(default)]
    pub approval_pin_set: bool,
}

// Device key transparency (mirrors `crates/contracts`).

#[derive(Clone, Debug, Deserialize)]
pub struct KeyTransparencyEntry {
    pub seq: i64,
    pub user_id: Uuid,
    pub device_id: Uuid,
    pub operation: String,
    pub identity_key: String,
    #[serde(default)]
    pub signing_key: Option<String>,
    pub prev_hash: String,
    pub entry_hash: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct KeyTransparencyCheckpoint {
    pub seq: i64,
    pub head_hash: String,
    pub public_key: String,
    pub signature: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct KeyTransparencyResponse {
    pub entries: Vec<KeyTransparencyEntry>,
    pub checkpoint: KeyTransparencyCheckpoint,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OneTimeKeyView {
    pub key_id: String,
    pub public_key: String,
}

/// A peer's pre-key bundle for one of their active devices.
#[derive(Clone, Debug, Deserialize)]
pub struct DeviceBundle {
    pub device_id: Uuid,
    pub identity_key: String,
    pub one_time_key: OneTimeKeyView,
}

/// Bundles for every active device of a peer: Olm sessions are per device.
#[derive(Clone, Debug, Deserialize)]
pub struct PreKeyBundleResponse {
    pub devices: Vec<DeviceBundle>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ConversationSummary {
    pub id: Uuid,
    pub match_id: Uuid,
    pub peer: PeerSummary,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub last_message: Option<Message>,
    #[serde(default)]
    pub unread_count: i64,
    #[serde(default)]
    pub status: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ConversationListResponse {
    pub conversations: Vec<ConversationSummary>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MessageListResponse {
    pub messages: Vec<Message>,
    #[serde(default)]
    pub has_more: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RestrictionView {
    pub id: Uuid,
    pub action: String,
    pub reason: String,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RestrictionListResponse {
    pub restrictions: Vec<RestrictionView>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct BlockedUser {
    pub user_id: Uuid,
    pub blocked_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct BlockedUsersResponse {
    pub users: Vec<BlockedUser>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SafetySettings {
    pub require_mutual_interests: bool,
    pub paused_matching: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TrustedContact {
    pub id: Uuid,
    pub name: String,
    pub phone: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TrustedContactsResponse {
    pub contacts: Vec<TrustedContact>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReportAcknowledged {
    pub report_id: Uuid,
    pub status: String,
}

/// A running safety check-in, with the deadline the server computed.
#[derive(Clone, Debug, Deserialize)]
pub struct SafetyCheckIn {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub note: Option<String>,
    pub expected_by: DateTime<Utc>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SafetyCheckInsResponse {
    pub check_ins: Vec<SafetyCheckIn>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NotificationPreferences {
    pub matches: bool,
    pub messages: bool,
    pub safety: bool,
    pub social: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct DiscoverySession {
    pub id: Uuid,
    pub status: String,
    #[serde(default)]
    pub token: Option<String>,
}

/// `DecisionResponse` from the matching contract.
#[derive(Clone, Debug, Deserialize)]
pub struct DecisionResponse {
    pub status: String,
    #[serde(default)]
    pub match_id: Option<Uuid>,
}

pub fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}
