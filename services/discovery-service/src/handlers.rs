//! Discovery handlers: Chumma Mode sessions, epoch-rotating anonymous tokens
//! and mutually-observed encounter pairs.

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{epoch_minute, ApiError, ApiJson, ApiResult};
use chummatag_contracts::{
    CrossedPathsResponse, DiscoverySession, DiscoverySessionStatus, EncounterCard,
    EncounterReportStatus, ReportEncounterRequest, ReportEncounterResponse, RotateTokenResponse,
    StartSessionRequest,
};

use crate::AppState;

type HmacSha256 = Hmac<Sha256>;

const TOKEN_VERSION: &str = "ct1";
const MAX_DURATION_MINUTES: i64 = 180;
const MIN_DURATION_MINUTES: i64 = 5;
const ENCOUNTERS_PER_HOUR: i64 = 30;

/// Columns shared by session queries: `id, status, started_at, expires_at, secret`.
type SessionQueryRow = (Uuid, String, DateTime<Utc>, DateTime<Utc>, String);

/// A rotating encounter token joined with its owning session.
type PeerTokenRow = (Uuid, Uuid, DateTime<Utc>, String, DateTime<Utc>);

/// A confirmed encounter pair with the columns needed to build a card.
type CrossedPairRow = (
    Uuid,
    Uuid,
    Uuid,
    Uuid,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
    DateTime<Utc>,
);

/// An encounter pair returned by the internal pair lookup.
type PairDetailRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

fn random_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Deterministic per-epoch anonymous token. Rotating every epoch means a
/// static observer cannot follow a device for long, and the secret never
/// leaves the server.
fn derive_token(secret_hex: &str, epoch: i64) -> String {
    let key = hex::decode(secret_hex).unwrap_or_default();
    let mut mac = HmacSha256::new_from_slice(&key).expect("hmac accepts any key length");
    mac.update(format!("chummatag-encounter-v1:{epoch}").as_bytes());
    let digest = mac.finalize().into_bytes();
    format!("{TOKEN_VERSION}{}", hex::encode(&digest[..16]))
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.trim().to_ascii_lowercase().as_bytes()))
}

fn valid_token_shape(token: &str) -> bool {
    let t = token.trim().to_ascii_lowercase();
    t.len() == TOKEN_VERSION.len() + 32
        && t.starts_with(TOKEN_VERSION)
        && t[TOKEN_VERSION.len()..]
            .chars()
            .all(|c| c.is_ascii_hexdigit())
}

struct SessionRow {
    id: Uuid,
    status: String,
    started_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    secret: String,
}

