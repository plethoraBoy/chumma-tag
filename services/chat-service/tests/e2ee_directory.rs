//! E2EE key directory tests: publishing, atomic one-time-key claiming,
//! block enforcement and device revocation.

use std::sync::Arc;

use base64::Engine;
use chummatag_authentication::{AuthUser, TokenService};
use chummatag_chat::e2ee::{
    approve_device, approve_device_with_pin, claim_bundle, list_devices, register_device,
    revoke_device, set_approval_pin, transparency_user,
};
use chummatag_chat::{AppState, ChatEnvelope};
use chummatag_common::ApiError;
use chummatag_contracts::transparency_checkpoint_message;
use chummatag_contracts::{
    approval_pin_message, device_approval_message, DeviceApprovalRequest, DeviceKeyUpload,
    OneTimeKeyUpload, PinApprovalRequest, SetApprovalPinRequest,
};
use chummatag_test_utils::TestDb;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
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

fn key(seed: u8) -> String {
    // A valid 32-byte public key stand-in (the server never interprets it).
    base64::engine::general_purpose::STANDARD_NO_PAD.encode([seed; 32])
}

/// Create an active conversation so the key directory is authorized.
/// Reuses the pair's active conversation: the database allows at most one.
async fn open_conversation(pool: &sqlx::PgPool, a: Uuid, b: Uuid) {
    let (a, b) = (a.min(b), a.max(b));
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM messaging.conversations
         WHERE user_a = $1 AND user_b = $2 AND status = 'active'",
    )
    .bind(a)
    .bind(b)
    .fetch_optional(pool)
    .await
    .unwrap();
    if existing.is_some() {
        return;
    }
    let mut tx = pool.begin().await.unwrap();
    let conversation = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO messaging.conversations (id, match_id, user_a, user_b)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(conversation)
    .bind(Uuid::now_v7())
    .bind(a)
    .bind(b)
    .execute(&mut *tx)
    .await
    .unwrap();
    for user in [a, b] {
        sqlx::query(
            "INSERT INTO messaging.conversation_participants (conversation_id, user_id)
             VALUES ($1, $2)",
        )
        .bind(conversation)
        .bind(user)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn bundle_claim_consumes_one_time_keys_and_revoke_disables_the_device() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
    open_conversation(&state.pool, alice, bob).await;
    let phone_signer = vodozemac::olm::Account::new();
    let tablet_signer = vodozemac::olm::Account::new();

    // Bob's phone is his first device: approved at once.
    let published = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: phone,
            identity_key: key(1),
            signing_key: phone_signer.ed25519_key().to_base64(),
            one_time_keys: (0..3)
                .map(|i| OneTimeKeyUpload {
                    key_id: format!("k{i}"),
                    public_key: key(2 + i as u8),
                })
                .collect(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(published.status, "approved");
    assert_eq!(published.one_time_keys_available, 3);

    // A second device starts pending: it is invisible to peers.
    let tablet_published = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: tablet,
            identity_key: key(5),
            signing_key: tablet_signer.ed25519_key().to_base64(),
            one_time_keys: vec![OneTimeKeyUpload {
                key_id: "t0".into(),
                public_key: key(9),
            }],
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(tablet_published.status, "pending_approval");

    // A third device, also pending, to prove a pending device cannot approve.
    let third = Uuid::new_v4();
    let third_signer = vodozemac::olm::Account::new();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: third,
            identity_key: key(11),
            signing_key: third_signer.ed25519_key().to_base64(),
            one_time_keys: vec![],
        }),
    )
    .await
    .unwrap();

    let claimed = claim_bundle(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(claimed.devices.len(), 1);
    assert_eq!(claimed.devices[0].device_id, phone);

    // Approval must be signed by an approved device: a pending device and a
    // forged signature are both rejected.
    let message = device_approval_message(bob, tablet, &key(5));
    let from_pending = approve_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: third,
            signature: third_signer.sign(message.as_bytes()).to_base64(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(from_pending, ApiError::Forbidden(_)));
    let forged = approve_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: phone,
            signature: tablet_signer.sign(message.as_bytes()).to_base64(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(forged, ApiError::Forbidden(_)));

    let _ = approve_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: phone,
            signature: phone_signer.sign(message.as_bytes()).to_base64(),
        }),
    )
    .await
    .unwrap();

    // Both devices are claimable now, consuming one key from each.
    let claimed = claim_bundle(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(claimed.devices.len(), 2);
    let phone_bundle = claimed
        .devices
        .iter()
        .find(|bundle| bundle.device_id == phone)
        .unwrap();
    let tablet_bundle = claimed
        .devices
        .iter()
        .find(|bundle| bundle.device_id == tablet)
        .unwrap();
    assert_eq!(phone_bundle.identity_key, key(1));
    assert_eq!(tablet_bundle.identity_key, key(5));

    // The tablet has no keys left, so the next claim (all-or-nothing) fails.
    let exhausted = claim_bundle(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap_err();
    assert!(matches!(exhausted, ApiError::Conflict(_)));

    // Revoking the tablet leaves the phone claimable.
    let _ = revoke_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
    )
    .await
    .unwrap();
    let after = claim_bundle(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(after.devices.len(), 1);
    assert_eq!(after.devices[0].device_id, phone);

    // A different user cannot revoke bob's (already revoked) device.
    let not_mine = revoke_device(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(tablet),
    )
    .await
    .unwrap_err();
    assert!(matches!(not_mine, ApiError::NotFound(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn blocks_stop_bundle_claims_and_device_ownership_is_enforced() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let device = Uuid::new_v4();
    open_conversation(&state.pool, alice, bob).await;

    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: device,
            identity_key: key(4),
            signing_key: key(9),
            one_time_keys: vec![OneTimeKeyUpload {
                key_id: "k1".into(),
                public_key: key(5),
            }],
        }),
    )
    .await
    .unwrap();

    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1,$2,$3)")
        .bind(Uuid::now_v7())
        .bind(bob)
        .bind(alice)
        .execute(&state.pool)
        .await
        .unwrap();
    let blocked = claim_bundle(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap_err();
    assert!(matches!(blocked, ApiError::Forbidden(_)));

    // Another account cannot re-register the same device id.
    let stolen = register_device(
        axum::extract::State(state.clone()),
        auth(alice),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: device,
            identity_key: key(6),
            signing_key: key(10),
            one_time_keys: vec![],
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(stolen, ApiError::Conflict(_)));

    // Self-claims are rejected.
    let own = claim_bundle(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(bob),
    )
    .await
    .unwrap_err();
    assert!(matches!(own, ApiError::Unprocessable(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn device_directory_lists_public_keys_and_respects_blocks() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    open_conversation(&state.pool, alice, bob).await;

    let first_signer = vodozemac::olm::Account::new();
    let second_signer = vodozemac::olm::Account::new();
    for (device, seed, signer) in [(first, 7u8, &first_signer), (second, 8u8, &second_signer)] {
        let _ = register_device(
            axum::extract::State(state.clone()),
            auth(bob),
            chummatag_common::ApiJson(DeviceKeyUpload {
                device_id: device,
                identity_key: key(seed),
                signing_key: signer.ed25519_key().to_base64(),
                one_time_keys: vec![],
            }),
        )
        .await
        .unwrap();
    }
    // The second device is pending until the first approves it: a peer sees
    // only the approved one.
    let hidden = list_devices(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(hidden.devices.len(), 1);
    assert_eq!(hidden.devices[0].device_id, first);

    let message = device_approval_message(bob, second, &key(8));
    let _ = approve_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(second),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: first,
            signature: first_signer.sign(message.as_bytes()).to_base64(),
        }),
    )
    .await
    .unwrap();
    let _ = revoke_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(second),
    )
    .await
    .unwrap();

    // A peer sees every device, including the revoked one, with public keys.
    let listed = list_devices(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(listed.devices.len(), 2);
    assert!(listed
        .devices
        .iter()
        .any(|d| d.device_id == first && d.revoked_at.is_none()));
    assert!(listed
        .devices
        .iter()
        .any(|d| d.device_id == second && d.revoked_at.is_some()));
    assert!(listed.devices.iter().all(|d| !d.identity_key.is_empty()));

    // Listing your own devices is allowed.
    let own = list_devices(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(own.devices.len(), 2);

    // A block hides the directory from the blocked user.
    sqlx::query("INSERT INTO trust_safety.blocks (id, blocker_id, blocked_id) VALUES ($1,$2,$3)")
        .bind(Uuid::now_v7())
        .bind(bob)
        .bind(alice)
        .execute(&state.pool)
        .await
        .unwrap();
    let blocked = list_devices(
        axum::extract::State(state.clone()),
        auth(alice),
        axum::extract::Path(bob),
    )
    .await
    .unwrap_err();
    assert!(matches!(blocked, ApiError::Forbidden(_)));

    db.drop().await.unwrap();
}

#[tokio::test]
async fn approval_pin_can_approve_a_device_and_locks_after_repeated_failures() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let bob = Uuid::new_v4();
    let (phone, tablet, watch) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let phone_signer = vodozemac::olm::Account::new();

    let register = |device: Uuid, seed: u8, signing_key: String| {
        let state = state.clone();
        async move {
            register_device(
                axum::extract::State(state),
                auth(bob),
                chummatag_common::ApiJson(DeviceKeyUpload {
                    device_id: device,
                    identity_key: key(seed),
                    signing_key,
                    one_time_keys: vec![],
                }),
            )
            .await
            .unwrap()
            .0
        }
    };
    let first = register(phone, 1, phone_signer.ed25519_key().to_base64()).await;
    assert_eq!(first.status, "approved");
    let second = register(tablet, 5, key(6)).await;
    assert_eq!(second.status, "pending_approval");

    // Setting a PIN requires an approved device's signature.
    let unsigned = set_approval_pin(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(SetApprovalPinRequest {
            device_id: tablet,
            signature: String::new(),
            current_pin: String::new(),
            new_pin: "246810".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(unsigned, ApiError::Forbidden(_)));

    let message = approval_pin_message(bob, phone, "246810");
    let _ = set_approval_pin(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(SetApprovalPinRequest {
            device_id: phone,
            signature: phone_signer.sign(message.as_bytes()).to_base64(),
            current_pin: String::new(),
            new_pin: "246810".into(),
        }),
    )
    .await
    .unwrap();

    // A wrong PIN is rejected; the right one approves the device.
    let wrong = approve_device_with_pin(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(PinApprovalRequest {
            pin: "000000".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(wrong, ApiError::Forbidden(_)));
    let _ = approve_device_with_pin(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(PinApprovalRequest {
            pin: "246810".into(),
        }),
    )
    .await
    .unwrap();
    let own = list_devices(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert!(own.approval_pin_set);
    assert!(own
        .devices
        .iter()
        .find(|device| device.device_id == tablet)
        .and_then(|device| device.approved_at)
        .is_some());

    // Repeated failures lock the PIN, even for the correct value.
    register(watch, 7, key(8)).await;
    for attempt in 0..5 {
        let failed = approve_device_with_pin(
            axum::extract::State(state.clone()),
            auth(bob),
            axum::extract::Path(watch),
            chummatag_common::ApiJson(PinApprovalRequest {
                pin: "111111".into(),
            }),
        )
        .await
        .unwrap_err();
        if attempt < 4 {
            assert!(
                matches!(failed, ApiError::Forbidden(_)),
                "attempt {attempt}"
            );
        } else {
            assert!(matches!(failed, ApiError::TooManyRequests(_)));
        }
    }
    let locked = approve_device_with_pin(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(watch),
        chummatag_common::ApiJson(PinApprovalRequest {
            pin: "246810".into(),
        }),
    )
    .await
    .unwrap_err();
    assert!(matches!(locked, ApiError::TooManyRequests(_)));

    db.drop().await.unwrap();
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

#[tokio::test]
async fn device_key_log_is_a_verifiable_tamper_evident_chain() {
    let Some((db, state)) = setup().await else {
        return;
    };
    let bob = Uuid::new_v4();
    let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
    let phone_signer = vodozemac::olm::Account::new();

    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: phone,
            identity_key: key(1),
            signing_key: phone_signer.ed25519_key().to_base64(),
            one_time_keys: vec![],
        }),
    )
    .await
    .unwrap();
    let _ = register_device(
        axum::extract::State(state.clone()),
        auth(bob),
        chummatag_common::ApiJson(DeviceKeyUpload {
            device_id: tablet,
            identity_key: key(5),
            signing_key: key(6),
            one_time_keys: vec![],
        }),
    )
    .await
    .unwrap();
    let message = device_approval_message(bob, tablet, &key(5));
    let _ = approve_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
        chummatag_common::ApiJson(DeviceApprovalRequest {
            approver_device_id: phone,
            signature: phone_signer.sign(message.as_bytes()).to_base64(),
        }),
    )
    .await
    .unwrap();
    let _ = revoke_device(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(tablet),
    )
    .await
    .unwrap();

    let log = transparency_user(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    let operations: Vec<&str> = log.entries.iter().map(|e| e.operation.as_str()).collect();
    assert_eq!(operations, ["register", "register", "approve", "revoke"]);

    // The chain: each entry commits to the previous hash.
    assert_eq!(log.entries[0].prev_hash, "0".repeat(64));
    for pair in log.entries.windows(2) {
        assert_eq!(pair[0].entry_hash, pair[1].prev_hash);
    }
    // The checkpoint is the signed head.
    let head = log.entries.last().unwrap();
    assert_eq!(log.checkpoint.seq, head.seq);
    assert_eq!(log.checkpoint.head_hash, head.entry_hash);
    let verifying: [u8; 32] = unhex(&log.checkpoint.public_key).try_into().unwrap();
    let verifying = VerifyingKey::from_bytes(&verifying).unwrap();
    let signature = Signature::from_slice(&unhex(&log.checkpoint.signature)).unwrap();
    let statement = transparency_checkpoint_message(log.checkpoint.seq, &log.checkpoint.head_hash);
    verifying
        .verify(statement.as_bytes(), &signature)
        .expect("checkpoint signature verifies");

    // Rewriting history (dropping an entry) changes the head, so a client
    // that pinned the old checkpoint detects it.
    sqlx::query("DELETE FROM messaging.device_key_log WHERE seq = $1")
        .bind(head.seq)
        .execute(&state.pool)
        .await
        .unwrap();
    let rewritten = transparency_user(
        axum::extract::State(state.clone()),
        auth(bob),
        axum::extract::Path(bob),
    )
    .await
    .unwrap()
    .0;
    assert_ne!(rewritten.checkpoint.head_hash, log.checkpoint.head_hash);
    assert!(rewritten.checkpoint.seq < log.checkpoint.seq);

    db.drop().await.unwrap();
}
