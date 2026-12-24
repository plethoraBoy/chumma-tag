use super::apply::*;
use super::*;

#[test]
fn onboarding_routing_follows_birthdate_profile_interests_preferences() {
    let mut state = State {
        session: Some(Session::default()),
        // Everything is missing: the 18+ check comes first.
        onboarding: Onboarding {
            needs_profile: true,
            needs_interests: true,
            needs_birthdate: true,
            needs_preferences: true,
        },
        ..State::default()
    };
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::Birthdate);

    state.onboarding.needs_birthdate = false;
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::ProfileSetup);

    state.onboarding.needs_profile = false;
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::Interests);

    state.onboarding.needs_interests = false;
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::Preferences);

    state.onboarding.needs_preferences = false;
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::Main);
}

#[test]
fn main_is_not_entered_until_profile_onboarding_was_checked() {
    let mut state = State {
        session: Some(Session::default()),
        onboarding_checked: false,
        ..State::default()
    };
    state.route_after_onboarding();
    assert_eq!(
        state.screen,
        Screen::Checking,
        "a returning user waits for the real flags instead of skipping steps"
    );
    state.onboarding_checked = true;
    state.route_after_onboarding();
    assert_eq!(state.screen, Screen::Main);
}

#[test]
fn profile_flags_merge_without_clearing_the_identity_birthdate_step() {
    let mut state = State {
        onboarding: Onboarding {
            needs_birthdate: true,
            ..Onboarding::default()
        },
        ..State::default()
    };
    // The profile service always reports needs_birthdate: false; it does not
    // own that step and must not be able to clear it.
    state.merge_server_onboarding(&Onboarding {
        needs_birthdate: false,
        needs_profile: true,
        needs_interests: true,
        needs_preferences: true,
    });
    assert!(state.onboarding.needs_birthdate);
    assert!(state.onboarding.needs_profile);
    assert!(state.onboarding.needs_interests);
    assert!(state.onboarding.needs_preferences);
}

#[test]
fn adopting_the_profile_restores_flags_and_saved_choices() {
    let mut state = State::default();
    state.adopt_profile(MyProfileResponse {
        profile: Some(Profile {
            user_id: Uuid::new_v4(),
            display_name: "Aria".into(),
            bio: "Coffee and films.".into(),
            avatar_url: Some("/media/avatars/a.png".into()),
            interests: vec!["coffee".into()],
            languages: vec!["en".into()],
            visibility: "visible".into(),
        }),
        preferences: Some(Preferences {
            looking_for: vec!["friends".into()],
            age_min: Some(25),
            age_max: Some(40),
            discoverable: false,
            languages: vec!["en".into(), "hi".into()],
        }),
        onboarding: Onboarding {
            needs_interests: true,
            ..Onboarding::default()
        },
    });
    assert_eq!(state.display_name.text, "Aria");
    assert_eq!(state.bio.text, "Coffee and films.");
    assert_eq!(state.selected_interests, vec!["coffee"]);
    assert_eq!(state.avatar_url.as_deref(), Some("/media/avatars/a.png"));
    assert_eq!(state.looking_for, vec!["friends"]);
    assert_eq!(state.preferred_languages, vec!["en", "hi"]);
    assert_eq!(state.age_min.text, "25");
    assert_eq!(state.age_max.text, "40");
    assert!(!state.discoverable);
    assert!(state.onboarding.needs_interests);
}

#[test]
fn interests_are_capped_at_ten_and_can_be_removed() {
    let mut state = State::default();
    for index in 0..12 {
        state.toggle_interest(&format!("interest-{index}"));
    }
    assert_eq!(state.selected_interests.len(), 10);
    assert!(state.error.is_some(), "going over the cap is explained");
    state.toggle_interest("interest-0");
    assert_eq!(state.selected_interests.len(), 9);
    assert!(!state.selected_interests.iter().any(|id| id == "interest-0"));
}

#[test]
fn error_body_is_extracted_when_present() {
    let body = json!({ "error": { "code": "conflict", "message": "already done" } });
    assert_eq!(api_error_message(&body).as_deref(), Some("already done"));
    assert_eq!(api_error_message(&json!({})), None);
}

#[test]
fn skip_is_held_for_undo_and_undo_restores_the_card() {
    let mut state = State::default();
    let card = EncounterCard {
        card_id: Uuid::new_v4(),
        pair_id: Uuid::new_v4(),
        shared_interests: vec![],
        shared_languages: vec![],
    };
    let pair = card.pair_id;
    state.cards = vec![card];
    state.skip_card(pair);
    assert!(state.cards.is_empty(), "the card leaves the deck at once");
    assert!(
        state.pending_skip.is_some(),
        "the decision is held, not sent"
    );
    state.undo_skip();
    assert_eq!(state.cards.len(), 1, "undo puts the card back");
    assert_eq!(state.cards[0].pair_id, pair);
    assert!(state.pending_skip.is_none());
}

