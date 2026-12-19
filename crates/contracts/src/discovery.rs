//! Proximity discovery contracts: sessions, rotating anonymous tokens and
//! anonymous encounter cards. No contract here ever carries a location.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverySessionStatus {
    Active,
    Paused,
    Stopped,
}

impl DiscoverySessionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartSessionRequest {
    /// Requested session length in minutes (bounded server side).
    #[serde(default)]
    pub duration_minutes: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverySession {
    pub id: Uuid,
    pub status: DiscoverySessionStatus,
    pub started_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Current rotating anonymous token to advertise over BLE.
    pub token: Option<String>,
    pub token_expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotateTokenResponse {
    pub token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEncounterRequest {
    /// Anonymous rotating token observed from the peer device.
    pub peer_token: String,
    /// Optional coarse signal strength; stored only for abuse scoring, never
    /// shown to users and never converted to a distance.
    #[serde(default)]
    pub rssi: Option<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncounterReportStatus {
    /// We saw them; waiting for their device to see us too.
    PendingPeer,
    /// Both sides observed each other; anonymous cards are available.
    Confirmed,
    /// Not an eligible encounter (duplicate, self, blocked, expired).
    Ignored,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncounterCard {
    pub card_id: Uuid,
    pub pair_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Interests both participants share (names only; revealing the
    /// intersection never identifies either person).
    pub shared_interests: Vec<String>,
    pub shared_languages: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEncounterResponse {
    pub status: EncounterReportStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<EncounterCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossedPathsResponse {
    pub cards: Vec<EncounterCard>,
}

/// Internal discovery view of an encounter pair, used by matching to
/// validate a Tag decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalPairView {
    pub id: Uuid,
    pub user_a: Uuid,
    pub user_b: Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    #[serde(default)]
    pub confirmed_at: Option<DateTime<Utc>>,
}
