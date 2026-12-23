//! Chat REST handlers and shared message logic.

use std::collections::HashSet;
use std::path::PathBuf;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use chummatag_authentication::AuthUser;
use chummatag_common::{
    validation::{self, ValidationCode, ValidationIssue},
    ApiError, ApiJson, ApiResult,
};
use chummatag_contracts::{
    AttachmentUploadResponse, ConversationListResponse, ConversationStarter,
    ConversationStartersResponse, ConversationSummary, DeviceEnvelope, InternalConversationMembers,
    InternalCreateConversationRequest, MarkReadRequest, Message, MessageEnvelope, MessageKind,
    MessageListResponse, PeerSummary, SendMessageRequest,
};

use crate::AppState;

const MAX_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;
const ATTACHMENTS_PER_HOUR: i64 = 30;
const ATTACHMENT_BYTES_PER_DAY: i64 = 200 * 1024 * 1024;
const MESSAGES_PER_MINUTE: i64 = 30;
const MAX_ENVELOPES_PER_MESSAGE: usize = 20;
const MAX_CIPHERTEXT_BYTES: usize = 64 * 1024;

/// Opaque ciphertext is still validated as *data*: non-empty, bounded and free
/// of control characters. Its format is the client crypto layer's business.
fn validate_ciphertext(raw: &str) -> Result<String, ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(ValidationIssue::new(
            ValidationCode::Required,
            "ciphertext is empty",
        ));
    }
    if value.len() > MAX_CIPHERTEXT_BYTES {
        return Err(ValidationIssue::new(
            ValidationCode::PayloadTooLarge,
            "encrypted message is too large",
        ));
    }
    if value.chars().any(|c| c.is_control()) || validation::text::has_bidi_control(value) {
        return Err(ValidationIssue::new(
            ValidationCode::UnsafeUnicode,
            "ciphertext contains control characters",
        ));
    }
    Ok(value.to_string())
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub id: Uuid,
    pub match_id: Uuid,
    pub user_a: Uuid,
    pub user_b: Uuid,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

impl Conversation {
    pub fn peer(&self, user_id: Uuid) -> Uuid {
        if self.user_a == user_id {
            self.user_b
        } else {
            self.user_a
        }
    }
}

pub async fn load_conversation(
    pool: &sqlx::PgPool,
    conversation_id: Uuid,
    user_id: Uuid,
) -> ApiResult<(Conversation, Uuid)> {
    let row: Option<(Uuid, Uuid, Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT c.id, c.match_id, c.user_a, c.user_b, c.status, c.created_at
         FROM messaging.conversations c
         JOIN messaging.conversation_participants p ON p.conversation_id = c.id
         WHERE c.id = $1 AND p.user_id = $2 AND p.deleted_at IS NULL",
    )
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let Some((id, match_id, user_a, user_b, status, created_at)) = row else {
        return Err(ApiError::not_found("conversation not found"));
    };
    let conversation = Conversation {
        id,
        match_id,
        user_a,
        user_b,
        status,
        created_at,
    };
    let peer = conversation.peer(user_id);
    Ok((conversation, peer))
}

pub async fn participants(pool: &sqlx::PgPool, conversation_id: Uuid) -> ApiResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM messaging.conversation_participants
         WHERE conversation_id = $1 AND deleted_at IS NULL",
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await?)
}

type MessageRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    String,
    Option<Uuid>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Uuid>,
);

fn message_from_row(row: MessageRow) -> Message {
    Message {
        id: row.0,
        conversation_id: row.1,
        sender_id: row.2,
        kind: row.3,
        body: row.4,
        attachment_id: row.5,
        created_at: row.6,
        delivered_at: row.7,
        read_at: row.8,
        attachment_url: row.9,
        ciphertext: row.10,
        message_type: row.11,
        sender_device_id: row.12,
        envelopes: Vec::new(),
    }
}

const MESSAGE_SELECT: &str = "SELECT m.id, m.conversation_id, m.sender_id, m.kind, m.body,
       m.attachment_id, m.created_at, m.delivered_at, m.read_at, a.storage_path,
       m.ciphertext, m.message_type, m.sender_device_id