fn response(body: Value) -> ApiResponse {
    ApiResponse {
        status: 200,
        body,
        bytes: None,
        tokens: None,
    }
}

fn message_json(message: &Message) -> Value {
    json!({
        "id": message.id,
        "conversation_id": message.conversation_id,
        "sender_id": message.sender_id,
        "kind": message.kind,
        "body": message.body,
        "created_at": message.created_at,
        "read_at": message.read_at,
        "ciphertext": message.ciphertext,
        "message_type": message.message_type,
        "sender_device_id": message.sender_device_id,
        "envelopes": message.envelopes,
    })
}

fn peer_message(conversation: Uuid, peer: Uuid, device: Uuid, ciphertext: &str) -> Message {
    Message {
        id: Uuid::new_v4(),
        conversation_id: conversation,
        sender_id: peer,
        kind: "text".into(),
        body: String::new(),
        created_at: chrono::Utc::now(),
        read_at: Some(chrono::Utc::now()),
        ciphertext: Some(ciphertext.to_string()),
        message_type: Some("normal".into()),
        sender_device_id: Some(device),
        envelopes: Vec::new(),
        attachment_id: None,
        attachment_url: None,
    }
}

#[test]
fn opening_a_conversation_decrypts_peer_messages_once() {
    let (me, peer, peer_device, conversation) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );

    // Bob (the peer) opens a session with Alice (this device) and sends a
    // pre-key message followed by a normal one.
    let mut alice = DeviceCrypto::new();
    let one_time_keys = alice.generate_one_time_keys(1);
    let alice_identity = alice.identity_key();
    let mut bob = DeviceCrypto::new();
    let bob_identity = bob.identity_key();
    bob.establish_outbound(&alice_identity, &one_time_keys[0].public_key)
        .expect("bob opens a session with alice");
    let first = bob
        .encrypt(&alice_identity, "hello alice")
        .expect("pre-key");
    let second = bob.encrypt(&alice_identity, "second").expect("next");
    // Until Bob hears back, every message is wrapped as a pre-key message.
    assert!(first.is_pre_key() && second.is_pre_key());

    let mut state = State::default();
    let mut session = Session::default();
    session.user.id = me;
    state.session = Some(session);
    state.crypto = alice;

    let first_message = peer_message(conversation, peer, peer_device, &first.ciphertext);
    let second_message = peer_message(conversation, peer, peer_device, &second.ciphertext);
    let devices = json!({
        "devices": [{ "device_id": peer_device, "identity_key": bob_identity }],
    });
    let action = Action::OpenConversation {
        id: conversation,
        peer,
        claim_bundle: false,
    };
    let history = |messages: &[&Message]| {
        json!({
            "messages": messages.iter().map(|m| message_json(m)).collect::<Vec<_>>(),
            "has_more": false,
        })
    };
    apply(
        &mut state,
        action.clone(),
        vec![
            Ok(response(history(&[&first_message, &second_message]))),
            Ok(response(devices.clone())),
        ],
    );
    assert_eq!(
        state.plaintexts.get(&first_message.id).map(String::as_str),
        Some("hello alice"),
        "pre-key message establishes the inbound session"
    );
    assert_eq!(
        state.plaintexts.get(&second_message.id).map(String::as_str),
        Some("second"),
        "the following message uses that session"
    );

    // Reopening must not decrypt those again (message keys are single-use)
    // and the session still advances for new messages.
    let third = bob.encrypt(&alice_identity, "third").expect("normal");
    let third_message = peer_message(conversation, peer, peer_device, &third.ciphertext);
    apply(
        &mut state,
        action,
        vec![
            Ok(response(history(&[
                &first_message,
                &second_message,
                &third_message,
            ]))),
            Ok(response(devices)),
        ],
    );
    assert_eq!(
        state.plaintexts.get(&third_message.id).map(String::as_str),
        Some("third")
    );
    assert_eq!(state.plaintexts.len(), 3);
}

