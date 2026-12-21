//! E2EE key directory: public device identities, one-time prekey
//! distribution and device revocation.
//!
//! Only public keys ever reach this service. Private keys and session state
//! stay on devices (see docs/E2EE.md).

use axum::extract::{Path, State};
use axum::Json;
use base64::Engine;
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use chummatag_authentication::password::{hash_password, verify_password};
use chummatag_authentication::AuthUser;
use chummatag_common::{ApiError, ApiResult};
use chummatag_contracts::{
    approval_pin_message, device_approval_message, device_status_approved, device_status_pending,
    transparency_checkpoint_message, DeviceApprovalRequest, DeviceBundle, DeviceKeyUpload,
    DeviceKeysResponse, DeviceListResponse, DeviceView, KeyTransparencyCheckpoint,
    KeyTransparencyEntry, KeyTransparencyResponse, OneTimeKeyUpload, PinApprovalRequest,
    PreKeyBundleResponse, SetApprovalPinRequest,
};

use crate::AppState;

const MAX_ONE_TIME_KEYS: usize = 100;
/// Hard cap on stored unclaimed one-time keys per device.
const MAX_STORED_ONE_TIME_KEYS: i64 = 100;
/// Wrong PIN tries before the PIN locks.
const MAX_PIN_ATTEMPTS: i32 = 5;
/// How long a locked PIN stays locked.
const PIN_LOCK_MINUTES: i32 = 15;
/// Genesis of the transparency hash chain.
const GENESIS_HASH: [u8; 32] = [0u8; 32];

/// `(user_id, identity_key, signing_key, revoked_at)` from `messaging.device_identities`.
type DeviceIdentityRow = (Uuid, String, Option<String>, Option<DateTime<Utc>>);

/// `(signing_key, approved_at, revoked_at)` of the device approving another.
type ApproverDeviceRow = (Option<String>, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// `(user_id, identity_key, approved_at, revoked_at)` of a device being approved.
type TargetDeviceRow = (Uuid, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// `(user_id, approved_at, revoked_at)` of a device being approved by PIN.
type TargetDeviceStatusRow = (Uuid, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// `(device_id, identity_key, created_at, revoked_at, approved_at)` for the device list.
type DeviceListRow = (
    Uuid,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

/// Public keys are base64 (optionally unpadded/url-safe). Reject anything that
/// is not a plausible key encoding; the server never interprets the bytes, but
/// it does check that a key is exactly one 32-byte Curve25519 public key.
fn validate_key(key: &str) -> ApiResult<()> {
    let key = key.trim();
    let plausible = !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'));
    if !plausible {
        return Err(ApiError::unprocessable("invalid key encoding"));
    }
    let normalized = key.trim_end_matches('=');
    let decoded = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(normalized)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(normalized));
    match decoded {
        Ok(bytes) if bytes.len() == 32 => Ok(()),
        _ => Err(ApiError::unprocessable(
            "a key must be a 32-byte public key",
        )),
    }
}

/// Bundle claims and device listings are only for people you are already
/// chatting with: the directory is not a public key oracle.
pub(crate) async fn shares_conversation(pool: &sqlx::PgPool, a: Uuid, b: Uuid) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM messaging.conversations
            WHERE ((user_a = $1 AND user_b = $2) OR (user_a = $2 AND user_b = $1))
              AND status = 'active'
        )",
    )
    .bind(a)
    .bind(b)
    .fetch_one(pool)
    .await?)
}

