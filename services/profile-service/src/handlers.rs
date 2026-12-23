//! Profile handlers.

use std::path::PathBuf;

use axum::extract::{Path, Query, State};
use axum::Json;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde_json::json;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{
    validation::{self, ValidationCode, ValidationIssue},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    AvatarUploadRequest, AvatarUploadResponse, Badge, InterestCatalogResponse, InternalProfileView,
    InternalSocialEvent, MyProfileResponse, OnboardingState, Preferences, Profile, Quest,
    QuestProgress, SocialSummary, UpdatePreferencesRequest, UpdateProfileRequest, UserBadge,
};

use crate::catalog;
use crate::AppState;

const MAX_INTERESTS: usize = 10;
const MAX_LANGUAGES: usize = 6;
const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;

/// Raw row from `profiles.profiles`.
type ProfileRow = (
    Uuid,
    String,
    String,
    Option<String>,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
);

/// Raw row from `profiles.user_preferences`.
type PreferencesRow = (
    Uuid,
    Vec<String>,
    i32,
    i32,
    bool,
    Vec<String>,
    DateTime<Utc>,
);

/// A quest joined with this user's completion state.
type QuestProgressRow = (
    String,
    String,
    String,
    Option<String>,
    i32,
    i32,
    Option<DateTime<Utc>>,
);

fn validate_display_name(raw: &str) -> Result<String, ApiError> {
    Ok(validation::validate_display_name(raw)?)
}

fn validate_bio(raw: &str) -> Result<String, ApiError> {
    Ok(validation::validate_bio(raw)?)
}

fn validate_avatar_url(raw: &str) -> Result<Option<String>, ApiError> {
    let value = raw.trim();
    if value.is_empty() {
        // An empty string clears the avatar.
        return Ok(None);
    }
    let Some(name) = value.strip_prefix("/media/avatars/") else {
        return Err(ValidationIssue::new(
            ValidationCode::UnsupportedValue,
            "avatar_url must be a server-issued /media/avatars/ path",
        )
        .into());
    };
    if name.is_empty()
        || name.len() > 120
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(ValidationIssue::new(
            ValidationCode::InvalidFormat,
            "avatar_url is not a valid media path",
        )
        .into());
    }
    Ok(Some(format!("/media/avatars/{name}")))
}

fn validate_interests(list: &[String]) -> Result<Vec<String>, ApiError> {
    if list.len() > MAX_INTERESTS {
        return Err(ApiError::unprocessable(format!(
            "pick at most {MAX_INTERESTS} interests"
        )));
    }
    let mut out = Vec::new();
    for item in list {
        let id = item.trim().to_ascii_lowercase();
        if !catalog::is_known_interest(&id) {
            return Err(ApiError::unprocessable(format!(
                "unknown interest '{item}'"
            )));
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn validate_languages(list: &[String]) -> Result<Vec<String>, ApiError> {
    if list.len() > MAX_LANGUAGES {
        return Err(ApiError::unprocessable(format!(
            "at most {MAX_LANGUAGES} languages"
        )));
    }
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let lang = validation::validate_language_tag(item)?;
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&lang))
        {
            out.push(lang);
        }
    }
    Ok(out)
}

