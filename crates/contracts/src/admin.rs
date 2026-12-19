//! Admin application contracts. The admin UI is server-rendered by the admin
//! service; these types are used by its API endpoints and tests.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdminRole {
    SuperAdmin,
    TrustSafetyAdmin,
    Moderator,
    SupportAgent,
    Auditor,
}

impl AdminRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SuperAdmin => "super_admin",
            Self::TrustSafetyAdmin => "trust_safety_admin",
            Self::Moderator => "moderator",
            Self::SupportAgent => "support_agent",
            Self::Auditor => "auditor",
        }
    }

    pub fn can_moderate(&self) -> bool {
        matches!(
            self,
            Self::SuperAdmin | Self::TrustSafetyAdmin | Self::Moderator
        )
    }

    pub fn can_administer(&self) -> bool {
        matches!(self, Self::SuperAdmin)
    }

    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Auditor | Self::SupportAgent)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminLoginRequest {
    pub email: String,
    pub password: String,
    /// Six digit second factor code.
    pub mfa_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminAccount {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: AdminRole,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModerationReport {
    pub id: Uuid,
    pub reporter_id: Uuid,
    pub target_user_id: Uuid,
    pub category: String,
    pub details: Option<String>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolution: Option<String>,
    /// Triage severity: low | medium | high | critical.
    pub severity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestrictionRequest {
    pub user_id: Uuid,
    /// "warn" | "restrict_matching" | "restrict_messaging" | "suspend" | "ban"
    pub action: String,
    pub reason: String,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveReportRequest {
    /// "dismissed" | "action_taken" | "escalated"
    pub resolution: String,
    pub notes: Option<String>,
    #[serde(default)]
    pub restriction: Option<RestrictionRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: Uuid,
    pub actor_id: Uuid,
    pub actor_email: String,
    pub action: String,
    pub target: Option<String>,
    pub details: serde_json::Value,
    pub created_at: DateTime<Utc>,
}
