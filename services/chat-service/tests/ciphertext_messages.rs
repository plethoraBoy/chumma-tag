//! Encrypted message storage: the server keeps opaque ciphertext and never
//! requires plaintext for an encrypted text message. Encrypted messages are
//! bound to the sending device.

use std::sync::Arc;

use base64::Engine;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_chat::e2ee::{approve_device, claim_bundle, register_device, revoke_device};
use chummatag_chat::handlers::{
    internal_create_conversation, list_messages, send_message_core, upload_attachment,
    AttachmentBody, BeforeQuery,
};
use chummatag_chat::{AppState, ChatEnvelope};
use chummatag_common::ApiError;
use chummatag_contracts::{
    device_approval_message, DeviceApprovalRequest, DeviceEnvelope, DeviceKeyUpload,
    InternalCreateConversationRequest, MessageKind, OneTimeKeyUpload, SendMessageRequest,
};
use chummatag_test_utils::TestDb;
use tokio::sync::broadcast;
use uuid::Uuid;

async fn setup() -> Option<(TestDb, AppState)> {
    if !chummatag_test_utils::db_available().await {
        return None;
    }
    let db = TestDb::create().await.expect("test database");
    let settings = chummatag_config::Settings::load().expect("settings");
    let tokens = TokenService::from_settings(&settings).expect("tokens");
    let (events, _) = broadcast::channel::<ChatEnvelope>(16);
    let state = AppState {
        pool: db.pool.clone(),
        settings: Arc::new(settings),
        tokens,
        profiles: None,
        events,
    };
    Some((db, state))
}

fn auth(user_id: Uuid) -> AuthUser {
    AuthUser {
        user_id,
        session_id: Uuid::new_v4(),
        roles: vec!["user".into()],
    }
}

async fn open_conversation(state: &AppState, a: Uuid, b: Uuid) -> Uuid {
    let (user_a, user_b) = (a.min(b), a.max(b));
    let match_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO matching.matches (id, pair_id, user_a, user_b)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(match_id)
    .bind(Uuid::now_v7())
    .bind(user_a)
    .bind(user_b)
    .execute(&state.pool)
    .await
    .unwrap();
    let response = internal_create_conversation(
        axum::extract::State(state.clone()),
        chummatag_common::ApiJson(InternalCreateConversationRequest {
            match_id,
            user_a,
            user_b,
        }),
    )
    .await
    .unwrap()
    .0;
    response["id"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .expect("conversation id")
}

fn identity(device: Uuid) -> String {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(device.as_bytes());
    bytes[16..].copy_from_slice(device.as_bytes());
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
}

/// Register a device and return its signing account (for approvals).
async fn register(state: &AppState, user: Uuid, device: Uuid) -> vodozemac::olm::Account {
    let account = vodozemac::olm::Account::new();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(user),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: device,
            identity_key: identity(device),
            signing_key: account.ed25519_key().to_base64(),
            one_time_keys: vec![OneTimeKeyUpload {
                key_id: "k1".into(),
                public_key: base64::engine::general_purpose::STANDARD_NO_PAD.encode([7u8; 32]),
            }],
        }),
    )
    .await
    .unwrap();
    account
}

/// Approve `device` with a signature from `approver` (which must be approved).
async fn approve(
    state: &AppState,
    user: Uuid,
    approver_device: Uuid,
    approver: &vodozemac::olm::Account,
    device: Uuid,
) {
    let message = device_approval_message(user, device, &identity(device));
    let signature = approver.sign(message.as_bytes()).to_base64();
    let _ = approve_device(
        axum::extract::State(state.clone()),
        auth(user),
        axum::extract::Path(device),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: approver_device,
            signature,
        }),
    )
    .await
    .unwrap();
}

