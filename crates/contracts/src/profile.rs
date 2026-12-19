//! Profile, preferences and social-reward contracts.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub user_id: Uuid,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub interests: Vec<String>,
    pub languages: Vec<String>,
    pub visibility: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateProfileRequest {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub interests: Option<Vec<String>>,
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    /// "visible" | "hidden"
    #[serde(default)]
    pub visibility: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preferences {
    pub user_id: Uuid,
    pub looking_for: Vec<String>,
    pub age_min: i32,
    pub age_max: i32,
    pub discoverable: bool,
    pub languages: Vec<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatePreferencesRequest {
    #[serde(default)]
    pub looking_for: Option<Vec<String>>,
    #[serde(default)]
    pub age_min: Option<i32>,
    #[serde(default)]
    pub age_max: Option<i32>,
    #[serde(default)]
    pub discoverable: Option<bool>,
    #[serde(default)]
    pub languages: Option<Vec<String>>,
}

/// A peer profile as shown after a mutual tag. Never returned before consent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevealedProfile {
    pub user_id: Uuid,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub interests: Vec<String>,
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Badge {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserBadge {
    pub badge: Badge,
    pub awarded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub reward_badge: Option<String>,
    pub target: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestProgress {
    pub quest: Quest,
    pub progress: i32,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialSummary {
    pub badges: Vec<UserBadge>,
    pub quests: Vec<QuestProgress>,
    pub collectibles: Vec<String>,
}

/// Internal profile view used by peer services (matching reveal).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalProfileView {
    pub user_id: Uuid,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub interests: Vec<String>,
    pub languages: Vec<String>,
    pub age: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyProfileResponse {
    pub profile: Option<Profile>,
    pub preferences: Option<Preferences>,
    pub onboarding: crate::identity::OnboardingState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Interest {
    pub id: String,
    pub label: String,
    pub emoji: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterestCatalogResponse {
    pub interests: Vec<Interest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarUploadRequest {
    /// "image/png" | "image/jpeg" | "image/webp"
    pub mime: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarUploadResponse {
    pub avatar_url: String,
}

/// Internal social event emitted by other services (tag sent, match made,
/// conversation started) so quests and badges progress without coupling the
/// matching service to the profiles schema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternalSocialEvent {
    pub event: String,
}
