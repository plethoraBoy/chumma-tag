//! Trust & safety contracts.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockRequest {
    pub user_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedUser {
    pub user_id: Uuid,
    pub blocked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedUsersResponse {
    pub users: Vec<BlockedUser>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportCategory {
    Harassment,
    SexualHarassment,
    Stalking,
    Threats,
    Blackmail,
    Impersonation,
    FakeAccount,
    HateSpeech,
    PhysicalThreats,
    UnwantedSexualContent,
    Ncii,
    Doxxing,
    Fraud,
    Scam,
    RepeatedUnwantedContact,
    CircumventingBlocks,
    Underage,
    SafetyConcern,
    InappropriateContent,
    Spam,
    Other,
}

impl ReportCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Harassment => "harassment",
            Self::SexualHarassment => "sexual_harassment",
            Self::Stalking => "stalking",
            Self::Threats => "threats",
            Self::Blackmail => "blackmail",
            Self::Impersonation => "impersonation",
            Self::FakeAccount => "fake_account",
            Self::HateSpeech => "hate_speech",
            Self::PhysicalThreats => "physical_threats",
            Self::UnwantedSexualContent => "unwanted_sexual_content",
            Self::Ncii => "ncii",
            Self::Doxxing => "doxxing",
            Self::Fraud => "fraud",
            Self::Scam => "scam",
            Self::RepeatedUnwantedContact => "repeated_unwanted_contact",
            Self::CircumventingBlocks => "circumventing_blocks",
            Self::Underage => "underage",
            Self::SafetyConcern => "safety_concern",
            Self::InappropriateContent => "inappropriate_content",
            Self::Spam => "spam",
            Self::Other => "other",
        }
    }

    /// Initial severity for triage. This is a starting point for human
    /// review, never an automatic verdict or ban.
    pub fn severity(&self) -> ReportSeverity {
        match self {
            Self::Other | Self::InappropriateContent | Self::Spam => ReportSeverity::Low,
            Self::Harassment
            | Self::Impersonation
            | Self::FakeAccount
            | Self::HateSpeech
            | Self::RepeatedUnwantedContact
            | Self::SafetyConcern => ReportSeverity::Medium,
            Self::SexualHarassment
            | Self::Stalking
            | Self::Threats
            | Self::Blackmail
            | Self::UnwantedSexualContent
            | Self::Doxxing
            | Self::Fraud
            | Self::Scam
            | Self::CircumventingBlocks => ReportSeverity::High,
            Self::PhysicalThreats | Self::Ncii | Self::Underage => ReportSeverity::Critical,
        }
    }
}

/// Triage urgency attached to a report. Critical incidents go to the front of
/// the queue but still require human review before enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportSeverity {
    Low,
    Medium,
    High,
    Critical,
}