#[test]
fn message_text_uses_known_plaintext_or_a_placeholder() {
    let (me, peer) = (Uuid::new_v4(), Uuid::new_v4());
    let mut state = State::default();
    let mut session = Session::default();
    session.user.id = me;
    state.session = Some(session);

    let own = peer_message(Uuid::new_v4(), me, Uuid::new_v4(), "own");
    let received = peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "received");
    let legacy = Message {
        ciphertext: None,
        body: "legacy plaintext".into(),
        ..peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "")
    };

    assert_eq!(state.message_text(&own), "Encrypted message you sent");
    assert_eq!(
        state.message_text(&received),
        "Unable to decrypt this message"
    );
    assert_eq!(state.message_text(&legacy), "legacy plaintext");

    state.plaintexts.insert(received.id, "decrypted".into());
    assert_eq!(state.message_text(&received), "decrypted");
}

#[test]
fn attachment_payloads_render_as_a_file_label() {
    let (me, peer) = (Uuid::new_v4(), Uuid::new_v4());
    let mut state = State::default();
    let mut session = Session::default();
    session.user.id = me;
    state.session = Some(session);

    let message = peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "payload");
    let payload = AttachmentPayload {
        v: 1,
        attachment_id: Uuid::new_v4(),
        key: [1u8; 32],
        nonce: [2u8; 12],
        mime: "image/png".into(),
        name: "photo.png".into(),
    };
    state
        .plaintexts
        .insert(message.id, serde_json::to_string(&payload).unwrap());
    assert_eq!(state.message_text(&message), "📎 photo.png");
}

#[test]
fn safety_number_needs_the_peer_identity() {
    let (peer, device) = (Uuid::new_v4(), Uuid::new_v4());
    let mut state = State::default();
    assert!(state.safety_number_for(peer).is_none());
    state.peer_devices.insert(peer, vec![device]);
    assert!(
        state.safety_number_for(peer).is_none(),
        "a device id without its identity key is not enough"
    );
    state
        .device_identities
        .insert(device, "peer-identity".into());
    let number = state.safety_number_for(peer).expect("number");
    assert_eq!(number.split(' ').count(), 12);
}

/// A conversation summary for `peer`, so send helpers can resolve it.
fn conversation_with(id: Uuid, peer: Uuid) -> ConversationSummary {
    ConversationSummary {
        id,
        match_id: Uuid::new_v4(),
        peer: PeerSummary {
            user_id: peer,
            display_name: "Bob".into(),
            avatar_url: None,
        },
        updated_at: chrono::Utc::now(),
        last_message: None,
        unread_count: 0,
        status: "open".into(),
    }
}

fn signed_in() -> State {
    let mut state = State::default();
    let mut session = Session::default();
    session.user.id = Uuid::new_v4();
    state.session = Some(session);
    state
}

#[test]
fn opening_a_conversation_decrypts_only_the_envelope_for_this_device() {
    let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
    let my_device = Uuid::new_v4();
    let my_other_device = Uuid::new_v4();
    let (peer_phone, peer_tablet) = (Uuid::new_v4(), Uuid::new_v4());

    // Alice (this app) publishes two one-time keys; Bob's phone and
    // tablet each open their own Olm session with her.
    let mut alice = DeviceCrypto::new();
    let alice_identity = alice.identity_key();
    let alice_keys = alice.generate_one_time_keys(2);
    let mut phone = DeviceCrypto::new();
    let phone_identity = phone.identity_key();
    phone
        .establish_outbound(&alice_identity, &alice_keys[0].public_key)
        .unwrap();
    let mut tablet = DeviceCrypto::new();
    let tablet_identity = tablet.identity_key();
    tablet
        .establish_outbound(&alice_identity, &alice_keys[1].public_key)
        .unwrap();
    let to_phone = phone.encrypt(&alice_identity, "for my phone").unwrap();
    let to_tablet = tablet.encrypt(&alice_identity, "for my tablet").unwrap();

    // The message has one envelope per Alice device; only the phone one is
    // addressed to this device.
    let mut message = peer_message(conversation, peer, peer_phone, "");
    message.ciphertext = None;
    message.message_type = None;
    message.envelopes = vec![
        DeviceEnvelope {
            recipient_device_id: my_device,
            ciphertext: to_phone.ciphertext,
            message_type: to_phone.message_type,
        },
        DeviceEnvelope {
            recipient_device_id: my_other_device,
            ciphertext: to_tablet.ciphertext,
            message_type: to_tablet.message_type,
        },
    ];

    let mut state = signed_in();
    state.crypto = alice;
    state.device_id = Some(my_device);
    let devices = json!({
        "devices": [
            { "device_id": peer_phone, "identity_key": phone_identity },
            { "device_id": peer_tablet, "identity_key": tablet_identity },
        ],
    });
    let history = json!({ "messages": [message_json(&message)], "has_more": false });
    apply(
        &mut state,
        Action::OpenConversation {
            id: conversation,
            peer,
            claim_bundle: false,
        },
        vec![Ok(response(history)), Ok(response(devices))],
    );
    assert_eq!(
        state.plaintexts.get(&message.id).map(String::as_str),
        Some("for my phone")
    );
    assert_eq!(
        state.plaintexts.len(),
        1,
        "the other device's copy is ignored"
    );
}