/// Publish (or re-publish) this device's identity key and one-time keys.
///
/// The first device of an account is approved immediately. Any later device
/// starts pending: it is invisible to peers and gets no bundles until an
/// existing approved device signs an approval (see [`approve_device`]).
pub async fn register_device(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<DeviceKeyUpload>,
) -> ApiResult<Json<DeviceKeysResponse>> {
    validate_key(&body.identity_key)?;
    if body.signing_key.trim().is_empty() {
        return Err(ApiError::unprocessable(
            "a device must publish its signing key",
        ));
    }
    validate_key(&body.signing_key)?;
    if body.one_time_keys.len() > MAX_ONE_TIME_KEYS {
        return Err(ApiError::unprocessable(
            "too many one-time keys in one upload",
        ));
    }
    for key in &body.one_time_keys {
        validate_key(&key.public_key)?;
        if key.key_id.trim().is_empty() || key.key_id.len() > 128 {
            return Err(ApiError::unprocessable("invalid key id"));
        }
    }

    let mut tx = state.pool.begin().await?;
    let existing: Option<DeviceIdentityRow> = sqlx::query_as(
        "SELECT user_id, identity_key, signing_key, revoked_at
         FROM messaging.device_identities WHERE device_id = $1",
    )
    .bind(body.device_id)
    .fetch_optional(&mut *tx)
    .await?;
    let identity_key = body.identity_key.trim();
    let signing_key = body.signing_key.trim();
    let existed = existing.is_some();
    match existing {
        Some((owner, _, _, _)) if owner != user.user_id => {
            return Err(ApiError::conflict("this device belongs to another account"));
        }
        // Revocation is durable: a revoked device stays revoked.
        Some((_, _, _, Some(_))) => {
            return Err(ApiError::forbidden("this device has been revoked"));
        }
        // A device keeps its identity key for life; rotation would let a
        // stolen token silently take over a peer's trust.
        Some((_, known, _, None)) if known != identity_key => {
            return Err(ApiError::conflict(
                "this device is registered with a different identity key",
            ));
        }
        // The signing key is set once and never replaced.
        Some((_, _, Some(known), None)) if known != signing_key => {
            return Err(ApiError::conflict(
                "this device is registered with a different signing key",
            ));
        }
        _ => {}
    }
    let identity_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messaging.device_identities
           WHERE identity_key = $1 AND device_id <> $2)",
    )
    .bind(identity_key)
    .bind(body.device_id)
    .fetch_one(&mut *tx)
    .await?;
    if identity_taken {
        return Err(ApiError::conflict(
            "this identity key is already registered to another device",
        ));
    }
    // Only a brand-new device can be pending; an approved device stays
    // approved and a pending one waits for an explicit approval.
    let has_approved: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messaging.device_identities
           WHERE user_id = $1 AND revoked_at IS NULL AND approved_at IS NOT NULL)",
    )
    .bind(user.user_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO messaging.device_identities
             (device_id, user_id, identity_key, signing_key, approved_at)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (device_id) DO UPDATE
             SET signing_key = COALESCE(
                 messaging.device_identities.signing_key,
                 EXCLUDED.signing_key
             )",
    )
    .bind(body.device_id)
    .bind(user.user_id)
    .bind(identity_key)
    .bind(signing_key)
    .bind(if has_approved { None } else { Some(Utc::now()) })
    .execute(&mut *tx)
    .await?;
    if !existed {
        append_key_log(
            &mut tx,
            user.user_id,
            body.device_id,
            "register",
            identity_key,
            Some(signing_key),
        )
        .await?;
    }
    // Keep a permanent record of every key ever registered for a device.
    sqlx::query(
        "INSERT INTO messaging.device_identity_history
             (device_id, user_id, identity_key, signing_key)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (device_id, identity_key) DO NOTHING",
    )
    .bind(body.device_id)
    .bind(user.user_id)
    .bind(identity_key)
    .bind(signing_key)
    .execute(&mut *tx)
    .await?;
    // Old claimed rows are dead weight; keep the table bounded.
    sqlx::query(
        "DELETE FROM messaging.one_time_keys
         WHERE claimed_at < now() - interval '7 days'",
    )
    .execute(&mut *tx)
    .await?;
    let mut free: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.one_time_keys
         WHERE device_id = $1 AND claimed_at IS NULL",
    )
    .bind(body.device_id)
    .fetch_one(&mut *tx)
    .await?;
    for key in &body.one_time_keys {
        // Cap the stored supply per device.
        if free >= MAX_STORED_ONE_TIME_KEYS {
            break;
        }
        let inserted = sqlx::query(
            "INSERT INTO messaging.one_time_keys (id, device_id, key_id, public_key)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (device_id, key_id) DO NOTHING",
        )
        .bind(Uuid::now_v7())
        .bind(body.device_id)
        .bind(key.key_id.trim())
        .bind(key.public_key.trim())
        .execute(&mut *tx)
        .await?;
        free += inserted.rows_affected() as i64;
    }
    let available: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.one_time_keys
         WHERE device_id = $1 AND claimed_at IS NULL",
    )
    .bind(body.device_id)
    .fetch_one(&mut *tx)
    .await?;
    let approved: bool = sqlx::query_scalar(
        "SELECT approved_at IS NOT NULL FROM messaging.device_identities
         WHERE device_id = $1",
    )
    .bind(body.device_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(DeviceKeysResponse {
        device_id: body.device_id,
        identity_key: body.identity_key,
        one_time_keys_available: available,
        status: if approved {
            device_status_approved()
        } else {
            device_status_pending()
        },
    }))
}

