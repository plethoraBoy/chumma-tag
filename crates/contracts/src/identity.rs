//! Identity, OTP and session contracts.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestOtpRequest {
    pub phone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestOtpResponse {
    pub expires_in_seconds: i64,
    /// Present only in development builds of the API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dev_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyOtpRequest {
    pub phone: String,
    pub code: String,
    #[serde(default)]
    pub device_name: Option<String>,
    /// "android" | "ios" | "desktop" | "test"
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in_seconds: i64,
    pub token_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSummary {
    pub id: Uuid,
    pub phone_masked: String,
    pub adult_verified: bool,
    pub status: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OnboardingState {
    pub needs_birthdate: bool,
    pub needs_profile: bool,
    pub needs_interests: bool,
    pub needs_preferences: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyOtpResponse {
    pub user: UserSummary,
    pub onboarding: OnboardingState,
    pub tokens: AuthTokens,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogoutRequest {
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Revoke every session for the user, not only this one.
    #[serde(default)]
    pub all_sessions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetBirthdateRequest {
    pub birthdate: NaiveDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: Uuid,
    pub device_name: Option<String>,
    pub platform: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteAccountRequest {
    /// Must be exactly "DELETE".
    pub confirmation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeResponse {
    pub user: UserSummary,
    pub onboarding: OnboardingState,
}

/// Internal: an admin changing an account's platform status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalSetStatusRequest {
    /// "active" | "restricted" | "suspended" | "banned"
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub fn mask_phone(phone: &str) -> String {
    let digits: Vec<char> = phone.chars().collect();
    if digits.len() <= 4 {
        return "••••".into();
    }
    let visible = &digits[digits.len() - 2..];
    format!("••••{}", visible.iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_all_but_last_two_digits() {
        assert_eq!(mask_phone("+15550109999"), "••••99");
        assert_eq!(mask_phone("123"), "••••");
    }
}