#[test]
fn device_directory_maps_revoked_devices_but_only_active_ones_are_fanned_out() {
    let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
    let (active, revoked) = (Uuid::new_v4(), Uuid::new_v4());
    let mut state = signed_in();
    let devices = json!({
        "devices": [
            { "device_id": active, "identity_key": "active-key", "revoked_at": null },
            { "device_id": revoked, "identity_key": "revoked-key",
              "revoked_at": "2026-01-01T00:00:00Z" },
        ],
    });
    apply(
        &mut state,
        Action::OpenConversation {
            id: conversation,
            peer,
            claim_bundle: false,
        },
        vec![
            Ok(response(json!({ "messages": [], "has_more": false }))),
            Ok(response(devices)),
        ],
    );
    assert_eq!(
        state.device_identities.get(&revoked).map(String::as_str),
        Some("revoked-key"),
        "old messages from a revoked device stay attributable"
    );
    assert_eq!(state.peer_devices.get(&peer), Some(&vec![active]));
}

#[test]
fn sending_requires_a_session_for_every_active_device_then_fans_out() {
    let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
    let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());

    let alice = DeviceCrypto::new();
    let alice_identity = alice.identity_key();
    let mut phone_crypto = DeviceCrypto::new();
    let phone_identity = phone_crypto.identity_key();
    let mut tablet_crypto = DeviceCrypto::new();
    let tablet_identity = tablet_crypto.identity_key();
    let phone_keys = phone_crypto.generate_one_time_keys(1);
    let tablet_keys = tablet_crypto.generate_one_time_keys(1);

    let mut state = signed_in();
    state.device_id = Some(Uuid::new_v4());
    state.conversations = vec![conversation_with(conversation, peer)];
    state.peer_devices.insert(peer, vec![phone, tablet]);
    state
        .device_identities
        .insert(phone, phone_identity.clone());
    state
        .device_identities
        .insert(tablet, tablet_identity.clone());
    state.crypto = alice;

    // One session is missing: refuse before any ratchet advances.
    state
        .crypto
        .establish_outbound(&phone_identity, &phone_keys[0].public_key)
        .unwrap();
    assert!(state.encrypt_for_conversation(conversation, "hi").is_err());

    state
        .crypto
        .establish_outbound(&tablet_identity, &tablet_keys[0].public_key)
        .unwrap();
    let envelopes = state.encrypt_for_conversation(conversation, "hi").unwrap();
    assert_eq!(envelopes.len(), 2);
    assert_eq!(envelopes[0].recipient_device_id, phone);
    assert_eq!(envelopes[1].recipient_device_id, tablet);
    assert_eq!(
        phone_crypto
            .decrypt(&alice_identity, &envelopes[0].ciphertext)
            .unwrap(),
        "hi"
    );
    assert_eq!(
        tablet_crypto
            .decrypt(&alice_identity, &envelopes[1].ciphertext)
            .unwrap(),
        "hi"
    );

    // A changed device set pauses sending until the user approves it.
    state.device_changes.insert(peer, vec![]);
    assert!(state.has_device_change(peer));
    assert!(state
        .encrypt_for_conversation(conversation, "again")
        .is_err());
    state.approve_peer_devices(peer);
    assert!(!state.has_device_change(peer));
    assert_eq!(
        state.approved_devices.get(&peer),
        Some(&vec![phone, tablet])
    );
}