impl ReportSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportRequest {
    pub target_user_id: Uuid,
    pub category: ReportCategory,
    #[serde(default)]
    pub details: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportAcknowledged {
    pub report_id: Uuid,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetySettings {
    pub user_id: Uuid,
    pub require_mutual_interests: bool,
    pub paused_matching: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateSafetySettingsRequest {
    #[serde(default)]
    pub require_mutual_interests: Option<bool>,
    #[serde(default)]
    pub paused_matching: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppointmentRequest {
    pub user_id: Uuid,
}

/// Answer to "is there any block between these two users?".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockCheckResponse {
    pub blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppealRequest {
    pub restriction_id: Uuid,
    pub explanation: String,
}

/// One restriction as shown to the affected user and to admins.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestrictionView {
    pub id: Uuid,
    pub user_id: Uuid,
    pub action: String,
    pub reason: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// One appeal as shown to the affected user and to admins.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppealView {
    pub id: Uuid,
    pub restriction_id: Uuid,
    pub user_id: Uuid,
    pub explanation: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolver_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestrictionListResponse {
    pub restrictions: Vec<RestrictionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppealListResponse {
    pub appeals: Vec<AppealView>,
}

/// Internal: close any active connection between two users (after a block).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockPairRequest {
    pub user_a: Uuid,
    pub user_b: Uuid,
}

/// Internal admin moderation: resolve a report, optionally restricting the
/// target user in the same operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveReportAdminRequest {
    pub resolver_id: Uuid,
    /// "dismissed" | "action_taken" | "escalated"
    pub resolution: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub restriction: Option<crate::admin::RestrictionRequest>,
}

/// Internal admin moderation: create a restriction directly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRestrictionAdminRequest {
    pub created_by: Uuid,
    pub user_id: Uuid,
    /// "warn" | "restrict_matching" | "restrict_messaging" | "suspend" | "ban"
    pub action: String,
    pub reason: String,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

/// Internal admin moderation: resolve an appeal. Accepting it revokes the
/// underlying restriction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveAppealAdminRequest {
    pub resolver_id: Uuid,
    /// "accepted" | "rejected"
    pub status: String,
}

/// A report as its own reporter may see it: no moderation notes, no evidence
/// details, no reporter identity beyond their own.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyReportView {
    pub id: Uuid,
    pub category: String,
    pub severity: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyReportsResponse {
    pub reports: Vec<MyReportView>,
}

/// User-submitted evidence for their own report. The client has decrypted the
/// selected messages locally and explicitly consented to sharing them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSubmitRequest {
    pub mime: String,
    pub data_base64: String,
    /// Must be true: the user confirmed the disclosure.
    pub consent_shared: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSubmitted {
    pub evidence_id: Uuid,
    pub sha256: String,
}

/// Evidence metadata as a moderator may see it. The bytes are fetched
/// separately, and every fetch is written to the chain of custody.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEvidenceView {
    pub id: Uuid,
    pub report_id: Uuid,
    pub submitted_by: Uuid,
    pub mime: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}

/// Register a legal hold (preserve data past ordinary retention).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegalHoldRequest {
    pub user_id: Uuid,
    pub reason: String,
    #[serde(default)]
    pub case_reference: Option<String>,
    pub created_by: Uuid,
}

/// Register a law enforcement or authority request. Nothing is disclosed by
/// registering it; disclosure is a separate, documented decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LawEnforcementRequestInput {
    pub authority: String,
    pub reference: String,
    pub scope: String,
    #[serde(default)]
    pub legal_basis: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LawEnforcementRequestView {
    pub id: Uuid,
    pub authority: String,
    pub reference: String,
    pub scope: String,
    pub status: String,
    pub received_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// ---------------------------------------------------------------------------
// Trusted contacts and safety check-ins
// ---------------------------------------------------------------------------

/// A trusted contact is a person outside ChummaTag the user nominates to be
/// alerted when a safety check-in is missed. Only the owner ever sees these
/// details; alert delivery is a separate notifications step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedContact {
    pub id: Uuid,
    pub name: String,
    pub phone: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedContactsResponse {
    pub contacts: Vec<TrustedContact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddTrustedContactRequest {
    pub name: String,
    pub phone: String,
}

/// A safety check-in: the user is expected to confirm they are safe by
/// `expected_by`. The server owns the deadline and derives "overdue" from its
/// own clock, never the client's.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyCheckIn {
    pub id: Uuid,
    pub conversation_id: Uuid,
    #[serde(default)]
    pub note: Option<String>,
    pub expected_by: DateTime<Utc>,
    /// "active" | "overdue" | "safe" | "cancelled"
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyCheckInsResponse {
    pub check_ins: Vec<SafetyCheckIn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartCheckInRequest {
    pub conversation_id: Uuid,
    /// Minutes until the check-in is due (5..=1440).
    pub duration_minutes: i32,
    #[serde(default)]
    pub note: Option<String>,
}

/// "safe" or "cancelled".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveCheckInRequest {
    pub status: String,
}
