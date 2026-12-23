//! Matching handlers and the core decision transaction.

use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{
    validation::{self, FieldLimits, TextPurpose},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    BlockPairRequest, DecisionRequest, DecisionResponse, DecisionStatus, InternalPairView,
    MatchListResponse, MatchSummary, RevealedProfile, TagDecision, UnmatchRequest,
};

use crate::AppState;

/// Core decision transaction. Public so concurrency tests can drive it with a
/// pair directly, without an HTTP round trip.
pub async fn decide(
    state: &AppState,
    pair: &InternalPairView,
    user_id: Uuid,
    decision: TagDecision,
) -> ApiResult<DecisionResponse> {
    if pair.status != "confirmed" {
        return Err(ApiError::conflict("this encounter is not confirmed"));
    }
    if pair.expires_at <= Utc::now() {
        return Ok(DecisionResponse {
            status: DecisionStatus::Expired,
            match_id: None,
        });
    }
    if user_id != pair.user_a && user_id != pair.user_b {
        return Err(ApiError::forbidden("you are not part of this encounter"));
    }
    if let Some(action) = chummatag_database::safety::active_restriction(
        &state.pool,
        user_id,
        chummatag_database::safety::MATCHING_RESTRICTIONS,
    )
    .await?
    {
        tracing::info!(%user_id, %action, "restricted account tried to match");
        return Err(ApiError::forbidden(
            "your account is currently restricted from matching",
        ));
    }
    let peer_id = if user_id == pair.user_a {
        pair.user_b
    } else {
        pair.user_a
    };
    if chummatag_database::safety::blocks_between(&state.pool, user_id, peer_id).await? {
        return Err(ApiError::forbidden("this encounter is no longer available"));
    }

    let mut tx = state.pool.begin().await?;

    // Serialize decisions for this pair. Without this, two concurrent Tag
    // transactions would each see only their own row and never match.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(pair.id.to_string())
        .execute(&mut *tx)
        .await?;

    let decision_str = match decision {
        TagDecision::Tag => "tag",
        TagDecision::Skip => "skip",
    };
    sqlx::query(
        "INSERT INTO matching.tag_requests (id, pair_id, user_id, decision)
         VALUES ($1, $2, $3, $4) ON CONFLICT (pair_id, user_id) DO NOTHING",
    )
    .bind(Uuid::now_v7())
    .bind(pair.id)
    .bind(user_id)
    .bind(decision_str)
    .execute(&mut *tx)
    .await?;

    let existing: String = sqlx::query_scalar(
        "SELECT decision FROM matching.tag_requests WHERE pair_id = $1 AND user_id = $2",
    )
    .bind(pair.id)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;
    if existing != decision_str {
        return Err(ApiError::conflict(
            "your decision is already recorded and cannot change",
        ));
    }

    let any_skip: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM matching.tag_requests WHERE pair_id = $1 AND decision = 'skip')",
    )
    .bind(pair.id)
    .fetch_one(&mut *tx)
    .await?;

    if any_skip {
        tx.commit().await?;
        return Ok(DecisionResponse {
            status: DecisionStatus::Skipped,
            match_id: None,
        });
    }

    let tags: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM matching.tag_requests WHERE pair_id = $1 AND decision = 'tag'",
    )
    .bind(pair.id)
    .fetch_one(&mut *tx)
    .await?;

    if tags < 2 {
        // Record the first Tag and let the peer know something happened
        // (without any identity information).
        sqlx::query(
            "INSERT INTO matching.outbox_events (id, event_type, payload)
             VALUES ($1, 'tag.sent', $2)",
        )
        .bind(Uuid::now_v7())
        .bind(json!({ "user_id": user_id, "pair_id": pair.id }))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(DecisionResponse {
            status: DecisionStatus::Waiting,
            match_id: None,
        });
    }

    // Both tagged: create the match exactly once.
    let (user_a, user_b) = (pair.user_a.min(pair.user_b), pair.user_a.max(pair.user_b));
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO matching.matches (id, pair_id, user_a, user_b, revealed_at)
         VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (pair_id) DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(pair.id)
    .bind(user_a)
    .bind(user_b)
    .fetch_optional(&mut *tx)
    .await?;

    let match_id = match inserted {
        Some(id) => {
            sqlx::query(
                "INSERT INTO matching.outbox_events (id, event_type, payload)
                 VALUES ($1, 'match.created', $2)",
            )
            .bind(Uuid::now_v7())
            .bind(json!({ "match_id": id, "user_a": user_a, "user_b": user_b }))
            .execute(&mut *tx)
            .await?;
            id
        }
        None => {
            sqlx::query_scalar("SELECT id FROM matching.matches WHERE pair_id = $1")
                .bind(pair.id)
                .fetch_one(&mut *tx)
                .await?
        }
    };
    tx.commit().await?;
    tracing::info!(%match_id, pair_id = %pair.id, "mutual tag matched");
    Ok(DecisionResponse {
        status: DecisionStatus::Matched,
        match_id: Some(match_id),
    })
}