#[test]
fn claiming_bundles_opens_a_session_per_device_and_alerts_on_key_change() {
    let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
    let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
    let mut phone_crypto = DeviceCrypto::new();
    let phone_identity = phone_crypto.identity_key();
    let mut tablet_crypto = DeviceCrypto::new();
    let tablet_identity = tablet_crypto.identity_key();
    let phone_keys = phone_crypto.generate_one_time_keys(1);
    let tablet_keys = tablet_crypto.generate_one_time_keys(1);

    let mut state = signed_in();
    // The phone was seen before with a different identity key.
    state
        .device_identities
        .insert(phone, "the-old-phone-key".into());
    let bundles = json!({
        "devices": [
            { "device_id": phone, "identity_key": phone_identity,
              "one_time_key": { "key_id": phone_keys[0].key_id,
                                "public_key": phone_keys[0].public_key } },
            { "device_id": tablet, "identity_key": tablet_identity,
              "one_time_key": { "key_id": tablet_keys[0].key_id,
                                "public_key": tablet_keys[0].public_key } },
        ],
    });
    let devices = json!({
        "devices": [
            { "device_id": phone, "identity_key": phone_identity },
            { "device_id": tablet, "identity_key": tablet_identity },
        ],
    });
    apply(
        &mut state,
        Action::OpenConversation {
            id: conversation,
            peer,
            claim_bundle: true,
        },
        vec![
            Ok(response(json!({ "messages": [], "has_more": false }))),
            Ok(response(devices)),
            Ok(response(bundles)),
        ],
    );
    assert!(
        state
            .flash
            .as_deref()
            .is_some_and(|flash| flash.contains("encryption key changed")),
        "a changed device identity raises the alert"
    );
    assert_eq!(
        state.device_identities.get(&phone).map(String::as_str),
        Some(phone_identity.as_str())
    );
    assert_eq!(
        state.peer_devices.get(&peer),
        Some(&vec![phone, tablet]),
        "the directory lists both active devices"
    );
    assert!(
        state.has_session_with(peer),
        "a session was opened with every active device"
    );
}

fn stored_identity(user: Option<Uuid>) -> StoredDevice {
    let pickle_key = [4u8; 32];
    let crypto = DeviceCrypto::new();
    StoredDevice {
        device_id: Uuid::new_v4(),
        registered: true,
        transparency: Vec::new(),
        pickle_key,
        crypto: crypto.to_pickle(&pickle_key),
        device_identities: vec![(Uuid::new_v4(), crypto.identity_key())],
        peer_devices: vec![(Uuid::new_v4(), vec![Uuid::new_v4()])],
        approved_devices: vec![],
        user_id: user,
        verified: vec![crypto.identity_key()],
        one_time_keys_available: None,
        plaintexts: vec![],
    }
}

#[test]
fn a_stored_identity_is_adopted_only_for_its_own_account() {
    let mut state = signed_in();
    let mine = state.my_id().expect("signed in");
    let before = state.crypto.identity_key();

    assert!(
        state
            .adopt_device(stored_identity(Some(Uuid::new_v4())))
            .is_err(),
        "another account's identity is refused"
    );
    assert_eq!(
        state.crypto.identity_key(),
        before,
        "the current identity is not overwritten"
    );
    assert!(state.device_id.is_none());
    assert!(state.device_identities.is_empty());

    let own = stored_identity(Some(mine));
    let device_id = own.device_id;
    state.adopt_device(own).expect("own identity");
    assert_eq!(state.device_id, Some(device_id));
    assert!(state.keys_loaded);
    assert_eq!(state.persisted_user, Some(mine));
    assert_eq!(state.peer_devices.len(), 1);
}

fn match_with(id: Uuid, peer: Uuid) -> MatchSummary {
    MatchSummary {
        id,
        matched_at: chrono::Utc::now(),
        status: "active".into(),
        peer: RevealedProfile {
            user_id: peer,
            display_name: "Bob".into(),
            bio: String::new(),
            avatar_url: None,
            interests: Vec::new(),
        },
    }
}

#[test]
fn an_empty_peer_device_directory_is_not_encryption_ready() {
    let peer = Uuid::new_v4();
    let mut state = signed_in();
    state.peer_devices.insert(peer, Vec::new());

    assert!(
        !state.has_session_with(peer),
        "an empty device set cannot be reported as an established secure session"
    );
    assert!(!state.has_session_with(Uuid::new_v4()));
}

#[test]
fn saving_the_age_range_stores_it_and_closes_the_editor() {
    let mut state = signed_in();
    state.editing_age = true;
    apply(
        &mut state,
        Action::UpdateAgeRange,
        vec![Ok(response(json!({
            "user_id": Uuid::new_v4(),
            "looking_for": [],
            "age_min": 25,
            "age_max": 33,
            "discoverable": true,
            "languages": [],
            "updated_at": chrono::Utc::now(),
        })))],
    );
    assert!(!state.editing_age, "the editor closes after saving");
    let prefs = state
        .profile
        .as_ref()
        .and_then(|profile| profile.preferences.as_ref())
        .expect("preferences stored");
    assert_eq!(prefs.age_min, Some(25));
    assert_eq!(prefs.age_max, Some(33));
}