async fn load_profile(pool: &sqlx::PgPool, user_id: Uuid) -> ApiResult<Option<Profile>> {
    let row: Option<ProfileRow> = sqlx::query_as(
        "SELECT user_id, display_name, bio, avatar_url, visibility, created_at, updated_at
             FROM profiles.profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let Some((user_id, display_name, bio, avatar_url, visibility, created_at, updated_at)) = row
    else {
        return Ok(None);
    };
    let interests: Vec<String> = sqlx::query_scalar(
        "SELECT interest FROM profiles.profile_interests WHERE user_id = $1 ORDER BY interest",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let languages: Vec<String> =
        sqlx::query_scalar("SELECT languages FROM profiles.user_preferences WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?
            .unwrap_or_default();
    Ok(Some(Profile {
        user_id,
        display_name,
        bio,
        avatar_url,
        interests,
        languages,
        visibility,
        created_at,
        updated_at,
    }))
}

async fn load_preferences(pool: &sqlx::PgPool, user_id: Uuid) -> ApiResult<Option<Preferences>> {
    let row: Option<PreferencesRow> = sqlx::query_as(
        "SELECT user_id, looking_for, age_min, age_max, discoverable, languages, updated_at
             FROM profiles.user_preferences WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(user_id, looking_for, age_min, age_max, discoverable, languages, updated_at)| {
            Preferences {
                user_id,
                looking_for,
                age_min,
                age_max,
                discoverable,
                languages,
                updated_at,
            }
        },
    ))
}

pub async fn interest_catalog() -> Json<InterestCatalogResponse> {
    Json(InterestCatalogResponse {
        interests: catalog::interest_catalog(),
    })
}

pub async fn get_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<MyProfileResponse>> {
    let profile = load_profile(&state.pool, user.user_id).await?;
    let preferences = load_preferences(&state.pool, user.user_id).await?;
    let onboarding = OnboardingState {
        needs_birthdate: false,
        needs_profile: profile.is_none(),
        needs_interests: profile
            .as_ref()
            .map(|p| p.interests.is_empty())
            .unwrap_or(true),
        needs_preferences: preferences.is_none(),
    };
    Ok(Json(MyProfileResponse {
        profile,
        preferences,
        onboarding,
    }))
}

pub async fn update_me(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<UpdateProfileRequest>,
) -> ApiResult<Json<MyProfileResponse>> {
    validation::cross::require_any_update(&[
        ("display_name", body.display_name.is_some()),
        ("bio", body.bio.is_some()),
        ("avatar_url", body.avatar_url.is_some()),
        ("interests", body.interests.is_some()),
        ("languages", body.languages.is_some()),
        ("visibility", body.visibility.is_some()),
    ])?;
    let mut tx = state.pool.begin().await?;

    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM profiles.profiles WHERE user_id = $1)")
            .bind(user.user_id)
            .fetch_one(&mut *tx)
            .await?;

    if !exists {
        let name = body.display_name.as_deref().ok_or_else(|| {
            ApiError::unprocessable("display name is required to create a profile")
        })?;
        let name = validate_display_name(name)?;
        sqlx::query("INSERT INTO profiles.profiles (user_id, display_name) VALUES ($1, $2)")
            .bind(user.user_id)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
    }

    if let Some(name) = &body.display_name {
        let name = validate_display_name(name)?;
        sqlx::query(
            "UPDATE profiles.profiles SET display_name = $1, updated_at = now() WHERE user_id = $2",
        )
        .bind(name)
        .bind(user.user_id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(bio) = &body.bio {
        let bio = validate_bio(bio)?;
        sqlx::query("UPDATE profiles.profiles SET bio = $1, updated_at = now() WHERE user_id = $2")
            .bind(bio)
            .bind(user.user_id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(avatar) = &body.avatar_url {
        let avatar = validate_avatar_url(avatar)?;
        sqlx::query(
            "UPDATE profiles.profiles SET avatar_url = $1, updated_at = now() WHERE user_id = $2",
        )
        .bind(avatar)
        .bind(user.user_id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(visibility) = &body.visibility {
        if !matches!(visibility.as_str(), "visible" | "hidden") {
            return Err(ApiError::unprocessable(
                "visibility must be 'visible' or 'hidden'",
            ));
        }
        sqlx::query(
            "UPDATE profiles.profiles SET visibility = $1, updated_at = now() WHERE user_id = $2",
        )
        .bind(visibility)
        .bind(user.user_id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(interests) = &body.interests {
        let interests = validate_interests(interests)?;
        sqlx::query("DELETE FROM profiles.profile_interests WHERE user_id = $1")
            .bind(user.user_id)
            .execute(&mut *tx)
            .await?;
        for interest in interests {
            sqlx::query(
                "INSERT INTO profiles.profile_interests (user_id, interest) VALUES ($1, $2)",
            )
            .bind(user.user_id)
            .bind(interest)
            .execute(&mut *tx)
            .await?;
        }
    }
    if let Some(languages) = &body.languages {
        let languages = validate_languages(languages)?;
        sqlx::query(
            "INSERT INTO profiles.user_preferences (user_id, languages) VALUES ($1, $2)
             ON CONFLICT (user_id) DO UPDATE SET languages = $2, updated_at = now()",
        )
        .bind(user.user_id)
        .bind(&languages)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    get_me(State(state), user).await
}

pub async fn get_preferences(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Option<Preferences>>> {
    Ok(Json(load_preferences(&state.pool, user.user_id).await?))
}

pub async fn update_preferences(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<UpdatePreferencesRequest>,
) -> ApiResult<Json<Preferences>> {
    validation::cross::require_any_update(&[
        ("looking_for", body.looking_for.is_some()),
        ("age_min", body.age_min.is_some()),
        ("age_max", body.age_max.is_some()),
        ("discoverable", body.discoverable.is_some()),
        ("languages", body.languages.is_some()),
    ])?;
    if let Some(looking_for) = &body.looking_for {
        if looking_for
            .iter()
            .any(|l| !catalog::LOOKING_FOR.contains(&l.as_str()))
        {
            return Err(ApiError::unprocessable("unknown looking_for option"));
        }
    }
    // Cross-field: validate the effective range, taking the stored values for
    // whichever end was not sent.
    let current = load_preferences(&state.pool, user.user_id).await?;
    let effective_min = body
        .age_min
        .or(current.as_ref().map(|p| p.age_min))
        .unwrap_or(18);
    let effective_max = body
        .age_max
        .or(current.as_ref().map(|p| p.age_max))
        .unwrap_or(99);
    validation::cross::age_range(effective_min, effective_max)?;
    let languages = match &body.languages {
        Some(list) => Some(validate_languages(list)?),
        None => None,
    };

    sqlx::query("INSERT INTO profiles.user_preferences (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING")
        .bind(user.user_id)
        .execute(&state.pool)
        .await?;
    let updated: (
        Uuid,
        Vec<String>,
        i32,
        i32,
        bool,
        Vec<String>,
        DateTime<Utc>,
    ) = sqlx::query_as(
        "UPDATE profiles.user_preferences SET
            looking_for = COALESCE($2, looking_for),
            age_min = COALESCE($3, age_min),
            age_max = COALESCE($4, age_max),
            discoverable = COALESCE($5, discoverable),
            languages = COALESCE($6, languages),
            updated_at = now()
         WHERE user_id = $1
         RETURNING user_id, looking_for, age_min, age_max, discoverable, languages, updated_at",
    )
    .bind(user.user_id)
    .bind(body.looking_for)
    .bind(body.age_min)
    .bind(body.age_max)
    .bind(body.discoverable)
    .bind(languages)
    .fetch_one(&state.pool)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23514") => {
            ApiError::unprocessable("age_min must not exceed age_max")
        }
        _ => ApiError::from(err),
    })?;
    Ok(Json(Preferences {
        user_id: updated.0,
        looking_for: updated.1,
        age_min: updated.2,
        age_max: updated.3,
        discoverable: updated.4,
        languages: updated.5,
        updated_at: updated.6,
    }))
}

pub async fn upload_avatar(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<AvatarUploadRequest>,
) -> ApiResult<Json<AvatarUploadResponse>> {
    let ext = match body.mime.as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => return Err(ApiError::unprocessable("avatar must be png, jpeg or webp")),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body.data_base64.trim())
        .map_err(|_| ApiError::bad_request("data_base64 is not valid base64"))?;
    // The declared type must match the actual bytes (magic numbers), so a
    // renamed HTML file can never be stored and served as an avatar.
    validation::media::validate_image(&body.mime, &bytes, MAX_AVATAR_BYTES)?;

    let dir = PathBuf::from(&state.settings.uploads_dir).join("avatars");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;
    let filename = format!("{}-{}.{}", user.user_id, Utc::now().timestamp_millis(), ext);
    tokio::fs::write(dir.join(&filename), &bytes)
        .await
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;

    let url = format!("/media/avatars/{filename}");
    sqlx::query(
        "UPDATE profiles.profiles SET avatar_url = $1, updated_at = now() WHERE user_id = $2",
    )
    .bind(&url)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    Ok(Json(AvatarUploadResponse { avatar_url: url }))
}

pub async fn social_summary(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<SocialSummary>> {
    let rows: Vec<(String, String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT b.id, b.name, b.description, b.icon, ub.awarded_at
         FROM profiles.user_badges ub JOIN profiles.badges b ON b.id = ub.badge_id
         WHERE ub.user_id = $1 ORDER BY ub.awarded_at DESC",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let badges = rows
        .into_iter()
        .map(|(id, name, description, icon, awarded_at)| UserBadge {
            badge: Badge {
                id,
                name,
                description,
                icon,
            },
            awarded_at,
        })
        .collect();

    let rows: Vec<QuestProgressRow> = sqlx::query_as(
        "SELECT q.id, q.name, q.description, q.reward_badge, q.target,
                    COALESCE(qc.progress, 0), qc.completed_at
             FROM profiles.quests q
             LEFT JOIN profiles.quest_completions qc ON qc.quest_id = q.id AND qc.user_id = $1
             ORDER BY q.id",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let quests = rows
        .into_iter()
        .map(
            |(id, name, description, reward_badge, target, progress, completed_at)| QuestProgress {
                quest: Quest {
                    id,
                    name,
                    description,
                    reward_badge,
                    target,
                },
                progress,
                completed_at,
            },
        )
        .collect();

    let collectibles: Vec<String> = sqlx::query_scalar(
        "SELECT collectible FROM profiles.user_collectibles WHERE user_id = $1 ORDER BY earned_at",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(SocialSummary {
        badges,
        quests,
        collectibles,
    }))
}

pub async fn delete_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<serde_json::Value>> {
    purge_user(&state, user.user_id).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn purge_user(state: &AppState, user_id: Uuid) -> ApiResult<()> {
    let mut tx = state.pool.begin().await?;
    // Avatar files are user media too; collect the URLs before the rows go.
    let avatars: Vec<String> = sqlx::query_scalar(
        "SELECT avatar_url FROM profiles.profiles
         WHERE user_id = $1 AND avatar_url IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM profiles.profiles WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM profiles.user_badges WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM profiles.quest_completions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM profiles.user_collectibles WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    for url in avatars {
        let Some(name) = url.rsplit('/').next() else {
            continue;
        };
        if name.is_empty() || name.contains("..") || name.contains(['/', '\\']) {
            tracing::warn!("refusing to delete a suspicious avatar path");
            continue;
        }
        let file = std::path::PathBuf::from(&state.settings.uploads_dir)
            .join("avatars")
            .join(name);
        match tokio::fs::remove_file(&file).await {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(error = %err, "avatar file removal failed"),
        }
    }
    Ok(())
}

pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    purge_user(&state, user_id).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn internal_profile(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<InternalProfileView>> {
    let profile = load_profile(&state.pool, user_id)
        .await?
        .ok_or_else(|| ApiError::not_found("profile not found"))?;
    // Hidden profiles reveal only the minimum after a mutual tag.
    let hidden = profile.visibility == "hidden";
    Ok(Json(InternalProfileView {
        user_id: profile.user_id,
        display_name: profile.display_name,
        bio: if hidden { String::new() } else { profile.bio },
        avatar_url: if hidden { None } else { profile.avatar_url },
        interests: profile.interests,
        languages: profile.languages,
        age: None, // birthdate stays private in the identity schema
    }))
}

/// Internal: the discovery service reads a person's chosen age range so two
/// people only see each other when each is inside the other's range.
pub async fn internal_preferences(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<Option<Preferences>>> {
    Ok(Json(load_preferences(&state.pool, user_id).await?))
}

/// Intersection of two lists, keeping the left list's order.
fn shared_items(left: &[String], right: &[String]) -> Vec<String> {
    left.iter()
        .filter(|item| right.contains(item))
        .cloned()
        .collect()
}

/// Internal: shared interests and languages for an encounter card. These are
/// intersections only, so they never identify either person.
pub async fn internal_hints(
    State(state): State<AppState>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<serde_json::Value>> {
    let users = query.get("users").map(String::as_str).unwrap_or_default();
    let parts: Vec<&str> = users
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let [a, b] = parts.as_slice() else {
        return Err(ApiError::bad_request(
            "users must be exactly two comma-separated ids",
        ));
    };
    let (Ok(a), Ok(b)) = (Uuid::parse_str(a), Uuid::parse_str(b)) else {
        return Err(ApiError::bad_request(
            "users must be two comma-separated ids",
        ));
    };
    let empty = json!({ "shared_interests": [], "shared_languages": [] });
    let (Some(first), Some(second)) = (
        load_profile(&state.pool, a).await?,
        load_profile(&state.pool, b).await?,
    ) else {
        return Ok(Json(empty));
    };
    Ok(Json(json!({
        "shared_interests": shared_items(&first.interests, &second.interests),
        "shared_languages": shared_items(&first.languages, &second.languages),
    })))
}

pub async fn internal_social_event(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
    ApiJson(body): ApiJson<InternalSocialEvent>,
) -> ApiResult<Json<serde_json::Value>> {
    let (badge, quest) = match body.event.as_str() {
        "first_tag" => (Some("first-tag"), Some("first-tag")),
        "first_match" => (Some("first-match"), Some("first-match")),
        "conversation_reply" => (Some("first-friend"), None),
        "good_neighbor" => (Some("good-neighbor"), None),
        other => {
            return Err(ApiError::unprocessable(format!(
                "unknown social event '{other}'"
            )))
        }
    };
    if let Some(badge) = badge {
        sqlx::query(
            "INSERT INTO profiles.user_badges (user_id, badge_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(user_id)
        .bind(badge)
        .execute(&state.pool)
        .await?;
    }
    if let Some(quest_id) = quest {
        progress_quest(&state.pool, user_id, quest_id).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn progress_quest(pool: &sqlx::PgPool, user_id: Uuid, quest_id: &str) -> ApiResult<()> {
    let row: Option<(i32, i32, Option<String>)> = sqlx::query_as(
        "SELECT q.target, COALESCE(qc.progress, 0), q.reward_badge
         FROM profiles.quests q
         LEFT JOIN profiles.quest_completions qc ON qc.quest_id = q.id AND qc.user_id = $1
         WHERE q.id = $2",
    )
    .bind(user_id)
    .bind(quest_id)
    .fetch_optional(pool)
    .await?;
    let Some((target, progress, reward)) = row else {
        return Ok(());
    };
    let new_progress = (progress + 1).min(target);
    let completed = new_progress >= target;
    sqlx::query(
        "INSERT INTO profiles.quest_completions (user_id, quest_id, progress, completed_at)
         VALUES ($1, $2, $3, CASE WHEN $4 THEN now() END)
         ON CONFLICT (user_id, quest_id) DO UPDATE
         SET progress = $3, completed_at = COALESCE(profiles.quest_completions.completed_at,
                                                   CASE WHEN $4 THEN now() END),
             updated_at = now()",
    )
    .bind(user_id)
    .bind(quest_id)
    .bind(new_progress)
    .bind(completed)
    .execute(pool)
    .await?;
    if completed {
        if let Some(reward) = reward {
            sqlx::query(
                "INSERT INTO profiles.user_badges (user_id, badge_id) VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(user_id)
            .bind(reward)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_items_keeps_the_left_order_and_drops_the_rest() {
        let left = vec![
            "Coffee".to_string(),
            "Music".to_string(),
            "Films".to_string(),
        ];
        let right = vec!["Films".to_string(), "Coffee".to_string()];
        assert_eq!(shared_items(&left, &right), vec!["Coffee", "Films"]);
        assert!(shared_items(&left, &[]).is_empty());
    }
}
