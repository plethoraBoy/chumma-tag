//! Chat contracts.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Text,
    Image,
}

impl MessageKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageRequest {
    pub kind: MessageKind,
    #[serde(default)]
    pub body: Option<String>,
    /// Opaque Olm ciphertext. When present the server stores this and never
    /// sees plaintext.
    #[serde(default)]
    pub ciphertext: Option<String>,
    /// "pre_key" | "normal" for encrypted messages.
    #[serde(default)]
    pub message_type: Option<String>,
    /// The sending device. Required for encrypted messages so recipients know
    /// which device (Olm session) produced the ciphertext.
    #[serde(default)]
    pub device_id: Option<Uuid>,
    /// Per-recipient-device ciphertexts for multi-device fan-out. When present,
    /// `ciphertext`/`message_type` must be empty.
    #[serde(default)]
    pub envelopes: Vec<DeviceEnvelope>,
    #[serde(default)]
    pub attachment_id: Option<Uuid>,
}

/// One encrypted copy of a message for a specific recipient device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceEnvelope {
    pub recipient_device_id: Uuid,
    pub ciphertext: String,
    /// "pre_key" | "normal"
    pub message_type: String,
}

/// A stored envelope as returned to its recipient's devices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub recipient_device_id: Uuid,
    pub ciphertext: String,
    pub message_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub sender_id: Uuid,
    pub kind: String,
    pub body: String,
    #[serde(default)]
    pub attachment_id: Option<Uuid>,
    #[serde(default)]
    pub attachment_url: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub delivered_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub read_at: Option<DateTime<Utc>>,
    /// Opaque ciphertext for encrypted messages (None on legacy plaintext).
    #[serde(default)]
    pub ciphertext: Option<String>,
    #[serde(default)]
    pub message_type: Option<String>,
    /// The device that produced the ciphertext (public identifier only).
    #[serde(default)]
    pub sender_device_id: Option<Uuid>,
    /// Per-device ciphertexts addressed to the reader's own devices.
    #[serde(default)]
    pub envelopes: Vec<MessageEnvelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: Uuid,
    pub match_id: Uuid,
    pub peer: PeerSummary,
    #[serde(default)]
    pub last_message: Option<Message>,
    pub unread_count: i64,
    pub updated_at: DateTime<Utc>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerSummary {
    pub user_id: Uuid,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationListResponse {
    pub conversations: Vec<ConversationSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageListResponse {
    pub messages: Vec<Message>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkReadRequest {
    pub message_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationStartersResponse {
    pub starters: Vec<ConversationStarter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationStarter {
    pub category: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentUploadResponse {
    pub attachment_id: Uuid,
    pub url: String,
    pub mime: String,
    pub size: i64,
}

/// Server → client events on the chat WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatServerEvent {
    Ready {
        user_id: Uuid,
    },
    Message {
        message: Box<Message>,
    },
    Read {
        conversation_id: Uuid,
        message_id: Uuid,
        reader_id: Uuid,
    },
    ConversationClosed {
        conversation_id: Uuid,
    },
    Error {
        message: String,
    },
    Pong,
}

/// Client → server events on the chat WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatClientEvent {
    Ping,
    MarkRead {
        conversation_id: Uuid,
        message_id: Uuid,
    },
}

/// Internal contract: matching tells chat to open a conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalCreateConversationRequest {
    pub match_id: Uuid,
    pub user_a: Uuid,
    pub user_b: Uuid,
}

/// A device's public identity key plus public one-time keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceKeyUpload {
    pub device_id: Uuid,
    pub identity_key: String,
    /// Ed25519 signing key that proves this device holds its identity. Used
    /// to verify approval of later devices; never rotated.
    #[serde(default)]
    pub signing_key: String,
    #[serde(default)]
    pub one_time_keys: Vec<OneTimeKeyUpload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneTimeKeyUpload {
    pub key_id: String,
    pub public_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceKeysResponse {
    pub device_id: Uuid,
    pub identity_key: String,
    pub one_time_keys_available: i64,
    /// `"approved"` or `"pending_approval"`: a second device must be approved
    /// by an existing device before peers can see or encrypt to it.
    #[serde(default = "device_status_approved")]
    pub status: String,
}

pub fn device_status_approved() -> String {
    "approved".to_string()
}

pub fn device_status_pending() -> String {
    "pending_approval".to_string()
}

/// Canonical statement an existing device signs to approve a new one. The
/// server rebuilds it from stored values, so a signature cannot be replayed
/// for another device or account.
pub fn device_approval_message(user_id: Uuid, device_id: Uuid, identity_key: &str) -> String {
    format!("chummatag-device-approval:v1:{user_id}:{device_id}:{identity_key}")
}

/// An approval of a pending device, signed by one of the account's existing
/// devices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceApprovalRequest {
    pub approver_device_id: Uuid,
    /// Base64 Ed25519 signature over [`device_approval_message`].
    pub signature: String,
}

/// Canonical statement signed to set or change the account's approval PIN.
pub fn approval_pin_message(user_id: Uuid, device_id: Uuid, new_pin: &str) -> String {
    format!("chummatag-approval-pin:v1:{user_id}:{device_id}:{new_pin}")
}

/// Set or change the approval PIN. When no PIN exists (or `current_pin` is not
/// given) a signature from an approved device is required, so a stolen token
/// alone cannot replace the PIN.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetApprovalPinRequest {
    pub device_id: Uuid,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub current_pin: String,
    pub new_pin: String,
}

/// Approve a pending device by proving knowledge of the approval PIN.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinApprovalRequest {
    pub pin: String,
}

// ---------------------------------------------------------------------------
// Device key transparency (append-only log with signed checkpoints)
// ---------------------------------------------------------------------------

/// One entry of the append-only device key log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyTransparencyEntry {
    pub seq: i64,
    pub user_id: Uuid,
    pub device_id: Uuid,
    /// `register`, `approve` or `revoke`.
    pub operation: String,
    pub identity_key: String,
    #[serde(default)]
    pub signing_key: Option<String>,
    pub recorded_at: DateTime<Utc>,
    /// Hex hash of the previous entry (zeros for the first).
    pub prev_hash: String,
    /// Hex hash committing to `prev_hash` and this entry's contents.
    pub entry_hash: String,
}