#[test]
fn successful_unmatch_removes_the_peer_and_closes_the_open_thread() {
    let (peer, conversation, match_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut state = signed_in();
    state.matches = vec![match_with(match_id, peer)];
    state.conversations = vec![conversation_with(conversation, peer)];
    state.open_conversation = Some(conversation);
    state.messages = vec![peer_message(
        conversation,
        peer,
        Uuid::new_v4(),
        "ciphertext",
    )];

    apply(
        &mut state,
        Action::Unmatch {
            match_id,
            peer_id: peer,
        },
        vec![Ok(response(json!({ "ok": true })))],
    );

    assert!(state.matches.is_empty());
    assert!(state.conversations.is_empty());
    assert!(state.open_conversation.is_none());
    assert!(state.messages.is_empty());
}

#[test]
fn successful_block_removes_the_peer_and_closes_the_open_thread() {
    let (peer, conversation, match_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut state = signed_in();
    state.matches = vec![match_with(match_id, peer)];
    state.conversations = vec![conversation_with(conversation, peer)];
    state.open_conversation = Some(conversation);
    state.messages = vec![peer_message(
        conversation,
        peer,
        Uuid::new_v4(),
        "ciphertext",
    )];

    apply(
        &mut state,
        Action::BlockUser { peer_id: peer },
        vec![Ok(response(json!({ "ok": true })))],
    );

    assert!(state.matches.is_empty());
    assert!(state.conversations.is_empty());
    assert!(state.open_conversation.is_none());
    assert!(state.messages.is_empty());
}

#[test]
fn check_ins_and_trusted_contacts_follow_server_responses() {
    let mut state = signed_in();
    let conversation = Uuid::new_v4();
    let checkin_id = Uuid::new_v4();
    let checkin = json!({
        "id": checkin_id,
        "conversation_id": conversation,
        "note": null,
        "expected_by": chrono::Utc::now() + chrono::Duration::minutes(30),
        "status": "active",
        "created_at": chrono::Utc::now(),
        "resolved_at": null,
    });

    apply(
        &mut state,
        Action::StartCheckIn {
            conversation_id: conversation,
        },
        vec![Ok(response(checkin.clone()))],
    );
    assert_eq!(state.check_ins.len(), 1);
    assert!(state.checkin_for(conversation).is_some());

    // Starting again in the same chat replaces the card, never duplicates it.
    apply(
        &mut state,
        Action::StartCheckIn {
            conversation_id: conversation,
        },
        vec![Ok(response(checkin))],
    );
    assert_eq!(state.check_ins.len(), 1);

    apply(
        &mut state,
        Action::ResolveCheckIn { id: checkin_id },
        vec![Ok(response(json!({})))],
    );
    assert!(state.check_ins.is_empty());

    let contact_id = Uuid::new_v4();
    state.trusted_name = TextEdit::new("Mum");
    state.trusted_phone = TextEdit::new("+91 90000 00001");
    apply(
        &mut state,
        Action::AddTrustedContact,
        vec![Ok(response(json!({
            "contacts": [{
                "id": contact_id,
                "name": "Mum",
                "phone": "+91 90000 00001",
                "created_at": chrono::Utc::now(),
            }],
        })))],
    );
    assert_eq!(state.trusted_contacts.len(), 1);
    assert!(state.trusted_name.text.is_empty(), "the form resets");

    apply(
        &mut state,
        Action::RemoveTrustedContact { id: contact_id },
        vec![Ok(response(json!({})))],
    );
    assert!(state.trusted_contacts.is_empty());
}

#[test]
fn a_sent_report_closes_the_form_and_returns_to_the_chat() {
    let mut state = signed_in();
    state.screen = Screen::Report;
    state.report_category = "threats".into();
    state.report_details = TextEdit::new("threatened me");
    apply(
        &mut state,
        Action::ReportUser {
            peer_id: Uuid::new_v4(),
            conversation_id: Uuid::new_v4(),
        },
        vec![Ok(response(json!({
            "report_id": Uuid::new_v4(),
            "status": "open",
        })))],
    );
    assert_eq!(state.screen, Screen::Main);
    assert_eq!(state.report_category, "harassment", "the form resets");
    assert!(state.report_details.text.is_empty());
    assert!(state.flash.is_some());
}

#[test]
fn saving_profile_details_updates_the_profile_and_closes_the_editor() {
    let mut state = signed_in();
    state.editing_profile = true;
    apply(
        &mut state,
        Action::UpdateProfileDetails,
        vec![Ok(response(json!({
            "profile": {
                "user_id": Uuid::new_v4(),
                "display_name": "Aria",
                "bio": "hi",
                "interests": ["coffee"],
            },
            "preferences": null,
            "onboarding": {
                "needs_birthdate": false,
                "needs_profile": false,
                "needs_interests": false,
                "needs_preferences": false,
            },
        })))],
    );
    assert!(!state.editing_profile, "the editor closes");
    assert_eq!(
        state
            .profile
            .as_ref()
            .and_then(|me| me.profile.as_ref())
            .map(|profile| profile.display_name.as_str()),
        Some("Aria")
    );
    assert!(state.flash.is_some());
}

fn hex_of_base64(value: &str) -> String {
    use base64::Engine;
    // vodozemac emits unpadded base64.
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(value.trim_end_matches('='))
        .expect("base64");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A transparency log JSON body signed by this device's Ed25519 key (the
/// verifier only cares that the checkpoint key signed the statement).
fn transparency_body(
    state: &State,
    peer: Uuid,
    entries: &[(i64, &str, &str)],
    seq: i64,
    head: &str,
) -> serde_json::Value {
    let statement = format!("chummatag-transparency-checkpoint:v1:{seq}:{head}");
    let signature = hex_of_base64(&state.crypto.sign(statement.as_bytes()));
    let public_key = hex_of_base64(&state.crypto.signing_key());
    json!({
        "entries": entries
            .iter()
            .map(|(seq, hash, prev)| json!({
                "seq": seq,
                "user_id": peer,
                "device_id": Uuid::new_v4(),
                "operation": "add",
                "identity_key": "identity",
                "prev_hash": prev,
                "entry_hash": hash,
            }))
            .collect::<Vec<_>>(),
        "checkpoint": {
            "seq": seq,
            "head_hash": head,
            "public_key": public_key,
            "signature": signature,
        },
    })
}

#[test]
fn a_rewritten_device_history_is_detected_against_the_pin() {
    let mut state = signed_in();
    let peer = Uuid::new_v4();

    // First sight pins the checkpoint head.
    let first = transparency_body(&state, peer, &[(1, "aa", "00"), (2, "bb", "aa")], 2, "bb");
    assert!(super::util::verify_transparency(&mut state, peer, &first).unwrap());
    assert_eq!(state.transparency, vec![(peer, 2, "bb".to_string())]);

    // The same head is not reported as a change.
    let same = transparency_body(&state, peer, &[(1, "aa", "00"), (2, "bb", "aa")], 2, "bb");
    assert!(!super::util::verify_transparency(&mut state, peer, &same).unwrap());

    // A rewritten history at the pinned sequence is refused.
    let rewritten = transparency_body(&state, peer, &[(1, "aa", "00"), (2, "cc", "aa")], 2, "cc");
    let err = super::util::verify_transparency(&mut state, peer, &rewritten).unwrap_err();
    assert!(err.contains("rewritten"), "{err}");

    // Going backwards is refused.
    let older = transparency_body(&state, peer, &[(1, "aa", "00")], 1, "aa");
    let err = super::util::verify_transparency(&mut state, peer, &older).unwrap_err();
    assert!(err.contains("backwards"), "{err}");

    // A broken hash chain is refused.
    let broken = transparency_body(&state, peer, &[(1, "aa", "00"), (2, "bb", "zz")], 2, "bb");
    let err = super::util::verify_transparency(&mut state, peer, &broken).unwrap_err();
    assert!(err.contains("chain"), "{err}");
}

#[test]
fn theme_preferences_survive_sign_out_and_account_switching() {
    use crate::theme::AppearanceMode;

    let mut state = State::default();
    state.theme.set_appearance(AppearanceMode::Dark);
    state.theme.select_theme("ocean");

    state.session = Some(Session::default());
    state.sign_out_locally();
    assert_eq!(
        state.theme.settings.active, "ocean",
        "signing out keeps the theme"
    );
    assert_eq!(state.theme.settings.appearance, AppearanceMode::Dark);

    // A different account resets the E2EE identity, never the appearance.
    state.reset_device_identity();
    assert_eq!(state.theme.settings.active, "ocean");
    assert_eq!(state.theme.settings.appearance, AppearanceMode::Dark);
}

#[test]
fn an_inverted_age_range_is_rejected_instead_of_swapped() {
    let mut state = signed_in();
    state.age_min = TextEdit::new("40");
    state.age_max = TextEdit::new("25");
    state.save_age_range();
    assert!(
        state
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("minimum"),
        "the mismatch is explained: {:?}",
        state.error
    );
    assert_eq!(state.age_min.text, "40", "input is never silently changed");
    assert_eq!(state.age_max.text, "25", "input is never silently changed");
}

#[test]
fn passcode_setup_requires_digits_and_a_matching_confirmation() {
    let mut state = signed_in();
    state.setting_passcode = true;

    state.passcode_input = TextEdit::new("12ab");
    state.passcode_confirm = TextEdit::new("12ab");
    state.save_passcode();
    assert!(state.passcode.is_none(), "letters are not a passcode");

    state.passcode_input = TextEdit::new("1234");
    state.passcode_confirm = TextEdit::new("1235");
    state.save_passcode();
    assert!(state.passcode.is_none(), "mismatched confirmation");
    assert!(state.lock_error.is_some());

    state.passcode_confirm = TextEdit::new("1234");
    state.save_passcode();
    assert_eq!(state.passcode.as_deref(), Some("1234"));
}

#[test]
fn a_trusted_contact_needs_a_real_name_and_phone() {
    let mut state = signed_in();
    state.trusted_name = TextEdit::new("Mum");
    state.trusted_phone = TextEdit::new("not a phone");
    state.add_trusted_contact();
    assert!(state.flash.as_deref().unwrap_or_default().contains("Phone"));

    state.trusted_name = TextEdit::new("+1 555 010 9999");
    state.trusted_phone = TextEdit::new("+91 90000 00001");
    state.add_trusted_contact();
    assert!(state.flash.as_deref().unwrap_or_default().contains("Name"));
}

#[test]
fn otp_resend_cooldown_ticks_down_and_stops_at_zero() {
    let mut state = State {
        otp_cooldown: 2.0,
        ..State::default()
    };
    assert!(state.tick_otp_cooldown(0.5));
    assert_eq!(state.otp_cooldown, 1.5);
    assert!(state.tick_otp_cooldown(10.0));
    assert_eq!(state.otp_cooldown, 0.0);
    assert!(!state.tick_otp_cooldown(1.0), "nothing left to tick");
}

#[test]
fn requesting_a_code_starts_the_resend_cooldown() {
    let mut state = State::default();
    apply(
        &mut state,
        Action::RequestOtp,
        vec![Ok(response(json!({})))],
    );
    assert_eq!(state.screen, Screen::Otp);
    assert!(state.otp_cooldown > 0.0);
}

#[test]
fn verifying_reconciles_the_profile_flags_before_entering_main() {
    let mut state = State {
        base_url: TextEdit::new("http://127.0.0.1:18080"),
        ..State::default()
    };
    apply(
        &mut state,
        Action::VerifyOtp,
        vec![Ok(response(json!({
            "user": {
                "id": Uuid::new_v4(),
                "phone_masked": "+1 555 010 9999",
                "adult_verified": true,
                "status": "active"
            },
            "onboarding": {
                "needs_birthdate": false,
                "needs_profile": false,
                "needs_interests": false,
                "needs_preferences": false
            },
            "tokens": { "access_token": "access", "refresh_token": "refresh" }
        })))],
    );
    // Identity said nothing is missing, but only the profile service knows
    // about profile, interests and preferences: wait for it, never Main yet.
    assert_eq!(state.screen, Screen::Checking);
    assert!(!state.onboarding_checked);

    apply(
        &mut state,
        Action::ReconcileOnboarding,
        vec![Ok(response(json!({
            "profile": null,
            "preferences": null,
            "onboarding": {
                "needs_birthdate": false,
                "needs_profile": true,
                "needs_interests": true,
                "needs_preferences": true
            }
        })))],
    );
    assert_eq!(state.screen, Screen::ProfileSetup);
    assert!(state.onboarding_checked);
    assert!(state.onboarding.needs_interests);
}

#[test]
fn languages_are_validated_capped_and_removable() {
    let mut state = State::default();
    state.add_language("EN");
    assert_eq!(state.preferred_languages, vec!["en"]);
    state.add_language("en");
    assert_eq!(state.preferred_languages.len(), 1, "no duplicates");
    state.add_language("not a tag");
    assert!(state.error.is_some());
    for tag in ["fr", "hi", "es", "de", "ja"] {
        state.add_language(tag);
    }
    assert_eq!(state.preferred_languages.len(), 6);
    state.add_language("ko");
    assert_eq!(state.preferred_languages.len(), 6, "the server caps at six");
    state.remove_language("FR");
    assert_eq!(state.preferred_languages.len(), 5);
}

#[test]
fn a_mutual_tag_opens_the_celebration() {
    let mut state = State::default();
    let match_id = Uuid::new_v4();
    apply(
        &mut state,
        Action::Decide {
            pair_id: Uuid::new_v4(),
            tag: true,
        },
        vec![Ok(response(
            json!({ "status": "matched", "match_id": match_id }),
        ))],
    );
    assert_eq!(state.new_match, Some(match_id));
}