FROM messaging.messages m
LEFT JOIN messaging.attachments a ON a.id = m.attachment_id";

pub async fn load_message_for_push(
    pool: &sqlx::PgPool,
    message_id: Uuid,
) -> ApiResult<Option<(Message, Vec<Uuid>)>> {
    let row: Option<MessageRow> = sqlx::query_as(&format!(
        "{MESSAGE_SELECT} WHERE m.id = $1 AND m.deleted_at IS NULL"
    ))
    .bind(message_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let message = message_from_row(row);
    let recipients = participants(pool, message.conversation_id).await?;
    Ok(Some((message, recipients)))
}

async fn notify(
    conn: &mut sqlx::PgConnection,
    payload: &crate::ChatNotify,
) -> Result<(), sqlx::Error> {
    let body = serde_json::to_string(payload).unwrap_or_default();
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(crate::NOTIFY_CHANNEL)
        .bind(body)
        .execute(conn)
        .await?;
    Ok(())
}

async fn peer_summary(state: &AppState, user_id: Uuid) -> ApiResult<PeerSummary> {
    let profiles = state
        .profiles
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("profile service is not configured"))?;
    let p = profiles.profile(user_id).await?;
    Ok(PeerSummary {
        user_id,
        display_name: p.display_name,
        avatar_url: p.avatar_url,
    })
}

async fn last_message(pool: &sqlx::PgPool, conversation_id: Uuid) -> ApiResult<Option<Message>> {
    let row: Option<MessageRow> = sqlx::query_as(&format!(
        "{MESSAGE_SELECT} WHERE m.conversation_id = $1 AND m.deleted_at IS NULL
         ORDER BY m.created_at DESC LIMIT 1"
    ))
    .bind(conversation_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(message_from_row))
}

async fn unread_count(pool: &sqlx::PgPool, conversation_id: Uuid, user_id: Uuid) -> ApiResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM messaging.messages m
         JOIN messaging.conversation_participants p
           ON p.conversation_id = m.conversation_id AND p.user_id = $2
         WHERE m.conversation_id = $1 AND m.sender_id <> $2 AND m.deleted_at IS NULL
           AND (p.last_read_at IS NULL OR m.created_at > p.last_read_at)",
    )
    .bind(conversation_id)
    .bind(user_id)
    .fetch_one(pool)
    .await?)
}

async fn summary_for(
    state: &AppState,
    conversation: &Conversation,
    user_id: Uuid,
) -> ApiResult<ConversationSummary> {
    let peer = conversation.peer(user_id);
    let last = last_message(&state.pool, conversation.id).await?;
    let unread = unread_count(&state.pool, conversation.id, user_id).await?;
    Ok(ConversationSummary {
        id: conversation.id,
        match_id: conversation.match_id,
        peer: peer_summary(state, peer).await?,
        updated_at: last
            .as_ref()
            .map(|m| m.created_at)
            .unwrap_or(conversation.created_at),
        last_message: last,
        unread_count: unread,
        status: conversation.status.clone(),
    })
}