/// Signed statement of the log head. A client that pinned an older head
/// verifies the chain up to this one, so a backend cannot rewrite history
/// without a detectable change of hash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyTransparencyCheckpoint {
    pub seq: i64,
    pub head_hash: String,
    pub signed_at: DateTime<Utc>,
    /// Hex Ed25519 public key of the checkpoint signer (pinned by clients).
    pub public_key: String,
    /// Hex Ed25519 signature over [`transparency_checkpoint_message`].
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyTransparencyResponse {
    pub entries: Vec<KeyTransparencyEntry>,
    pub checkpoint: KeyTransparencyCheckpoint,
}

/// Canonical checkpoint statement, signed by the server and verified by
/// clients.
pub fn transparency_checkpoint_message(seq: i64, head_hash: &str) -> String {
    format!("chummatag-transparency-checkpoint:v1:{seq}:{head_hash}")
}

/// What a peer needs to open an outbound Olm session with one device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceBundle {
    pub device_id: Uuid,
    pub identity_key: String,
    pub one_time_key: OneTimeKeyUpload,
}

/// Bundles for every active device of a user: Olm sessions are per device, so
/// a sender needs one bundle per recipient device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreKeyBundleResponse {
    pub devices: Vec<DeviceBundle>,
}

/// A user's device and its public identity key. Revoked devices stay listed
/// (with `revoked_at` set) so old messages can still be attributed and key
/// changes are visible to the peer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceView {
    pub device_id: Uuid,
    pub identity_key: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub revoked_at: Option<DateTime<Utc>>,
    /// Set once an existing device (or the first-device bootstrap) approved it.
    #[serde(default)]
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceListResponse {
    pub devices: Vec<DeviceView>,
    /// Whether the account has an approval PIN (only meaningful for the
    /// owner's own list).
    #[serde(default)]
    pub approval_pin_set: bool,
}

/// Internal: the participants of a conversation, so another service can
/// validate a client-supplied conversation id without touching chat's schema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalConversationMembers {
    pub conversation_id: Uuid,
    pub user_ids: Vec<Uuid>,
}