/// Verify an Ed25519 signature over `message` with a device's public signing
/// key. `vodozemac` is already the workspace's audited Ed25519 implementation.
fn verify_signature(public_key: &str, message: &[u8], signature: &str) -> ApiResult<()> {
    let key = vodozemac::Ed25519PublicKey::from_base64(public_key.trim())
        .map_err(|_| ApiError::conflict("the approving device has an invalid signing key"))?;
    let signature = vodozemac::Ed25519Signature::from_base64(signature.trim())
        .map_err(|_| ApiError::unprocessable("invalid signature encoding"))?;
    key.verify(message, &signature)
        .map_err(|_| ApiError::forbidden("the signature does not prove this device's approval"))
}

/// Verify that `signature` over `message` was made by an approved, active
/// device of `user`.
async fn verify_approved_device(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: Uuid,
    device_id: Uuid,
    message: &str,
    signature: &str,
) -> ApiResult<()> {
    let approver: Option<ApproverDeviceRow> = sqlx::query_as(
        "SELECT signing_key, approved_at, revoked_at FROM messaging.device_identities
             WHERE device_id = $1 AND user_id = $2",
    )
    .bind(device_id)
    .bind(user)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((signing_key, approved, revoked)) = approver else {
        return Err(ApiError::not_found("approving device not found"));
    };
    let Some(signing_key) = signing_key else {
        return Err(ApiError::forbidden(
            "the approving device has no signing key; open the app on it first",
        ));
    };
    if approved.is_none() || revoked.is_some() {
        return Err(ApiError::forbidden(
            "only an approved, active device can approve a new one",
        ));
    }
    verify_signature(&signing_key, message.as_bytes(), signature)
}

// ---------------------------------------------------------------------------
// Device key transparency
// ---------------------------------------------------------------------------

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// The checkpoint signing key, from `KEY_TRANSPARENCY_SEED` (hex, 32 bytes).
/// The default is a public development seed; production supplies its own and
/// the app pins the matching public key at build time.
fn transparency_signing_key() -> SigningKey {
    let seed_hex = std::env::var("KEY_TRANSPARENCY_SEED").unwrap_or_else(|_| {
        "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff".to_string()
    });
    let mut seed = [0u8; 32];
    if let Some(bytes) = from_hex(&seed_hex) {
        if bytes.len() == 32 {
            seed.copy_from_slice(&bytes);
        }
    }
    SigningKey::from_bytes(&seed)
}