pub async fn decide_handler_pair(state: &AppState, pair_id: Uuid) -> ApiResult<InternalPairView> {
    let discovery = state
        .discovery
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("discovery service is not configured"))?;
    discovery.pair(pair_id).await
}

pub async fn decide_route(
    State(state): State<AppState>,
    user: AuthUser,
    Path(pair_id): Path<Uuid>,
    ApiJson(body): ApiJson<DecisionRequest>,
) -> ApiResult<Json<DecisionResponse>> {
    let pair = decide_handler_pair(&state, pair_id).await?;
    Ok(Json(
        decide(&state, &pair, user.user_id, body.decision).await?,
    ))
}

pub async fn pair_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(pair_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let my_decision: Option<String> = sqlx::query_scalar(
        "SELECT decision FROM matching.tag_requests WHERE pair_id = $1 AND user_id = $2",
    )
    .bind(pair_id)
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    let match_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM matching.matches
         WHERE pair_id = $1 AND (user_a = $2 OR user_b = $2) AND status = 'active'",
    )
    .bind(pair_id)
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    Ok(Json(json!({
        "pair_id": pair_id,
        "my_decision": my_decision,
        "match_id": match_id,
    })))
}

fn revealed(profile: chummatag_contracts::InternalProfileView) -> RevealedProfile {
    RevealedProfile {
        user_id: profile.user_id,
        display_name: profile.display_name,
        bio: profile.bio,
        avatar_url: profile.avatar_url,
        interests: profile.interests,
        languages: profile.languages,
    }
}

async fn peer_profile(state: &AppState, peer: Uuid) -> ApiResult<RevealedProfile> {
    let profiles = state
        .profiles
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("profile service is not configured"))?;
    Ok(revealed(profiles.profile(peer).await?))
}