fn encrypted(device_id: Option<Uuid>) -> SendMessageRequest {
    SendMessageRequest {
        kind: MessageKind::Text,
        body: None,
        ciphertext: Some(r#"{"type":0,"body":"b3BhcXVlIGNpcGhlcnRleHQ"}"#.into()),
        message_type: Some("pre_key".into()),
        device_id,
        envelopes: vec![],
        attachment_id: None,
    }
}

#[tokio::test]
async fn ciphertext_messages_are_stored_opaque_and_validated() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open_conversation(&state, a, b).await;
    let device = Uuid::new_v4();
    register(&state, a, device).await;

    // A ciphertext-only text message from a registered device is accepted and
    // stored without plaintext.
    let sent = send_message_core(&state, conversation, a, encrypted(Some(device)))
        .await
        .unwrap();
    assert_eq!(sent.body, "");
    assert!(sent.ciphertext.is_some());
    assert_eq!(sent.message_type.as_deref(), Some("pre_key"));
    assert_eq!(sent.sender_device_id, Some(device));

    let (body, ciphertext, sender_device): (String, Option<String>, Option<Uuid>) = sqlx::query_as(
        "SELECT body, ciphertext, sender_device_id FROM messaging.messages WHERE id = $1",
    )
    .bind(sent.id)
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(body, "", "no plaintext is stored for encrypted messages");
    assert!(ciphertext.is_some());
    assert_eq!(sender_device, Some(device));

    // Plaintext and ciphertext together are rejected.
    let mixed = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Text,
            body: Some("hello".into()),
            ciphertext: Some("{\"type\":1,\"body\":\"AAAA\"}".into()),
            message_type: Some("normal".into()),
            device_id: Some(device),
            envelopes: vec![],
            attachment_id: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(mixed, ApiError::Unprocessable(_)));

    // Encrypted messages must declare their Olm message type.
    let untyped = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Text,
            body: None,
            ciphertext: Some("{\"type\":1,\"body\":\"AAAA\"}".into()),
            message_type: None,
            device_id: Some(device),
            envelopes: vec![],
            attachment_id: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(untyped, ApiError::Unprocessable(_)));

    // Encrypted messages must name the sending device.
    let anonymous = send_message_core(&state, conversation, a, encrypted(None))
        .await
        .unwrap_err();
    assert!(matches!(anonymous, ApiError::Unprocessable(_)));

    // Another account's device cannot send as `a`.
    let foreign = Uuid::new_v4();
    register(&state, b, foreign).await;
    let stolen = send_message_core(&state, conversation, a, encrypted(Some(foreign)))
        .await
        .unwrap_err();
    assert!(matches!(stolen, ApiError::Forbidden(_)));

    // Revoked devices cannot send either.
    let _ = revoke_device(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(device),
    )
    .await
    .unwrap();
    let revoked = send_message_core(&state, conversation, a, encrypted(Some(device)))
        .await
        .unwrap_err();
    assert!(matches!(revoked, ApiError::Forbidden(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn encrypted_attachments_are_opaque_and_need_a_key_message() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open_conversation(&state, a, b).await;
    let device = Uuid::new_v4();
    register(&state, a, device).await;

    // An encrypted upload hides its real type and is stored as opaque bytes.
    let uploaded = upload_attachment(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(conversation),
        chummatag_common::ApiJson(AttachmentBody {
            mime: "image/png".into(),
            data_base64: "b3BhcXVlIGVuY3J5cHRlZCBwYXlsb2Fk".into(),
            encrypted: true,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(uploaded.mime, "application/octet-stream");
    assert!(uploaded.url.ends_with(".bin"));
    let stored: (String, String) =
        sqlx::query_as("SELECT mime, storage_path FROM messaging.attachments WHERE id = $1")
            .bind(uploaded.attachment_id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(stored.0, "application/octet-stream");

    // Referencing it from a message without ciphertext fails: the peer would
    // have no key.
    let keyless = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Image,
            body: None,
            ciphertext: None,
            message_type: None,
            device_id: Some(device),
            envelopes: vec![],
            attachment_id: Some(uploaded.attachment_id),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(keyless, ApiError::Unprocessable(_)));

    // With the encrypted message carrying the key it is accepted.
    let sent = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Image,
            body: None,
            ciphertext: Some("{\"type\":1,\"body\":\"AAAA\"}".into()),
            message_type: Some("normal".into()),
            device_id: Some(device),
            envelopes: vec![],
            attachment_id: Some(uploaded.attachment_id),
        },
    )
    .await
    .unwrap();
    assert_eq!(sent.attachment_id, Some(uploaded.attachment_id));
    assert!(sent.ciphertext.is_some());

    db.drop().await.unwrap();
}

#[tokio::test]
async fn envelopes_fan_out_per_device_and_are_filtered_per_user() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let conversation = open_conversation(&state, a, b).await;

    // Alice has one device, Bob two.
    let a_device = Uuid::new_v4();
    let (b_phone, b_tablet) = (Uuid::new_v4(), Uuid::new_v4());
    register(&state, a, a_device).await;
    let b_phone_signer = register(&state, b, b_phone).await;
    register(&state, b, b_tablet).await;
    // A second device starts pending until an existing device approves it.
    approve(&state, b, b_phone, &b_phone_signer, b_tablet).await;

    // Alice claims one bundle per Bob device.
    let bundles = claim_bundle(
        axum::extract::State(state.clone()),
        auth(a),
        axum::extract::Path(b),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(bundles.devices.len(), 2);
    let recipients: Vec<Uuid> = bundles
        .devices
        .iter()
        .map(|bundle| bundle.device_id)
        .collect();
    assert!(recipients.contains(&b_phone) && recipients.contains(&b_tablet));

    let sent = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Text,
            body: None,
            ciphertext: None,
            message_type: None,
            device_id: Some(a_device),
            envelopes: recipients
                .iter()
                .map(|device| DeviceEnvelope {
                    recipient_device_id: *device,
                    ciphertext: format!("opaque-{device}"),
                    message_type: "pre_key".into(),
                })
                .collect(),
            attachment_id: None,
        },
    )
    .await
    .unwrap();
    assert!(sent.ciphertext.is_none());
    assert!(
        sent.envelopes.is_empty(),
        "the sender gets no recipient envelopes back"
    );

    // Bob reads one envelope per device; Alice sees none of them.
    let read = |user: Uuid| {
        let state = state.clone();
        async move {
            list_messages(
                axum::extract::State(state),
                auth(user),
                axum::extract::Path(conversation),
                axum::extract::Query(BeforeQuery {
                    before: None,
                    limit: None,
                }),
            )
            .await
            .unwrap()
            .0
        }
    };
    let as_bob = read(b).await;
    let message = as_bob
        .messages
        .iter()
        .find(|message| message.id == sent.id)
        .expect("message");
    assert_eq!(message.envelopes.len(), 2);
    let devices: Vec<Uuid> = message
        .envelopes
        .iter()
        .map(|envelope| envelope.recipient_device_id)
        .collect();
    assert!(devices.contains(&b_phone) && devices.contains(&b_tablet));

    let as_alice = read(a).await;
    let message = as_alice
        .messages
        .iter()
        .find(|message| message.id == sent.id)
        .expect("message");
    assert!(
        message.envelopes.is_empty(),
        "envelopes only reach their recipient's devices"
    );

    // An envelope to a non-participant's device is rejected.
    let outsider_device = Uuid::new_v4();
    register(&state, Uuid::new_v4(), outsider_device).await;
    let rejected = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Text,
            body: None,
            ciphertext: None,
            message_type: None,
            device_id: Some(a_device),
            envelopes: vec![DeviceEnvelope {
                recipient_device_id: outsider_device,
                ciphertext: "x".into(),
                message_type: "normal".into(),
            }],
            attachment_id: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(rejected, ApiError::Forbidden(_)));

    // Duplicate recipient devices are rejected.
    let duplicate = send_message_core(
        &state,
        conversation,
        a,
        SendMessageRequest {
            kind: MessageKind::Text,
            body: None,
            ciphertext: None,
            message_type: None,
            device_id: Some(a_device),
            envelopes: vec![
                DeviceEnvelope {
                    recipient_device_id: b_phone,
                    ciphertext: "x".into(),
                    message_type: "normal".into(),
                },
                DeviceEnvelope {
                    recipient_device_id: b_phone,
                    ciphertext: "y".into(),
                    message_type: "normal".into(),
                },
            ],
            attachment_id: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(duplicate, ApiError::Unprocessable(_)));

    db.drop().await.unwrap();
}