/// Append one event to the device key log. The transaction's advisory lock
/// serializes writers so the hash chain stays linear.
async fn append_key_log(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: Uuid,
    device: Uuid,
    operation: &str,
    identity_key: &str,
    signing_key: Option<&str>,
) -> ApiResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('messaging.device_key_log'))")
        .execute(&mut **tx)
        .await?;
    let previous: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT entry_hash FROM messaging.device_key_log ORDER BY seq DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?;
    let prev_hash = previous.unwrap_or_else(|| GENESIS_HASH.to_vec());
    let recorded_at = Utc::now();
    let mut hasher = Sha256::new();
    hasher.update(&prev_hash);
    hasher.update(
        format!(
            "{user}:{device}:{operation}:{identity_key}:{}:{}",
            signing_key.unwrap_or(""),
            recorded_at.timestamp_millis()
        )
        .as_bytes(),
    );
    let entry_hash = hasher.finalize().to_vec();
    sqlx::query(
        "INSERT INTO messaging.device_key_log
             (user_id, device_id, operation, identity_key, signing_key,
              recorded_at, prev_hash, entry_hash)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(user)
    .bind(device)
    .bind(operation)
    .bind(identity_key)
    .bind(signing_key)
    .bind(recorded_at)
    .bind(&prev_hash)
    .bind(&entry_hash)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The current signed head of the log.
async fn checkpoint(pool: &sqlx::PgPool) -> ApiResult<KeyTransparencyCheckpoint> {
    let head: Option<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT seq, entry_hash FROM messaging.device_key_log ORDER BY seq DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    let (seq, head_hash) = head.unwrap_or((0, GENESIS_HASH.to_vec()));
    let head_hash = to_hex(&head_hash);
    let signing_key = transparency_signing_key();
    let signed_at = Utc::now();
    let message = transparency_checkpoint_message(seq, &head_hash);
    let signature = signing_key.sign(message.as_bytes());
    Ok(KeyTransparencyCheckpoint {
        seq,
        head_hash,
        signed_at,
        public_key: to_hex(signing_key.verifying_key().as_bytes()),
        signature: to_hex(&signature.to_bytes()),
    })
}

/// Latest signed checkpoint. Public data (public keys only), authentication
/// required so it is not an anonymous oracle.
pub async fn transparency_checkpoint(
    State(state): State<AppState>,
    _user: AuthUser,
) -> ApiResult<Json<KeyTransparencyCheckpoint>> {
    Ok(Json(checkpoint(&state.pool).await?))
}

/// A user's entries in the device key log plus the current checkpoint.
pub async fn transparency_user(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(target): Path<Uuid>,
) -> ApiResult<Json<KeyTransparencyResponse>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        Uuid,
        Uuid,
        String,
        String,
        Option<String>,
        DateTime<Utc>,
        Vec<u8>,
        Vec<u8>,
    )> = sqlx::query_as(
        "SELECT seq, user_id, device_id, operation, identity_key, signing_key,
                recorded_at, prev_hash, entry_hash
         FROM messaging.device_key_log
         WHERE user_id = $1
         ORDER BY seq ASC",
    )
    .bind(target)
    .fetch_all(&state.pool)
    .await?;
    let entries = rows
        .into_iter()
        .map(
            |(
                seq,
                user_id,
                device_id,
                operation,
                identity_key,
                signing_key,
                recorded_at,
                prev_hash,
                entry_hash,
            )| KeyTransparencyEntry {
                seq,
                user_id,
                device_id,
                operation,
                identity_key,
                signing_key,
                recorded_at,
                prev_hash: to_hex(&prev_hash),
                entry_hash: to_hex(&entry_hash),
            },
        )
        .collect();
    Ok(Json(KeyTransparencyResponse {
        entries,
        checkpoint: checkpoint(&state.pool).await?,
    }))
}