pub async fn list_matches(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<MatchListResponse>> {
    let blocked: std::collections::HashSet<Uuid> =
        chummatag_database::safety::blocked_user_ids(&state.pool, user.user_id)
            .await?
            .into_iter()
            .collect();
    let rows: Vec<(Uuid, chrono::DateTime<Utc>, String, Uuid)> = sqlx::query_as(
        "SELECT id, matched_at, status,
                CASE WHEN user_a = $1 THEN user_b ELSE user_a END AS peer
         FROM matching.matches
         WHERE (user_a = $1 OR user_b = $1) AND status = 'active'
         ORDER BY matched_at DESC LIMIT 100",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let mut matches = Vec::with_capacity(rows.len());
    for (id, matched_at, status, peer) in rows {
        if blocked.contains(&peer) {
            continue;
        }
        matches.push(MatchSummary {
            id,
            matched_at,
            status,
            peer: peer_profile(&state, peer).await?,
        });
    }
    Ok(Json(MatchListResponse { matches }))
}

pub async fn get_match(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<MatchSummary>> {
    let blocked: std::collections::HashSet<Uuid> =
        chummatag_database::safety::blocked_user_ids(&state.pool, user.user_id)
            .await?
            .into_iter()
            .collect();
    let row: Option<(Uuid, chrono::DateTime<Utc>, String, Uuid)> = sqlx::query_as(
        "SELECT id, matched_at, status,
                CASE WHEN user_a = $2 THEN user_b ELSE user_a END AS peer
         FROM matching.matches
         WHERE id = $1 AND (user_a = $2 OR user_b = $2) AND status = 'active'",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    let (id, matched_at, status, peer) =
        row.ok_or_else(|| ApiError::not_found("match not found"))?;
    if blocked.contains(&peer) {
        return Err(ApiError::not_found("match not found"));
    }
    Ok(Json(MatchSummary {
        id,
        matched_at,
        status,
        peer: peer_profile(&state, peer).await?,
    }))
}

pub async fn unmatch(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UnmatchRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let reason = body
        .reason
        .as_deref()
        .map(|reason| {
            validation::validate_text(reason, TextPurpose::Generic, FieldLimits::optional(500))
                .map(|validated| validated.value)
        })
        .transpose()?
        .filter(|reason| !reason.is_empty());
    let mut tx = state.pool.begin().await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "UPDATE matching.matches
         SET status = 'unmatched', unmatched_at = now(), unmatched_by = $2, reason = $3
         WHERE id = $1 AND (user_a = $2 OR user_b = $2) AND status = 'active'
         RETURNING user_a, user_b",
    )
    .bind(id)
    .bind(user.user_id)
    .bind(reason.as_deref())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((user_a, user_b)) = row else {
        return Err(ApiError::not_found("match not found"));
    };
    sqlx::query(
        "INSERT INTO matching.outbox_events (id, event_type, payload)
         VALUES ($1, 'match.unmatched', $2)",
    )
    .bind(Uuid::now_v7())
    .bind(json!({ "match_id": id, "user_a": user_a, "user_b": user_b, "by": user.user_id }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn internal_match(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let row: Option<(Uuid, Uuid, Uuid, String, chrono::DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, user_a, user_b, status, matched_at FROM matching.matches WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (id, user_a, user_b, status, matched_at) =
        row.ok_or_else(|| ApiError::not_found("match not found"))?;
    Ok(Json(json!({
        "id": id, "user_a": user_a, "user_b": user_b,
        "status": status, "matched_at": matched_at,
    })))
}

/// Close every active match between two users after a block, queueing the
/// usual `match.unmatched` outbox events so chat conversations close too.
pub async fn internal_block_pair(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<BlockPairRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.user_a == body.user_b {
        return Err(ApiError::unprocessable("a block needs two different users"));
    }
    let mut tx = state.pool.begin().await?;
    let closed: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "UPDATE matching.matches
         SET status = 'unmatched', unmatched_at = now(), reason = 'blocked'
         WHERE ((user_a = $1 AND user_b = $2) OR (user_a = $2 AND user_b = $1))
           AND status = 'active'
         RETURNING id, user_a, user_b",
    )
    .bind(body.user_a)
    .bind(body.user_b)
    .fetch_all(&mut *tx)
    .await?;
    for (match_id, user_a, user_b) in &closed {
        sqlx::query(
            "INSERT INTO matching.outbox_events (id, event_type, payload)
             VALUES ($1, 'match.unmatched', $2)",
        )
        .bind(Uuid::now_v7())
        .bind(json!({ "match_id": match_id, "user_a": user_a, "user_b": user_b, "by": "block" }))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "closed_matches": closed.len() })))
}

pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM matching.tag_requests WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    // Matches are closed for the peer and then removed: a deleted person must
    // not remain addressable through a match.
    sqlx::query("DELETE FROM matching.matches WHERE user_a = $1 OR user_b = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    // Drop any queued event that references the deleted person so a stale
    // worker cannot recreate a conversation or notification for them.
    sqlx::query(
        "DELETE FROM matching.outbox_events WHERE payload::text LIKE '%' || $1::text || '%'",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}