pub async fn list_conversations(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<ConversationListResponse>> {
    let rows: Vec<(Uuid, Uuid, Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT c.id, c.match_id, c.user_a, c.user_b, c.status, c.created_at
         FROM messaging.conversations c
         JOIN messaging.conversation_participants p
           ON p.conversation_id = c.id AND p.user_id = $1 AND p.deleted_at IS NULL
         WHERE c.status = 'active'
         ORDER BY c.created_at DESC LIMIT 100",
    )
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    let mut conversations = Vec::with_capacity(rows.len());
    for (id, match_id, user_a, user_b, status, created_at) in rows {
        let conversation = Conversation {
            id,
            match_id,
            user_a,
            user_b,
            status,
            created_at,
        };
        conversations.push(summary_for(&state, &conversation, user.user_id).await?);
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    Ok(Json(ConversationListResponse { conversations }))
}

pub async fn get_conversation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<ConversationSummary>> {
    let (conversation, _) = load_conversation(&state.pool, id, user.user_id).await?;
    Ok(Json(
        summary_for(&state, &conversation, user.user_id).await?,
    ))
}

#[derive(Deserialize)]
pub struct BeforeQuery {
    #[serde(default)]
    pub before: Option<DateTime<Utc>>,
    #[serde(default)]
    pub limit: Option<i64>,
}

pub async fn list_messages(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(query): Query<BeforeQuery>,
) -> ApiResult<Json<MessageListResponse>> {
    load_conversation(&state.pool, id, user.user_id).await?;
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let rows: Vec<MessageRow> = sqlx::query_as(&format!(
        "{MESSAGE_SELECT}
         WHERE m.conversation_id = $1 AND m.deleted_at IS NULL
           AND ($2::timestamptz IS NULL OR m.created_at < $2)
         ORDER BY m.created_at DESC LIMIT $3"
    ))
    .bind(id)
    .bind(query.before)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await?;
    let has_more = rows.len() as i64 > limit;
    let mut messages: Vec<Message> = rows
        .into_iter()
        .take(limit as usize)
        .map(message_from_row)
        .collect();
    messages.reverse();
    // Attach only the envelopes addressed to this user's own devices; other
    // participants' ciphertexts never reach the client.
    let ids: Vec<Uuid> = messages.iter().map(|message| message.id).collect();
    if !ids.is_empty() {
        let rows: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
            "SELECT e.message_id, e.recipient_device_id, e.ciphertext, e.message_type
             FROM messaging.message_envelopes e
             JOIN messaging.device_identities d ON d.device_id = e.recipient_device_id
             WHERE e.message_id = ANY($1) AND d.user_id = $2",
        )
        .bind(&ids)
        .bind(user.user_id)
        .fetch_all(&state.pool)
        .await?;
        for (message_id, recipient_device_id, ciphertext, message_type) in rows {
            if let Some(message) = messages.iter_mut().find(|m| m.id == message_id) {
                message.envelopes.push(MessageEnvelope {
                    recipient_device_id,
                    ciphertext,
                    message_type,
                });
            }
        }
    }
    Ok(Json(MessageListResponse { messages, has_more }))
}

/// The envelopes of one message addressed to a user's devices.
pub async fn envelopes_for_user(
    pool: &sqlx::PgPool,
    message_id: Uuid,
    user_id: Uuid,
) -> ApiResult<Vec<MessageEnvelope>> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT e.recipient_device_id, e.ciphertext, e.message_type
         FROM messaging.message_envelopes e
         JOIN messaging.device_identities d ON d.device_id = e.recipient_device_id
         WHERE e.message_id = $1 AND d.user_id = $2",
    )
    .bind(message_id)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(recipient_device_id, ciphertext, message_type)| MessageEnvelope {
                recipient_device_id,
                ciphertext,
                message_type,
            },
        )
        .collect())
}