/// Approve a pending device of the same account. The request must carry a
/// signature from an existing approved device over
/// [`device_approval_message`], so a stolen bearer token alone cannot
/// enroll a device that receives message plaintext.
pub async fn approve_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(device_id): Path<Uuid>,
    Json(body): Json<DeviceApprovalRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.approver_device_id == device_id {
        return Err(ApiError::unprocessable("a device cannot approve itself"));
    }
    let mut tx = state.pool.begin().await?;
    let target: Option<TargetDeviceRow> = sqlx::query_as(
        "SELECT user_id, identity_key, approved_at, revoked_at
             FROM messaging.device_identities WHERE device_id = $1",
    )
    .bind(device_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((owner, identity_key, approved_at, revoked_at)) = target else {
        return Err(ApiError::not_found("device not found"));
    };
    if owner != user.user_id {
        return Err(ApiError::not_found("device not found"));
    }
    if revoked_at.is_some() {
        return Err(ApiError::forbidden("this device has been revoked"));
    }
    if approved_at.is_some() {
        // Idempotent: approving twice is not an error.
        return Ok(Json(json!({ "ok": true })));
    }
    let message = device_approval_message(user.user_id, device_id, &identity_key);
    verify_approved_device(
        &mut tx,
        user.user_id,
        body.approver_device_id,
        &message,
        &body.signature,
    )
    .await?;
    sqlx::query(
        "UPDATE messaging.device_identities
         SET approved_at = now(), approved_by = $2
         WHERE device_id = $1 AND approved_at IS NULL",
    )
    .bind(device_id)
    .bind(body.approver_device_id)
    .execute(&mut *tx)
    .await?;
    append_key_log(
        &mut tx,
        user.user_id,
        device_id,
        "approve",
        &identity_key,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

fn validate_pin(pin: &str) -> ApiResult<()> {
    if (6..=12).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit()) {
        Ok(())
    } else {
        Err(ApiError::unprocessable("the PIN must be 6 to 12 digits"))
    }
}

/// Argon2 verification is deliberately slow: keep it off the async workers.
async fn verify_pin(pin: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password(&pin, &hash))
        .await
        .unwrap_or(false)
}

async fn hash_pin(pin: String) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || hash_password(&pin))
        .await
        .map_err(|err| ApiError::Internal(anyhow::anyhow!("PIN hashing failed: {err}")))?
}

/// Count a failed PIN check, lock the PIN after too many, and return the
/// error to send back.
async fn pin_failure(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: Uuid,
    failed: i32,
) -> ApiError {
    let attempts = failed + 1;
    if attempts >= MAX_PIN_ATTEMPTS {
        if let Err(err) = sqlx::query(
            "UPDATE messaging.device_approval_pins
             SET failed_attempts = 0,
                 locked_until = now() + make_interval(mins => $2),
                 updated_at = now()
             WHERE user_id = $1",
        )
        .bind(user)
        .bind(PIN_LOCK_MINUTES)
        .execute(&mut **tx)
        .await
        {
            return ApiError::Internal(err.into());
        }
        return ApiError::TooManyRequests(
            "too many incorrect PIN attempts; try again later".into(),
        );
    }
    if let Err(err) = sqlx::query(
        "UPDATE messaging.device_approval_pins
         SET failed_attempts = $2, updated_at = now() WHERE user_id = $1",
    )
    .bind(user)
    .bind(attempts)
    .execute(&mut **tx)
    .await
    {
        return ApiError::Internal(err.into());
    }
    ApiError::forbidden("incorrect PIN")
}

/// Set or change the account's approval PIN.
///
/// A PIN is only accepted as proof when it already exists and the caller
/// supplies it; otherwise the change must be signed by an approved device, so
/// a stolen bearer token cannot quietly replace the PIN.
pub async fn set_approval_pin(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SetApprovalPinRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    validate_pin(&body.new_pin)?;
    let mut tx = state.pool.begin().await?;
    let existing: Option<(String, i32, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT pin_hash, failed_attempts, locked_until
         FROM messaging.device_approval_pins WHERE user_id = $1",
    )
    .bind(user.user_id)
    .fetch_optional(&mut *tx)
    .await?;

    let mut needs_signature = true;
    if let Some((hash, failed, locked)) = existing {
        if locked.is_some_and(|until| until > Utc::now()) {
            return Err(ApiError::TooManyRequests(
                "too many incorrect PIN attempts; try again later".into(),
            ));
        }
        if !body.current_pin.is_empty() {
            if verify_pin(body.current_pin.clone(), hash).await {
                needs_signature = false;
            } else {
                let failure = pin_failure(&mut tx, user.user_id, failed).await;
                tx.commit().await?;
                return Err(failure);
            }
        }
    }
    if needs_signature {
        let message = approval_pin_message(user.user_id, body.device_id, &body.new_pin);
        verify_approved_device(
            &mut tx,
            user.user_id,
            body.device_id,
            &message,
            &body.signature,
        )
        .await?;
    }
    let hash = hash_pin(body.new_pin.clone()).await?;
    sqlx::query(
        "INSERT INTO messaging.device_approval_pins (user_id, pin_hash)
         VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE
             SET pin_hash = EXCLUDED.pin_hash,
                 failed_attempts = 0,
                 locked_until = NULL,
                 updated_at = now()",
    )
    .bind(user.user_id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "approval_pin_set": true })))
}