async fn live_session(state: &AppState, user_id: Uuid) -> ApiResult<Option<SessionRow>> {
    let row: Option<SessionQueryRow> = sqlx::query_as(
        "SELECT id, status, started_at, expires_at, secret FROM discovery.encounter_sessions
         WHERE user_id = $1 AND status IN ('active','paused') AND expires_at > now()
         ORDER BY started_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(&state.pool)
    .await?;
    Ok(
        row.map(|(id, status, started_at, expires_at, secret)| SessionRow {
            id,
            status,
            started_at,
            expires_at,
            secret,
        }),
    )
}

/// Ensure the token for `epoch` exists for this session and return it.
async fn epoch_token(
    state: &AppState,
    session: &SessionRow,
    user_id: Uuid,
    epoch: i64,
) -> ApiResult<(String, DateTime<Utc>)> {
    let token = derive_token(&session.secret, epoch);
    let ttl = Duration::seconds(state.settings.encounter_token_ttl_seconds);
    let expires_at = (Utc::now() + ttl).min(session.expires_at);
    sqlx::query(
        "INSERT INTO discovery.rotating_encounter_tokens
            (id, session_id, user_id, token_hash, epoch, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (session_id, epoch) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(session.id)
    .bind(user_id)
    .bind(hash_token(&token))
    .bind(epoch)
    .bind(expires_at)
    .execute(&state.pool)
    .await?;
    Ok((token, expires_at))
}

fn session_view(session: &SessionRow, token: Option<(String, DateTime<Utc>)>) -> DiscoverySession {
    DiscoverySession {
        id: session.id,
        status: match session.status.as_str() {
            "paused" => DiscoverySessionStatus::Paused,
            "stopped" => DiscoverySessionStatus::Stopped,
            _ => DiscoverySessionStatus::Active,
        },
        started_at: session.started_at,
        expires_at: session.expires_at,
        token: token.as_ref().map(|(t, _)| t.clone()),
        token_expires_at: token.map(|(_, e)| e),
    }
}

/// Only verified adults with active accounts can use Chumma Mode. This is a
/// read-only safety check against identity, the platform auth schema.
async fn require_adult(state: &AppState, user_id: Uuid) -> ApiResult<()> {
    let row: Option<(bool, String)> =
        sqlx::query_as("SELECT adult_verified, status FROM identity.users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?;
    match row {
        Some((true, status)) if status == "active" => Ok(()),
        Some((false, _)) => Err(ApiError::forbidden(
            "Chumma Mode requires adult verification (18+). Add your birthdate first.",
        )),
        Some((_, _)) => Err(ApiError::forbidden("account is not active")),
        None => Err(ApiError::unauthorized("account not found")),
    }
}

pub async fn start_session(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<StartSessionRequest>,
) -> ApiResult<Json<DiscoverySession>> {
    require_adult(&state, user.user_id).await?;
    if let Some(action) = chummatag_database::safety::active_restriction(
        &state.pool,
        user.user_id,
        chummatag_database::safety::MATCHING_RESTRICTIONS,
    )
    .await?
    {
        tracing::info!(user_id = %user.user_id, %action, "restricted account tried to discover");
        return Err(ApiError::forbidden(
            "your account is currently restricted from discovery",
        ));
    }
    let minutes = match body.duration_minutes {
        Some(minutes) if !(MIN_DURATION_MINUTES..=MAX_DURATION_MINUTES).contains(&minutes) => {
            return Err(ApiError::unprocessable(format!(
                "a session lasts {MIN_DURATION_MINUTES} to {MAX_DURATION_MINUTES} minutes"
            )))
        }
        Some(minutes) => minutes,
        None => 60,
    };

    if let Some(session) = live_session(&state, user.user_id).await? {
        let epoch = epoch_minute(Utc::now());
        let token = if session.status == "active" {
            Some(epoch_token(&state, &session, user.user_id, epoch).await?)
        } else {
            None
        };
        return Ok(Json(session_view(&session, token)));
    }

    let id = Uuid::now_v7();
    let secret = random_secret();
    let expires_at = Utc::now() + Duration::minutes(minutes);
    sqlx::query(
        "INSERT INTO discovery.encounter_sessions (id, user_id, expires_at, secret)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(user.user_id)
    .bind(expires_at)
    .bind(&secret)
    .execute(&state.pool)
    .await?;

    let session = SessionRow {
        id,
        status: "active".into(),
        started_at: Utc::now(),
        expires_at,
        secret,
    };
    let token = epoch_token(&state, &session, user.user_id, epoch_minute(Utc::now())).await?;
    tracing::info!(user_id = %user.user_id, session_id = %id, "Chumma Mode started");
    Ok(Json(session_view(&session, Some(token))))
}

pub async fn current_session(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Option<DiscoverySession>>> {
    match live_session(&state, user.user_id).await? {
        None => Ok(Json(None)),
        Some(session) => {
            let token = if session.status == "active" {
                Some(epoch_token(&state, &session, user.user_id, epoch_minute(Utc::now())).await?)
            } else {
                None
            };
            Ok(Json(Some(session_view(&session, token))))
        }
    }
}

async fn set_status(
    state: &AppState,
    user_id: Uuid,
    from: &[&str],
    to: &str,
) -> ApiResult<DiscoverySession> {
    let updated: Option<SessionQueryRow> = sqlx::query_as(
        "UPDATE discovery.encounter_sessions
         SET status = $3,
             stopped_at = CASE WHEN $3 = 'stopped' THEN now() ELSE stopped_at END
         WHERE user_id = $1 AND status = ANY($2) AND expires_at > now()
         RETURNING id, status, started_at, expires_at, secret",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_optional(&state.pool)
    .await?;
    let (id, status, started_at, expires_at, secret) =
        updated.ok_or_else(|| ApiError::not_found("no active Chumma Mode session"))?;
    let session = SessionRow {
        id,
        status,
        started_at,
        expires_at,
        secret,
    };
    let token = if session.status == "active" {
        Some(epoch_token(state, &session, user_id, epoch_minute(Utc::now())).await?)
    } else {
        None
    };
    Ok(session_view(&session, token))
}

pub async fn pause_session(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<DiscoverySession>> {
    Ok(Json(
        set_status(&state, user.user_id, &["active"], "paused").await?,
    ))
}

pub async fn resume_session(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<DiscoverySession>> {
    Ok(Json(
        set_status(&state, user.user_id, &["paused"], "active").await?,
    ))
}

pub async fn stop_session(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<DiscoverySession>> {
    Ok(Json(
        set_status(&state, user.user_id, &["active", "paused"], "stopped").await?,
    ))
}

pub async fn rotate_token(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<RotateTokenResponse>> {
    let session = live_session(&state, user.user_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Chumma Mode is not running"))?;
    if session.status != "active" {
        return Err(ApiError::conflict("Chumma Mode is paused"));
    }
    sqlx::query("UPDATE discovery.encounter_sessions SET last_heartbeat = now() WHERE id = $1")
        .bind(session.id)
        .execute(&state.pool)
        .await?;
    let (token, expires_at) =
        epoch_token(&state, &session, user.user_id, epoch_minute(Utc::now())).await?;
    Ok(Json(RotateTokenResponse { token, expires_at }))
}

#[derive(Deserialize)]
struct HintsQuery {
    users: String,
}

#[derive(Deserialize, Default)]
struct ProfileHints {
    #[serde(default)]
    shared_interests: Vec<String>,
    #[serde(default)]
    shared_languages: Vec<String>,
}

/// Ask the profile service for the intersection of two users' interests.
/// Degrades to empty hints when the service is not configured or unreachable
/// (hints are cosmetic; the encounter itself is unaffected).
async fn profile_hints(state: &AppState, a: Uuid, b: Uuid) -> ProfileHints {
    let Some(base) = std::env::var("PROFILE_SERVICE_URL")
        .ok()
        .filter(|v| !v.is_empty())
    else {
        return ProfileHints::default();
    };
    let Some(token) = state.settings.internal_credential("discovery-service") else {
        return ProfileHints::default();
    };
    let url = format!("{base}/internal/profiles/hints");
    let query = HintsQuery {
        users: format!("{a},{b}"),
    };
    match reqwest::Client::new()
        .get(&url)
        .query(&[("users", query.users)])
        .header("x-internal-token", token)
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp.json().await.unwrap_or_default(),
        Ok(resp) => {
            tracing::warn!(status = %resp.status(), "profile hints unavailable");
            ProfileHints::default()
        }
        Err(err) => {
            tracing::warn!(error = %err, "profile hints unreachable");
            ProfileHints::default()
        }
    }
}

/// One person's age and the range they chose to see, as peer services know
/// them. Either value can be missing; a missing value never hides a card.
#[derive(Clone, Copy, Default)]
struct AgeWindow {
    age: Option<i32>,
    range: Option<(i32, i32)>,
}

/// Mutual age consent: I only see people inside my range, and only people
/// whose range includes me see me.
fn within_ranges(me: AgeWindow, peer: AgeWindow) -> bool {
    let visible_to_me = match (peer.age, me.range) {
        (Some(age), Some((min, max))) => (min..=max).contains(&age),
        _ => true,
    };
    let visible_to_peer = match (me.age, peer.range) {
        (Some(age), Some((min, max))) => (min..=max).contains(&age),
        _ => true,
    };
    visible_to_me && visible_to_peer
}

/// GET an internal service endpoint with discovery's own service credential.
async fn internal_json(state: &AppState, url: &str) -> Option<serde_json::Value> {
    let token = state.settings.internal_credential("discovery-service")?;
    reqwest::Client::new()
        .get(url)
        .header("x-internal-token", token)
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()
}

/// Read one person's age (identity) and age range (profile). Unreachable
/// services degrade to "no filter" rather than hiding every card.
async fn age_window(state: &AppState, user: Uuid) -> AgeWindow {
    let mut window = AgeWindow::default();
    if let Ok(base) = std::env::var("PROFILE_SERVICE_URL") {
        let url = format!("{base}/internal/preferences/{user}");
        if let Some(body) = internal_json(state, &url).await {
            if !body.is_null() {
                let min = body
                    .get("age_min")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(18);
                let max = body
                    .get("age_max")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(99);
                window.range = Some((min as i32, max as i32));
            }
        }
    }
    if let Ok(base) = std::env::var("IDENTITY_SERVICE_URL") {
        let url = format!("{base}/internal/users/{user}/status");
        if let Some(body) = internal_json(state, &url).await {
            window.age = body
                .get("age")
                .and_then(|value| value.as_i64())
                .map(|age| age as i32);
        }
    }
    window
}

/// Cached per request: a pair list repeats the same people.
async fn person_window(
    state: &AppState,
    user: Uuid,
    cache: &mut HashMap<Uuid, AgeWindow>,
) -> AgeWindow {
    if let Some(window) = cache.get(&user) {
        return *window;
    }
    let window = age_window(state, user).await;
    cache.insert(user, window);
    window
}

/// Identity and timing of an encounter card, grouped to keep [`build_card`]
/// down to a readable number of parameters.
struct CardIdentity {
    pair_id: Uuid,
    card_id: Uuid,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

async fn build_card(
    state: &AppState,
    card: CardIdentity,
    my_user: Uuid,
    peer_user: Uuid,
    status: &str,
) -> EncounterCard {
    let hints = profile_hints(state, my_user, peer_user).await;
    EncounterCard {
        card_id: card.card_id,
        pair_id: card.pair_id,
        created_at: card.created_at,
        expires_at: card.expires_at,
        shared_interests: hints.shared_interests,
        shared_languages: hints.shared_languages,
        status: status.to_string(),
    }
}

pub async fn report_encounter(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<ReportEncounterRequest>,
) -> ApiResult<Json<ReportEncounterResponse>> {
    let ignored = EncounterReportStatus::Ignored;
    if !valid_token_shape(&body.peer_token) {
        return Err(ApiError::bad_request("malformed encounter token"));
    }
    if let Some(rssi) = body.rssi {
        if !(-120..=0).contains(&rssi) {
            return Err(ApiError::unprocessable(
                "rssi must be a signal strength between -120 and 0 dBm",
            ));
        }
    }
    let my_session = live_session(&state, user.user_id)
        .await?
        .ok_or_else(|| ApiError::conflict("start Chumma Mode before reporting encounters"))?;
    if my_session.status != "active" {
        return Err(ApiError::conflict("Chumma Mode is paused"));
    }
    require_adult(&state, user.user_id).await?;

    let peer: Option<PeerTokenRow> = sqlx::query_as(
        "SELECT t.session_id, t.user_id, t.expires_at, s.status, s.expires_at
         FROM discovery.rotating_encounter_tokens t
         JOIN discovery.encounter_sessions s ON s.id = t.session_id
         WHERE t.token_hash = $1",
    )
    .bind(hash_token(&body.peer_token))
    .fetch_optional(&state.pool)
    .await?;
    let Some((peer_session, peer_user, token_expires, peer_status, peer_session_expires)) = peer
    else {
        return Ok(Json(ReportEncounterResponse {
            status: ignored,
            card: None,
        }));
    };
    let now = Utc::now();
    if peer_status != "active" || token_expires <= now || peer_session_expires <= now {
        return Ok(Json(ReportEncounterResponse {
            status: ignored,
            card: None,
        }));
    }
    if peer_user == user.user_id {
        return Ok(Json(ReportEncounterResponse {
            status: ignored,
            card: None,
        }));
    }

    // Peer must be an active account.
    let peer_account: Option<String> =
        sqlx::query_scalar("SELECT status FROM identity.users WHERE id = $1")
            .bind(peer_user)
            .fetch_optional(&state.pool)
            .await?;
    if peer_account.as_deref() != Some("active") {
        return Ok(Json(ReportEncounterResponse {
            status: ignored,
            card: None,
        }));
    }

    // A block is an immediate hard stop for discovery.
    if chummatag_database::safety::blocks_between(&state.pool, user.user_id, peer_user).await? {
        return Ok(Json(ReportEncounterResponse {
            status: ignored,
            card: None,
        }));
    }

    // Abuse guard: bounded number of new encounters per hour.
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM discovery.encounter_pairs
         WHERE (user_a = $1 OR user_b = $1) AND created_at > now() - interval '1 hour'",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    if recent >= ENCOUNTERS_PER_HOUR {
        return Err(ApiError::too_many("too many encounters in the last hour"));
    }

    let (user_a, user_b, session_a, session_b, i_am_a) = if user.user_id < peer_user {
        (user.user_id, peer_user, my_session.id, peer_session, true)
    } else {
        (peer_user, user.user_id, peer_session, my_session.id, false)
    };
    let pair_ttl = Duration::minutes(state.settings.encounter_pair_ttl_minutes);

    // Duplicate prevention via the partial unique index on live pairs.
    let inserted: Option<(Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "INSERT INTO discovery.encounter_pairs
            (id, card_id, user_a, user_b, session_a, session_b,
             detected_by_a, detected_by_b, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (user_a, user_b) WHERE status IN ('pending_peer','confirmed') DO NOTHING
         RETURNING id, card_id, status, expires_at",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(user_a)
    .bind(user_b)
    .bind(session_a)
    .bind(session_b)
    .bind(i_am_a)
    .bind(!i_am_a)
    .bind(now + pair_ttl)
    .fetch_optional(&state.pool)
    .await?;

    let (pair_id, card_id, status, expires_at, created_at) = match inserted {
        Some((id, card, status, expires)) => (id, card, status, expires, now),
        None => {
            // Existing live pair: record this side's observation, confirm
            // once both sides have seen each other.
            let row: (Uuid, Uuid, String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
                "UPDATE discovery.encounter_pairs SET
                    detected_by_a = detected_by_a OR $1,
                    detected_by_b = detected_by_b OR $2,
                    status = CASE WHEN (detected_by_a OR $1) AND (detected_by_b OR $2)
                                  THEN 'confirmed' ELSE status END,
                    confirmed_at = CASE WHEN (detected_by_a OR $1) AND (detected_by_b OR $2)
                                        THEN COALESCE(confirmed_at, now()) ELSE confirmed_at END
                 WHERE (user_a, user_b) = ($3, $4) AND status IN ('pending_peer','confirmed')
                 RETURNING id, card_id, status, expires_at, created_at",
            )
            .bind(i_am_a)
            .bind(!i_am_a)
            .bind(user_a)
            .bind(user_b)
            .fetch_one(&state.pool)
            .await?;
            (row.0, row.1, row.2, row.3, row.4)
        }
    };

    if status == "confirmed" {
        let card = build_card(
            &state,
            CardIdentity {
                pair_id,
                card_id,
                created_at,
                expires_at,
            },
            user.user_id,
            peer_user,
            &status,
        )
        .await;
        tracing::info!(pair_id = %pair_id, "encounter confirmed");
        Ok(Json(ReportEncounterResponse {
            status: EncounterReportStatus::Confirmed,
            card: Some(card),
        }))
    } else {
        Ok(Json(ReportEncounterResponse {
            status: EncounterReportStatus::PendingPeer,
            card: None,
        }))
    }
}

pub async fn crossed_paths(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<CrossedPathsResponse>> {
    let rows: Vec<CrossedPairRow> = sqlx::query_as(
        "SELECT id, card_id, user_a, user_b, status, created_at, expires_at, confirmed_at
             FROM discovery.encounter_pairs
             WHERE (user_a = $1 OR user_b = $1) AND status = 'confirmed' AND expires_at > now()
             ORDER BY created_at DESC LIMIT 50",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;

    let mut cards = Vec::with_capacity(rows.len());
    let mut windows = HashMap::new();
    let me = if rows.is_empty() {
        AgeWindow::default()
    } else {
        person_window(&state, user.user_id, &mut windows).await
    };
    for (id, card_id, user_a, user_b, status, created_at, expires_at, _) in rows {
        let peer = if user_a == user.user_id {
            user_b
        } else {
            user_a
        };
        // Age consent applies both ways, with the latest saved preferences.
        if !within_ranges(me, person_window(&state, peer, &mut windows).await) {
            continue;
        }
        // A block is an immediate hard stop, even for a pair that already exists.
        if chummatag_database::safety::blocks_between(&state.pool, user.user_id, peer).await? {
            continue;
        }
        cards.push(
            build_card(
                &state,
                CardIdentity {
                    pair_id: id,
                    card_id,
                    created_at,
                    expires_at,
                },
                user.user_id,
                peer,
                &status,
            )
            .await,
        );
    }
    Ok(Json(CrossedPathsResponse { cards }))
}

pub async fn internal_pair(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let row: Option<PairDetailRow> = sqlx::query_as(
        "SELECT id, user_a, user_b, status, expires_at, confirmed_at
             FROM discovery.encounter_pairs WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (id, user_a, user_b, status, expires_at, confirmed_at) =
        row.ok_or_else(|| ApiError::not_found("pair not found"))?;
    Ok(Json(json!({
        "id": id,
        "user_a": user_a,
        "user_b": user_b,
        "status": status,
        "expires_at": expires_at,
        "confirmed_at": confirmed_at,
    })))
}

/// Periodic retention/expiry worker. Runs inside the discovery process.
pub fn spawn_expiry_worker(pool: sqlx::PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(err) = expire_now(&pool).await {
                tracing::warn!(error = %err, "discovery expiry sweep failed");
            }
        }
    });
}

pub async fn expire_now(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE discovery.encounter_sessions SET status = 'stopped', stopped_at = now()
         WHERE status IN ('active','paused') AND expires_at < now()",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE discovery.encounter_pairs SET status = 'expired'
         WHERE status IN ('pending_peer','confirmed') AND expires_at < now()",
    )
    .execute(pool)
    .await?;
    // Tokens are useless after 24 hours; hashes are not retained forever.
    sqlx::query(
        "DELETE FROM discovery.rotating_encounter_tokens WHERE expires_at < now() - interval '1 day'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Internal: erase a person's discovery data (sessions, rotating tokens and
/// encounter pairs). Idempotent.
pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM discovery.encounter_sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM discovery.encounter_pairs WHERE user_a = $1 OR user_b = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_rotate_and_are_deterministic_per_epoch() {
        let secret = random_secret();
        let t1 = derive_token(&secret, 100);
        let t1_again = derive_token(&secret, 100);
        let t2 = derive_token(&secret, 101);
        assert_eq!(t1, t1_again);
        assert_ne!(t1, t2);
        assert!(valid_token_shape(&t1));
        assert!(!valid_token_shape("ct1zzzz"));
        assert_eq!(t1.len(), 3 + 32);
    }

    #[test]
    fn different_sessions_never_collide() {
        let a = derive_token(&random_secret(), 42);
        let b = derive_token(&random_secret(), 42);
        assert_ne!(a, b);
    }

    fn window(age: Option<i32>, range: Option<(i32, i32)>) -> AgeWindow {
        AgeWindow { age, range }
    }

    #[test]
    fn age_ranges_filter_both_ways() {
        // I am 30 and look for 25-35; they are 28 and look for 18-30.
        assert!(within_ranges(
            window(Some(30), Some((25, 35))),
            window(Some(28), Some((18, 30)))
        ));
        // They are outside my range.
        assert!(!within_ranges(
            window(Some(30), Some((25, 35))),
            window(Some(42), Some((18, 99)))
        ));
        // I am outside theirs, even though they fit mine.
        assert!(!within_ranges(
            window(Some(30), Some((25, 35))),
            window(Some(28), Some((31, 40)))
        ));
        // Unknown ages or ranges never hide a card.
        assert!(within_ranges(
            window(None, Some((25, 35))),
            window(Some(28), Some((18, 30)))
        ));
        assert!(within_ranges(
            window(Some(30), None),
            window(Some(42), Some((18, 99)))
        ));
    }
}