/// Core send path, shared by the REST handler and tests.
pub async fn send_message_core(
    state: &AppState,
    conversation_id: Uuid,
    sender: Uuid,
    body: SendMessageRequest,
) -> ApiResult<Message> {
    let (conversation, peer) = load_conversation(&state.pool, conversation_id, sender).await?;
    if conversation.status != "active" {
        return Err(ApiError::conflict("this conversation is closed"));
    }
    if chummatag_database::safety::blocks_between(&state.pool, sender, peer).await? {
        return Err(ApiError::forbidden(
            "this conversation is no longer available",
        ));
    }
    if let Some(action) = chummatag_database::safety::active_restriction(
        &state.pool,
        sender,
        chummatag_database::safety::MESSAGING_RESTRICTIONS,
    )
    .await?
    {
        tracing::info!(%sender, %action, "restricted account tried to message");
        return Err(ApiError::forbidden(
            "your account is currently restricted from messaging",
        ));
    }

    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messaging.messages
         WHERE sender_id = $1 AND created_at > now() - interval '1 minute'",
    )
    .bind(sender)
    .fetch_one(&state.pool)
    .await?;
    if recent >= MESSAGES_PER_MINUTE {
        return Err(ApiError::too_many("you're sending messages too quickly"));
    }

    let text = validation::validate_message(body.body.as_deref().unwrap_or_default())?;
    let ciphertext = body
        .ciphertext
        .as_deref()
        .map(validate_ciphertext)
        .transpose()?;
    if ciphertext.is_some() && !text.is_empty() {
        return Err(ApiError::unprocessable(
            "send either plaintext or ciphertext, not both",
        ));
    }
    if !body.envelopes.is_empty() && (ciphertext.is_some() || !text.is_empty()) {
        return Err(ApiError::unprocessable(
            "send either per-device envelopes or one ciphertext/plaintext, not both",
        ));
    }
    if ciphertext.is_some()
        && !matches!(
            body.message_type.as_deref(),
            Some("pre_key") | Some("normal")
        )
    {
        return Err(ApiError::unprocessable(
            "encrypted messages need a message_type of pre_key or normal",
        ));
    }
    // Encrypted messages must come from a registered, non-revoked device so
    // recipients can pick the right Olm session to decrypt with.
    if (ciphertext.is_some() || !body.envelopes.is_empty()) && body.device_id.is_none() {
        return Err(ApiError::unprocessable(
            "encrypted messages must name the sending device",
        ));
    }
    if let Some(device_id) = body.device_id {
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messaging.device_identities
               WHERE device_id = $1 AND user_id = $2 AND revoked_at IS NULL
                 AND approved_at IS NOT NULL)",
        )
        .bind(device_id)
        .bind(sender)
        .fetch_one(&state.pool)
        .await?;
        if !active {
            return Err(ApiError::forbidden(
                "this device is not registered to your account",
            ));
        }
    }
    match body.kind {
        MessageKind::Text => {
            // Attachments are only valid on image messages; letting text
            // messages reference one would expose another conversation's media.
            if body.attachment_id.is_some() {
                return Err(ApiError::unprocessable(
                    "only image messages can include an attachment",
                ));
            }
            if text.is_empty() && ciphertext.is_none() && body.envelopes.is_empty() {
                return Err(ApiError::unprocessable("message text is required"));
            }
            // Once either side has an encryption device, plaintext is a
            // downgrade: the server could read it and the peer could forge it.
            if ciphertext.is_none() && body.envelopes.is_empty() {
                let e2ee_available: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM messaging.device_identities
                       WHERE user_id IN ($1, $2) AND revoked_at IS NULL)",
                )
                .bind(sender)
                .bind(peer)
                .fetch_one(&state.pool)
                .await?;
                if e2ee_available {
                    return Err(ApiError::unprocessable(
                        "this conversation is encrypted; send ciphertext or envelopes",
                    ));
                }
            }
            if text.chars().count() > 4000 {
                return Err(ApiError::unprocessable(
                    "message is too long (4000 characters max)",
                ));
            }
        }
        MessageKind::Image => {
            let Some(attachment_id) = body.attachment_id else {
                return Err(ApiError::unprocessable(
                    "image messages need an attachment_id",
                ));
            };
            let attachment_mime: Option<String> = sqlx::query_scalar(
                "SELECT mime FROM messaging.attachments
                   WHERE id = $1 AND conversation_id = $2 AND uploader_id = $3",
            )
            .bind(attachment_id)
            .bind(conversation_id)
            .bind(sender)
            .fetch_optional(&state.pool)
            .await?;
            let Some(attachment_mime) = attachment_mime else {
                return Err(ApiError::forbidden(
                    "attachment does not belong to this conversation",
                ));
            };
            // An end-to-end encrypted attachment is useless to the recipient
            // without the key, and the key only travels in an encrypted message.
            if attachment_mime == "application/octet-stream"
                && ciphertext.is_none()
                && body.envelopes.is_empty()
            {
                return Err(ApiError::unprocessable(
                    "encrypted attachments must be sent in an encrypted message that carries the key",
                ));
            }
        }
    }

    let mut tx = state.pool.begin().await?;
    let has_envelopes = !body.envelopes.is_empty();
    let row: MessageRow = sqlx::query_as(
        "INSERT INTO messaging.messages
            (id, conversation_id, sender_id, kind, body, attachment_id, delivered_at,
             ciphertext, message_type, sender_device_id, has_envelopes)
         VALUES ($1, $2, $3, $4, $5, $6, now(), $7, $8, $9, $10)
         RETURNING id, conversation_id, sender_id, kind, body, attachment_id,
                   created_at, delivered_at, read_at,
                   (SELECT storage_path FROM messaging.attachments WHERE id = $6),
                   ciphertext, message_type, sender_device_id",
    )
    .bind(Uuid::now_v7())
    .bind(conversation_id)
    .bind(sender)
    .bind(body.kind.as_str())
    .bind(&text)
    .bind(body.attachment_id)
    .bind(&ciphertext)
    .bind(body.message_type.as_deref())
    .bind(body.device_id)
    .bind(has_envelopes)
    .fetch_one(&mut *tx)
    .await?;
    let message = message_from_row(row);
    store_envelopes(&mut tx, message.id, &conversation, body.envelopes).await?;
    notify(
        &mut tx,
        &crate::ChatNotify::Message {
            message_id: message.id,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(message)
}

/// Validate and store per-device envelopes. Every recipient must be an active
/// device of one of the two conversation participants.
async fn store_envelopes(
    tx: &mut sqlx::PgTransaction<'_>,
    message_id: Uuid,
    conversation: &Conversation,
    envelopes: Vec<DeviceEnvelope>,
) -> ApiResult<()> {
    if envelopes.is_empty() {
        return Ok(());
    }
    if envelopes.len() > MAX_ENVELOPES_PER_MESSAGE {
        return Err(ApiError::unprocessable("too many device envelopes"));
    }
    let mut seen = HashSet::new();
    for envelope in &envelopes {
        if !seen.insert(envelope.recipient_device_id) {
            return Err(ApiError::unprocessable(
                "duplicate recipient device in envelopes",
            ));
        }
        let ciphertext = envelope.ciphertext.trim();
        if ciphertext.is_empty() || ciphertext.len() > MAX_CIPHERTEXT_BYTES {
            return Err(ApiError::unprocessable("invalid envelope ciphertext"));
        }
        if ciphertext.chars().any(|c| c.is_control())
            || validation::text::has_bidi_control(ciphertext)
        {
            return Err(ApiError::from(ValidationIssue::new(
                ValidationCode::UnsafeUnicode,
                "envelope ciphertext contains control characters",
            )));
        }
        if !matches!(envelope.message_type.as_str(), "pre_key" | "normal") {
            return Err(ApiError::unprocessable("invalid envelope message type"));
        }
    }
    let device_ids: Vec<Uuid> = envelopes
        .iter()
        .map(|envelope| envelope.recipient_device_id)
        .collect();
    let owners: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT device_id, user_id FROM messaging.device_identities
         WHERE device_id = ANY($1) AND revoked_at IS NULL",
    )
    .bind(&device_ids)
    .fetch_all(&mut **tx)
    .await?;
    if owners.len() != device_ids.len() {
        return Err(ApiError::forbidden(
            "an envelope targets an unknown or revoked device",
        ));
    }
    for (_, owner) in &owners {
        if *owner != conversation.user_a && *owner != conversation.user_b {
            return Err(ApiError::forbidden("an envelope targets a non-participant"));
        }
    }
    for envelope in envelopes {
        sqlx::query(
            "INSERT INTO messaging.message_envelopes
                (message_id, recipient_device_id, ciphertext, message_type)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(message_id)
        .bind(envelope.recipient_device_id)
        .bind(envelope.ciphertext.trim())
        .bind(&envelope.message_type)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

pub async fn send_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<SendMessageRequest>,
) -> ApiResult<Json<Message>> {
    Ok(Json(
        send_message_core(&state, id, user.user_id, body).await?,
    ))
}

pub async fn mark_read_core(
    state: &AppState,
    conversation_id: Uuid,
    user_id: Uuid,
    message_id: Uuid,
) -> ApiResult<()> {
    load_conversation(&state.pool, conversation_id, user_id).await?;
    let mut tx = state.pool.begin().await?;
    let exists: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT created_at FROM messaging.messages
         WHERE id = $1 AND conversation_id = $2 AND deleted_at IS NULL",
    )
    .bind(message_id)
    .bind(conversation_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(read_up_to) = exists else {
        return Err(ApiError::not_found("message not found"));
    };
    sqlx::query(
        "UPDATE messaging.messages SET read_at = now()
         WHERE conversation_id = $1 AND sender_id <> $2 AND read_at IS NULL
           AND created_at <= $3",
    )
    .bind(conversation_id)
    .bind(user_id)
    .bind(read_up_to)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE messaging.conversation_participants
         SET last_read_message_id = $3, last_read_at = now()
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conversation_id)
    .bind(user_id)
    .bind(message_id)
    .execute(&mut *tx)
    .await?;
    notify(
        &mut tx,
        &crate::ChatNotify::Read {
            conversation_id,
            reader_id: user_id,
            message_id,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn mark_read(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<MarkReadRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    mark_read_core(&state, id, user.user_id, body.message_id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AttachmentBody {
    pub mime: String,
    pub data_base64: String,
    /// True when the bytes are already end-to-end encrypted: the server stores
    /// them opaquely and never needs to interpret them. The decryption key
    /// travels inside the encrypted message that references the attachment.
    #[serde(default)]
    pub encrypted: bool,
}

pub async fn upload_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<AttachmentBody>,
) -> ApiResult<Json<AttachmentUploadResponse>> {
    load_conversation(&state.pool, conversation_id, user.user_id).await?;
    if let Some(action) = chummatag_database::safety::active_restriction(
        &state.pool,
        user.user_id,
        chummatag_database::safety::MESSAGING_RESTRICTIONS,
    )
    .await?
    {
        tracing::info!(user_id = %user.user_id, %action, "restricted account tried to upload");
        return Err(ApiError::forbidden(
            "your account is currently restricted from messaging",
        ));
    }
    // Encrypted uploads are opaque: their real type is hidden from the server,
    // so they are stored as generic binary with no mime validation.
    let ext = if body.encrypted {
        "bin"
    } else {
        match body.mime.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => {
                return Err(ApiError::unprocessable(
                    "attachment must be png, jpeg or webp",
                ))
            }
        }
    };
    let stored_mime = if body.encrypted {
        "application/octet-stream".to_string()
    } else {
        body.mime.clone()
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body.data_base64.trim())
        .map_err(|_| ApiError::bad_request("data_base64 is not valid base64"))?;
    if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(ApiError::unprocessable(
            "attachment must be between 1 byte and 5 MB",
        ));
    }
    if !body.encrypted {
        // The declared type must match the bytes; encrypted uploads are opaque
        // by design and are size-checked only.
        validation::media::validate_image(&body.mime, &bytes, MAX_ATTACHMENT_BYTES)?;
    }
    // Per-user quotas bound disk and bandwidth abuse by a single account.
    let (recent, daily_bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '1 hour'),
                coalesce(sum(size_bytes) FILTER (WHERE created_at > now() - interval '1 day'), 0)::bigint
         FROM messaging.attachments WHERE uploader_id = $1",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;
    if recent >= ATTACHMENTS_PER_HOUR || daily_bytes + bytes.len() as i64 > ATTACHMENT_BYTES_PER_DAY
    {
        return Err(ApiError::too_many(
            "attachment upload limit reached; try again later",
        ));
    }
    let dir = PathBuf::from(&state.settings.uploads_dir).join("chat");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;
    let filename = format!("{}.{}", Uuid::now_v7(), ext);
    tokio::fs::write(dir.join(&filename), &bytes)
        .await
        .map_err(|e| ApiError::Internal(anyhow::Error::new(e)))?;
    let url = format!("/media/chat/{filename}");
    let id = Uuid::now_v7();
    if let Err(err) = sqlx::query(
        "INSERT INTO messaging.attachments
            (id, conversation_id, uploader_id, storage_path, mime, size_bytes)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(conversation_id)
    .bind(user.user_id)
    .bind(&url)
    .bind(&stored_mime)
    .bind(bytes.len() as i64)
    .execute(&state.pool)
    .await
    {
        // Never leave an orphaned file behind when the row cannot be written.
        let _ = tokio::fs::remove_file(dir.join(&filename)).await;
        return Err(err.into());
    }
    Ok(Json(AttachmentUploadResponse {
        attachment_id: id,
        url,
        mime: stored_mime,
        size: bytes.len() as i64,
    }))
}

/// Authenticated media download: a file is only served to a participant of
/// the conversation it belongs to (and never across a block). Knowing the URL
/// is not authorization.
pub async fn download_attachment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(file): Path<String>,
) -> ApiResult<Response> {
    // Only server-generated names can exist; reject traversal outright.
    if file.is_empty()
        || file.len() > 80
        || file.contains("..")
        || file.contains('/')
        || file.contains('\\')
    {
        return Err(ApiError::not_found("attachment not found"));
    }
    let storage_path = format!("/media/chat/{file}");
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT conversation_id, mime FROM messaging.attachments WHERE storage_path = $1",
    )
    .bind(&storage_path)
    .fetch_optional(&state.pool)
    .await?;
    let Some((conversation_id, mime)) = row else {
        return Err(ApiError::not_found("attachment not found"));
    };
    let (_, peer) = load_conversation(&state.pool, conversation_id, user.user_id).await?;
    if chummatag_database::safety::blocks_between(&state.pool, user.user_id, peer).await? {
        return Err(ApiError::not_found("attachment not found"));
    }

    let path = PathBuf::from(&state.settings.uploads_dir)
        .join("chat")
        .join(&file);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found("attachment not found"))
        }
        Err(err) => return Err(ApiError::Internal(anyhow::Error::new(err))),
    };
    let content_type = HeaderValue::from_str(&mime)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment"),
            ),
        ],
        bytes,
    )
        .into_response())
}