/// Approve a pending device by proving knowledge of the approval PIN, for
/// when no approved device is available.
pub async fn approve_device_with_pin(
    State(state): State<AppState>,
    user: AuthUser,
    Path(device_id): Path<Uuid>,
    Json(body): Json<PinApprovalRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    let target: Option<TargetDeviceStatusRow> = sqlx::query_as(
        "SELECT user_id, approved_at, revoked_at FROM messaging.device_identities
         WHERE device_id = $1",
    )
    .bind(device_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((owner, approved_at, revoked_at)) = target else {
        return Err(ApiError::not_found("device not found"));
    };
    if owner != user.user_id {
        return Err(ApiError::not_found("device not found"));
    }
    if revoked_at.is_some() {
        return Err(ApiError::forbidden("this device has been revoked"));
    }
    if approved_at.is_some() {
        return Ok(Json(json!({ "ok": true })));
    }
    let pin: Option<(String, i32, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT pin_hash, failed_attempts, locked_until
         FROM messaging.device_approval_pins WHERE user_id = $1",
    )
    .bind(user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((hash, failed, locked)) = pin else {
        return Err(ApiError::Unprocessable(
            "no approval PIN is set for this account".into(),
        ));
    };
    if locked.is_some_and(|until| until > Utc::now()) {
        return Err(ApiError::TooManyRequests(
            "too many incorrect PIN attempts; try again later".into(),
        ));
    }
    if !verify_pin(body.pin.clone(), hash).await {
        let failure = pin_failure(&mut tx, user.user_id, failed).await;
        tx.commit().await?;
        return Err(failure);
    }
    sqlx::query(
        "UPDATE messaging.device_approval_pins
         SET failed_attempts = 0, locked_until = NULL, updated_at = now()
         WHERE user_id = $1",
    )
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE messaging.device_identities SET approved_at = now()
         WHERE device_id = $1 AND approved_at IS NULL",
    )
    .bind(device_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// Claim a bundle for every active device of a peer, to open one outbound Olm
/// session per device. One one-time key is consumed per device, atomically:
/// if any device has none left, nothing is claimed.
pub async fn claim_bundle(
    State(state): State<AppState>,
    user: AuthUser,
    Path(peer): Path<Uuid>,
) -> ApiResult<Json<PreKeyBundleResponse>> {
    if peer == user.user_id {
        return Err(ApiError::unprocessable(
            "you cannot open a session with yourself",
        ));
    }
    if chummatag_database::safety::blocks_between(&state.pool, user.user_id, peer).await? {
        return Err(ApiError::forbidden("this user is not available"));
    }
    // Only people already chatting with the peer may claim their keys:
    // otherwise any account could drain the whole directory.
    if !shares_conversation(&state.pool, user.user_id, peer).await? {
        return Err(ApiError::forbidden(
            "you can only exchange keys with people you are chatting with",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let devices: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT device_id, identity_key FROM messaging.device_identities
         WHERE user_id = $1 AND revoked_at IS NULL AND approved_at IS NOT NULL
         ORDER BY created_at ASC",
    )
    .bind(peer)
    .fetch_all(&mut *tx)
    .await?;
    if devices.is_empty() {
        return Err(ApiError::not_found(
            "this user has no encryption device registered",
        ));
    }
    let mut bundles = Vec::with_capacity(devices.len());
    for (device_id, identity_key) in devices {
        let claimed: Option<(String, String)> = sqlx::query_as(
            "UPDATE messaging.one_time_keys SET claimed_by = $2, claimed_at = now()
             WHERE id = (
                 SELECT id FROM messaging.one_time_keys
                 WHERE device_id = $1 AND claimed_at IS NULL
                 ORDER BY id LIMIT 1
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING key_id, public_key",
        )
        .bind(device_id)
        .bind(user.user_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((key_id, public_key)) = claimed else {
            return Err(ApiError::conflict(
                "this user has no one-time keys left; ask them to open the app",
            ));
        };
        bundles.push(DeviceBundle {
            device_id,
            identity_key,
            one_time_key: OneTimeKeyUpload { key_id, public_key },
        });
    }
    tx.commit().await?;
    Ok(Json(PreKeyBundleResponse { devices: bundles }))
}

/// Revoke one of my devices: no new bundles are served and its unused
/// one-time keys are destroyed.
pub async fn revoke_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(device_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    let identity_key: Option<String> = sqlx::query_scalar(
        "SELECT identity_key FROM messaging.device_identities
         WHERE device_id = $1 AND user_id = $2",
    )
    .bind(device_id)
    .bind(user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(identity_key) = identity_key else {
        return Err(ApiError::not_found("device not found"));
    };
    let updated = sqlx::query(
        "UPDATE messaging.device_identities SET revoked_at = now()
         WHERE device_id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(device_id)
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::not_found("device not found"));
    }
    sqlx::query("DELETE FROM messaging.one_time_keys WHERE device_id = $1 AND claimed_at IS NULL")
        .bind(device_id)
        .execute(&mut *tx)
        .await?;
    append_key_log(
        &mut tx,
        user.user_id,
        device_id,
        "revoke",
        &identity_key,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// List a user's devices with their public identity keys. This never returns
/// private key material: it lets a client resolve the `sender_device_id` of a
/// message to the Olm session it belongs to, and lets peers notice key changes
/// (new or revoked devices). Revoked devices are included with `revoked_at`
/// set so old messages remain attributable. Peers only see approved devices;
/// the owner also sees devices still waiting for approval.
pub async fn list_devices(
    State(state): State<AppState>,
    user: AuthUser,
    Path(target): Path<Uuid>,
) -> ApiResult<Json<DeviceListResponse>> {
    let own = target == user.user_id;
    if !own {
        if chummatag_database::safety::blocks_between(&state.pool, user.user_id, target).await? {
            return Err(ApiError::forbidden("this user is not available"));
        }
        if !shares_conversation(&state.pool, user.user_id, target).await? {
            return Err(ApiError::forbidden(
                "you can only see devices of people you are chatting with",
            ));
        }
    }
    let rows: Vec<DeviceListRow> = sqlx::query_as(
        "SELECT device_id, identity_key, created_at, revoked_at, approved_at
             FROM messaging.device_identities
             WHERE user_id = $1 AND ($2 OR approved_at IS NOT NULL)
             ORDER BY created_at ASC",
    )
    .bind(target)
    .bind(own)
    .fetch_all(&state.pool)
    .await?;
    let devices = rows
        .into_iter()
        .map(
            |(device_id, identity_key, created_at, revoked_at, approved_at)| DeviceView {
                device_id,
                identity_key,
                created_at,
                revoked_at,
                approved_at,
            },
        )
        .collect();
    let approval_pin_set = if own {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messaging.device_approval_pins WHERE user_id = $1)",
        )
        .bind(target)
        .fetch_one(&state.pool)
        .await?
    } else {
        false
    };
    Ok(Json(DeviceListResponse {
        devices,
        approval_pin_set,
    }))
}