pub async fn delete_conversation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let result = sqlx::query(
        "UPDATE messaging.conversation_participants SET deleted_at = now()
         WHERE conversation_id = $1 AND user_id = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(user.user_id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("conversation not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn starters() -> Json<ConversationStartersResponse> {
    let starters = [
        (
            "opener",
            "What's the best thing that happened to you today?",
        ),
        (
            "opener",
            "Coffee, books or live music — pick one and defend it.",
        ),
        ("opener", "What are you up to this weekend?"),
        ("local", "What's your favorite spot around here?"),
        ("playful", "Two truths and a lie about you. Go."),
        (
            "thoughtful",
            "What's something you changed your mind about recently?",
        ),
    ]
    .into_iter()
    .map(|(category, text)| ConversationStarter {
        category: category.into(),
        text: text.into(),
    })
    .collect();
    Json(ConversationStartersResponse { starters })
}

// ---------------------------------------------------------------------------
// Internal API
// ---------------------------------------------------------------------------

pub async fn internal_create_conversation(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<InternalCreateConversationRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.user_a == body.user_b {
        return Err(ApiError::unprocessable(
            "a conversation needs two different users",
        ));
    }
    if chummatag_database::safety::blocks_between(&state.pool, body.user_a, body.user_b).await? {
        return Err(ApiError::forbidden(
            "a conversation cannot be created for a blocked pair",
        ));
    }
    // A conversation may only exist for an active one-to-one match between
    // exactly these two users. Read-only cross-schema authorization fact from
    // the matching service, as with blocks/account status (single-database
    // MVP; matching still owns every write to this table).
    let match_row: Option<(Uuid, Uuid, String)> =
        sqlx::query_as("SELECT user_a, user_b, status FROM matching.matches WHERE id = $1")
            .bind(body.match_id)
            .fetch_optional(&state.pool)
            .await?;
    let match_is_valid = matches!(
        match_row,
        Some((user_a, user_b, ref status))
            if status == "active"
                && ((user_a == body.user_a && user_b == body.user_b)
                    || (user_a == body.user_b && user_b == body.user_a))
    );
    if !match_is_valid {
        return Err(ApiError::unprocessable(
            "a conversation needs an active match between the two users",
        ));
    }
    let (a, b) = (body.user_a.min(body.user_b), body.user_a.max(body.user_b));
    let mut tx = state.pool.begin().await?;
    // ON CONFLICT without a target covers both uniques: match_id and the
    // active-pair index. Concurrent requests for the same pair therefore end
    // with exactly one active conversation.
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO messaging.conversations (id, match_id, user_a, user_b)
         VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(body.match_id)
    .bind(a)
    .bind(b)
    .fetch_optional(&mut *tx)
    .await?;
    let conversation_id = match inserted {
        Some(id) => {
            for user in [a, b] {
                sqlx::query(
                    "INSERT INTO messaging.conversation_participants (conversation_id, user_id)
                     VALUES ($1, $2) ON CONFLICT DO NOTHING",
                )
                .bind(id)
                .bind(user)
                .execute(&mut *tx)
                .await?;
            }
            id
        }
        None => {
            // The match or the pair already has a conversation; return it
            // instead of failing or creating a second one.
            sqlx::query_scalar(
                "SELECT id FROM messaging.conversations
                 WHERE match_id = $1
                    OR (user_a = $2 AND user_b = $3 AND status = 'active')
                 ORDER BY created_at LIMIT 1",
            )
            .bind(body.match_id)
            .bind(a)
            .bind(b)
            .fetch_one(&mut *tx)
            .await?
        }
    };
    tx.commit().await?;
    Ok(Json(
        json!({ "id": conversation_id, "created": inserted.is_some() }),
    ))
}

pub async fn internal_close_conversation(
    State(state): State<AppState>,
    Path(match_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE messaging.conversations SET status = 'closed', closed_at = now()
         WHERE match_id = $1 AND status = 'active' RETURNING id",
    )
    .bind(match_id)
    .fetch_all(&mut *tx)
    .await?;
    for id in &ids {
        notify(
            &mut tx,
            &crate::ChatNotify::ConversationClosed {
                conversation_id: *id,
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "closed": ids.len() })))
}

/// Internal: who participates in a conversation, so another service can
/// validate a client-supplied conversation id without reading chat's schema.
pub async fn internal_conversation_members(
    State(state): State<AppState>,
    Path(conversation_id): Path<Uuid>,
) -> ApiResult<Json<InternalConversationMembers>> {
    let user_ids = participants(&state.pool, conversation_id).await?;
    if user_ids.is_empty() {
        return Err(ApiError::not_found("conversation"));
    }
    Ok(Json(InternalConversationMembers {
        conversation_id,
        user_ids,
    }))
}

pub async fn internal_purge(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tx = state.pool.begin().await?;
    // Erase the user's message content (erasure request) but keep the row
    // skeleton so the peer's ordering and read state stay coherent. Messages
    // are erased before attachments so the attachment FK's ON DELETE SET NULL
    // only touches already-soft-deleted rows.
    sqlx::query(
        "DELETE FROM messaging.message_envelopes
         WHERE message_id IN (SELECT id FROM messaging.messages WHERE sender_id = $1)",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE messaging.messages
         SET deleted_at = now(), body = '', ciphertext = NULL,
             message_type = NULL, sender_device_id = NULL, has_envelopes = false
         WHERE sender_id = $1",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    let paths: Vec<String> = sqlx::query_scalar(
        "DELETE FROM messaging.attachments WHERE uploader_id = $1 RETURNING storage_path",
    )
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await?;
    // Device identities, their prekeys and any envelopes addressed to them
    // are the user's data too (the FK cascades handle the children).
    sqlx::query("DELETE FROM messaging.device_identities WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    // Identity-key history has no FK to the device row and must go explicitly.
    sqlx::query("DELETE FROM messaging.device_identity_history WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE messaging.conversation_participants SET deleted_at = now() WHERE user_id = $1",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    let closed: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE messaging.conversations SET status = 'closed', closed_at = now()
         WHERE (user_a = $1 OR user_b = $1) AND status = 'active' RETURNING id",
    )
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    for path in paths {
        let file = PathBuf::from(&state.settings.uploads_dir).join(
            path.trim_start_matches("/media/")
                .replace('/', std::path::MAIN_SEPARATOR_STR),
        );
        let _ = tokio::fs::remove_file(file).await;
    }
    Ok(Json(
        json!({ "ok": true, "closed_conversations": closed.len() }),
    ))
}
