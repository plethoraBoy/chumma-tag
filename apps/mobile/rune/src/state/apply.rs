use super::*;

pub(super) fn apply_registration(state: &mut State, results: Vec<Result<ApiResponse, String>>) {
    let Some(Ok(response)) = results.into_iter().next() else {
        return;
    };
    if response.ok() {
        state.crypto.mark_keys_published();
        state.device_registered = true;
        state.one_time_keys_available = response.body["one_time_keys_available"].as_i64();
        state.keys_replenished = true;
        state.device_pending = response.body["status"].as_str() == Some("pending_approval");
        if state.device_pending {
            state.flash = Some(
                "This device is waiting for approval from another device of your account.".into(),
            );
        }
        state.save_device();
    } else {
        state.error = Some(response.error_message());
    }
}

pub(super) fn apply(state: &mut State, action: Action, results: Vec<Result<ApiResponse, String>>) {
    // Carry refreshed tokens into the session first.
    for response in results.iter().flatten() {
        if let Some(tokens) = &response.tokens {
            if let Some(session) = &mut state.session {
                session.tokens = tokens.clone();
            }
        }
    }
    if let Some(Err(err)) = results.iter().find(|result| result.is_err()) {
        state.error = Some(err.clone());
        return;
    }
    let responses: Vec<ApiResponse> = results.into_iter().filter_map(Result::ok).collect();
    let Some(first) = responses.first() else {
        return;
    };
    if first.status == 401 && !matches!(&action, Action::RequestOtp | Action::VerifyOtp) {
        state.sign_out_locally();
        state.error = Some("Your session expired. Sign in again.".into());
        return;
    }
    if !first.ok() {
        let message = first.error_message();
        state.error = Some(if first.status == 429 {
            format!("{message} Wait a moment before trying again.")
        } else {
            message
        });
        return;
    }

    match action {
        Action::RequestOtp => {
            state.otp_digits = std::array::from_fn(|_| TextEdit::new(""));
            state.otp_cooldown = RESEND_COOLDOWN_SECONDS;
            state.screen = Screen::Otp;
            state.flash = Some("We sent you a code.".into());
        }
        Action::VerifyOtp => match parse::<VerifyResponse>(&first.body) {
            Some(verify) => {
                let user_id = verify.user.id;
                state.session = Some(Session {
                    user: verify.user,
                    tokens: Tokens {
                        access_token: verify.tokens.access_token,
                        refresh_token: verify.tokens.refresh_token,
                    },
                });
                // A stored identity belongs to whoever created it; never reuse
                // it for a different account.
                if state
                    .persisted_user
                    .is_some_and(|persisted| persisted != user_id)
                {
                    state.reset_device_identity();
                }
                state.persisted_user = Some(user_id);
                state.onboarding = verify.onboarding;
                // Identity only knows the birthdate step. Ask the profile
                // service for the rest (profile, interests, preferences)
                // before letting anyone into Main.
                state.reconcile_onboarding();
                state.route_after_onboarding();
                state.register_device();
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::ReconcileOnboarding => match parse::<MyProfileResponse>(&first.body) {
            Some(profile) => {
                state.adopt_profile(profile);
                state.onboarding_checked = true;
                if state.in_onboarding() {
                    state.route_after_onboarding();
                }
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::SetBirthdate => {
            state.onboarding.needs_birthdate = false;
            // The same request carries the profile flags, so the next step is
            // never guessed from the identity response alone.
            if let Some(profile) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<MyProfileResponse>(&response.body))
            {
                state.adopt_profile(profile);
                state.onboarding_checked = true;
            }
            state.route_after_onboarding();
        }
        Action::SaveProfile => {
            if let Some(profile) = parse::<MyProfileResponse>(&first.body) {
                state.adopt_profile(profile);
                state.onboarding_checked = true;
            }
            state.route_after_onboarding();
        }
        Action::UpdateProfileDetails => {
            if let Some(profile) = parse::<MyProfileResponse>(&first.body) {
                state.profile = Some(profile);
            }
            state.editing_profile = false;
            state.avatar_removed = false;
            state.flash = Some("Profile updated.".into());
        }
        Action::UploadAvatar => match parse::<AvatarUploadResponse>(&first.body) {
            Some(upload) => {
                state.avatar_url = Some(upload.avatar_url);
                state.avatar_removed = false;
                state.flash = Some("Photo updated.".into());
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::LoadInterests => {
            if let Some(catalog) = parse::<InterestCatalogResponse>(&first.body) {
                state.interests_catalog = catalog.interests;
            }
        }
        Action::SaveInterests => {
            if let Some(profile) = parse::<MyProfileResponse>(&first.body) {
                state.adopt_profile(profile);
                state.onboarding_checked = true;
            }
            state.route_after_onboarding();
        }
        Action::SavePreferences => {
            if let Some(prefs) = parse::<Preferences>(&first.body) {
                match &mut state.profile {
                    Some(profile) => profile.preferences = Some(prefs),
                    None => {
                        state.profile = Some(MyProfileResponse {
                            profile: None,
                            preferences: Some(prefs),
                            onboarding: Onboarding::default(),
                        })
                    }
                }
            }
            // The second call re-reads the flags; the birthdate step stays as
            // identity reported it.
            if let Some(profile) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<MyProfileResponse>(&response.body))
            {
                state.adopt_profile(profile);
                state.onboarding_checked = true;
            }
            state.route_after_onboarding();
        }
        Action::StartSession => match parse::<DiscoverySession>(&first.body) {
            Some(session) => {
                state.discovering = session.status == "active";
                state.flash = Some("Discovering nearby. Keep the app open.".into());
                state.request(
                    Action::LoadCards,
                    vec![PendingCall::get("/v1/discovery/cards")],
                );
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::StopSession => {
            state.discovering = false;
            state.cards.clear();
            // Stopping ends any undo window: the held Skip is dropped with the deck.
            state.pending_skip = None;
            state.swipe_x = 0.0;
            state.flash = Some("Discovery stopped.".into());
        }
        Action::LoadCards => {
            if let Some(paths) = parse::<CrossedPathsResponse>(&first.body) {
                state.cards = paths.cards;
            }
            // A card waiting in the undo window is not on the server's deck
            // yet: keep it out of the list so Undo never duplicates it.
            if let Some(pending) = &state.pending_skip {
                state
                    .cards
                    .retain(|card| card.pair_id != pending.card.pair_id);
            }
            // The same request carries the saved search preferences, so the
            // age range on Discover is never a guess.
            if let Some(profile) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<MyProfileResponse>(&response.body))
            {
                if !state.editing_age {
                    if let Some(prefs) = &profile.preferences {
                        state.age_min = TextEdit::new(prefs.age_min.unwrap_or(18).to_string());
                        state.age_max = TextEdit::new(prefs.age_max.unwrap_or(99).to_string());
                    }
                }
                state.profile = Some(profile);
            }
        }
        Action::UpdateAgeRange => {
            if let Some(prefs) = parse::<Preferences>(&first.body) {
                match &mut state.profile {
                    Some(profile) => profile.preferences = Some(prefs),
                    None => {
                        state.profile = Some(MyProfileResponse {
                            profile: None,
                            preferences: Some(prefs),
                            onboarding: Onboarding::default(),
                        })
                    }
                }
            }
            state.editing_age = false;
            state.flash = Some("Age range saved.".into());
            if let Some(response) = responses.get(1) {
                if let Some(paths) = parse::<CrossedPathsResponse>(&response.body) {
                    state.cards = paths.cards;
                }
            }
        }
        Action::UpdateDiscoverable => {
            if let Some(prefs) = parse::<Preferences>(&first.body) {
                state.discoverable = prefs.discoverable;
                if let Some(profile) = &mut state.profile {
                    profile.preferences = Some(prefs);
                }
            }
            state.flash = Some(if state.discoverable {
                "You appear in discovery again.".into()
            } else {
                "You are hidden from discovery. Chats stay open.".into()
            });
        }
        Action::Decide { pair_id, tag } => {
            state.cards.retain(|card| card.pair_id != pair_id);
            state.swipe_x = 0.0;
            // The batch may carry an earlier held Skip first: this decision's
            // own answer is the last one.
            if let Some(decision) = responses
                .last()
                .and_then(|response| parse::<DecisionResponse>(&response.body))
            {
                match decision.status.as_str() {
                    "matched" => {
                        state.new_match = decision.match_id;
                        state.flash = Some("Mutual Tag! Say hi in Chats.".into());
                    }
                    "waiting" if tag => {
                        state.flash = Some("Tag sent. You'll match only if they tag back.".into())
                    }
                    _ => {}
                }
            }
        }
        Action::LoadMatches => {
            if let Some(list) = parse::<MatchListResponse>(&first.body) {
                state.matches = list.matches;
            }
        }
        Action::Unmatch { match_id, peer_id } => {
            state.matches.retain(|matched| matched.id != match_id);
            let conversation_id = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id);
            state
                .conversations
                .retain(|conversation| conversation.peer.user_id != peer_id);
            if conversation_id.is_some() && state.open_conversation == conversation_id {
                state.open_conversation = None;
                state.messages.clear();
                state.show_safety = false;
            }
            state.flash = Some("Chat ended. The messages are deleted for both of you.".into());
        }
        Action::BlockUser { peer_id } => {
            let conversation_id = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id);
            state
                .matches
                .retain(|matched| matched.peer.user_id != peer_id);
            state
                .conversations
                .retain(|conversation| conversation.peer.user_id != peer_id);
            if conversation_id.is_some() && state.open_conversation == conversation_id {
                state.open_conversation = None;
                state.messages.clear();
                state.show_safety = false;
            }
            state.flash = Some("Blocked. The chat is deleted for both of you.".into());
        }
        Action::LoadConversations => {
            if let Some(list) = parse::<ConversationListResponse>(&first.body) {
                state.conversations = list.conversations;
            }
        }
        Action::LoadConversationForPeer { peer_id } => {
            let Some(list) = parse::<ConversationListResponse>(&first.body) else {
                state.error = Some("Could not load conversations. Try again.".into());
                return;
            };
            state.conversations = list.conversations;
            let Some(id) = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id)
            else {
                state.flash = Some(
                    "Your match is ready. The chat is still being prepared; try again shortly."
                        .into(),
                );
                return;
            };

            state.register_device();
            let claim_bundle = !state.has_session_with(peer_id);
            let mut calls = vec![
                PendingCall::get(format!("/v1/chat/conversations/{id}/messages")),
                PendingCall::get(format!("/v1/chat/users/{peer_id}/devices")),
            ];
            if claim_bundle {
                calls.push(PendingCall::get(format!("/v1/chat/users/{peer_id}/bundle")));
            }
            calls.push(PendingCall::get(format!(
                "/v1/chat/transparency/users/{peer_id}"
            )));
            state.request(
                Action::OpenConversation {
                    id,
                    peer: peer_id,
                    claim_bundle,
                },
                calls,
            );
        }
        Action::OpenConversation {
            id,
            peer,
            claim_bundle,
        } => {
            state.open_conversation = Some(id);
            let mut crypto_changed = false;
            if let Some(list) = parse::<MessageListResponse>(&first.body) {
                state.messages = list.messages;
            }
            // Claiming a bundle happens before the directory is refreshed so
            // a changed identity key is still compared with what we knew.
            if claim_bundle {
                match responses.get(2) {
                    Some(response) if response.ok() => {
                        if let Some(bundles) = parse::<PreKeyBundleResponse>(&response.body) {
                            for bundle in bundles.devices {
                                if let Some(known) = state.device_identities.get(&bundle.device_id)
                                {
                                    if known != &bundle.identity_key {
                                        state.flash =
                                            Some("This contact's encryption key changed.".into());
                                    }
                                }
                                state
                                    .device_identities
                                    .insert(bundle.device_id, bundle.identity_key.clone());
                                let devices = state.peer_devices.entry(peer).or_default();
                                if !devices.contains(&bundle.device_id) {
                                    devices.push(bundle.device_id);
                                }
                                crypto_changed = true;
                                if !state.crypto.has_session(&bundle.identity_key) {
                                    if let Err(err) = state.crypto.establish_outbound(
                                        &bundle.identity_key,
                                        &bundle.one_time_key.public_key,
                                    ) {
                                        state.error = Some(err);
                                    }
                                }
                            }
                        }
                    }
                    Some(response) => state.error = Some(response.error_message()),
                    None => {}
                }
            }
            // The peer's device directory maps each message's sender device to
            // the identity key of the Olm session that produced it. Revoked
            // devices stay mapped so older messages remain attributable.
            if let Some(devices) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<DeviceListResponse>(&response.body))
            {
                let mut active = Vec::new();
                for device in devices.devices {
                    state
                        .device_identities
                        .insert(device.device_id, device.identity_key);
                    if device.revoked_at.is_none() {
                        active.push(device.device_id);
                    }
                }
                state.peer_devices.insert(peer, active.clone());
                match state.approved_devices.get(&peer) {
                    // First contact: trust on first use, then pin the set.
                    None => {
                        state.approved_devices.insert(peer, active);
                        crypto_changed = true;
                    }
                    Some(approved) => {
                        let changed = active.iter().any(|d| !approved.contains(d))
                            || approved.iter().any(|d| !active.contains(d));
                        if changed {
                            let new: Vec<Uuid> = active
                                .iter()
                                .filter(|d| !approved.contains(d))
                                .copied()
                                .collect();
                            state.device_changes.insert(peer, new);
                        } else {
                            state.device_changes.remove(&peer);
                        }
                    }
                }
            }
            // Verify the peer's device key history: hash chain, signed
            // checkpoint, and the pin from last time.
            if let Some(response) = responses.get(2 + usize::from(claim_bundle)) {
                if response.ok() {
                    match verify_transparency(state, peer, &response.body) {
                        Ok(changed) => crypto_changed |= changed,
                        Err(err) => {
                            state.error = Some(format!(
                                "Security warning: this contact's key history could not be verified ({err})."
                            ));
                        }
                    }
                }
            } // Decrypt in chronological order: a pre-key message establishes the
              // inbound session that later messages from the same device use.
            let my_id = state.my_id();
            let my_device = state.device_id;
            let pending: Vec<(Uuid, String, String)> = state
                .messages
                .iter()
                .filter(|message| {
                    Some(message.sender_id) != my_id && !state.plaintexts.contains_key(&message.id)
                })
                .filter_map(|message| {
                    // A message carries one envelope per device of ours: only
                    // the one addressed to this device can be decrypted here.
                    // Legacy messages have a single top-level ciphertext.
                    let ciphertext = message
                        .envelopes
                        .iter()
                        .find(|envelope| Some(envelope.recipient_device_id) == my_device)
                        .map(|envelope| envelope.ciphertext.clone())
                        .or_else(|| {
                            if message.envelopes.is_empty() {
                                message.ciphertext.clone()
                            } else {
                                None
                            }
                        })?;
                    let identity = state
                        .device_identities
                        .get(&message.sender_device_id?)?
                        .clone();
                    Some((message.id, identity, ciphertext))
                })
                .collect();
            for (message_id, identity, ciphertext) in pending {
                if let Ok(text) = state.crypto.decrypt(&identity, &ciphertext) {
                    state.cache_plaintext(message_id, text);
                    crypto_changed = true;
                }
            }
            if crypto_changed {
                state.save_device();
            }
            // The trailing call refreshes the running check-ins (tests may omit it).
            if let Some(list) = responses
                .last()
                .and_then(|response| parse::<SafetyCheckInsResponse>(&response.body))
            {
                state.check_ins = list.check_ins;
            }
            state.queue_attachment_downloads();
            let last_unread = state
                .messages
                .iter()
                .rev()
                .find(|m| Some(m.sender_id) != my_id && m.read_at.is_none())
                .map(|m| m.id);
            if let Some(message_id) = last_unread {
                state.request(
                    Action::MarkRead {
                        conversation_id: id,
                        message_id,
                    },
                    vec![PendingCall::post(
                        format!("/v1/chat/conversations/{id}/read"),
                        json!({ "message_id": message_id }),
                    )],
                );
            }
        }
        Action::SendMessage {
            conversation_id: _,
            plaintext,
        } => {
            if let Some(message) = parse::<Message>(&first.body) {
                state.cache_plaintext(message.id, plaintext);
                state.messages.push(message);
                // The ratchet advanced: persist it.
                state.save_device();
                state.queue_attachment_downloads();
            }
            state.message = TextEdit::new("");
        }
        Action::UploadAttachment {
            conversation_id,
            key,
            nonce,
            mime,
            name,
        } => {
            let Some(upload) = parse::<AttachmentUploadResponse>(&first.body) else {
                state.error = Some("Unexpected response from the server.".into());
                return;
            };
            // The attachment key travels inside the Olm message, never beside
            // the ciphertext.
            let payload = AttachmentPayload {
                v: 1,
                attachment_id: upload.attachment_id,
                key,
                nonce,
                mime,
                name,
            };
            let plaintext = serde_json::to_string(&payload).unwrap_or_default();
            let envelopes = match state.encrypt_for_conversation(conversation_id, &plaintext) {
                Ok(envelopes) => envelopes,
                Err(err) => {
                    state.error = Some(err);
                    return;
                }
            };
            let device_id = state.device_id;
            state.request(
                Action::SendMessage {
                    conversation_id,
                    plaintext,
                },
                vec![PendingCall::post(
                    format!("/v1/chat/conversations/{conversation_id}/messages"),
                    json!({
                        "kind": "image",
                        "attachment_id": upload.attachment_id,
                        "device_id": device_id,
                        "envelopes": envelopes,
                    }),
                )],
            );
        }
        Action::MarkRead { .. } => {}
        Action::LoadProfileTab => {
            state.profile = responses
                .first()
                .and_then(|r| parse::<MyProfileResponse>(&r.body));
            // Keep the shared discovery switches in step with the server copy.
            let discoverable = state
                .profile
                .as_ref()
                .and_then(|me| me.preferences.as_ref())
                .map(|prefs| prefs.discoverable);
            if let Some(value) = discoverable {
                state.discoverable = value;
            }
            let languages = state
                .profile
                .as_ref()
                .and_then(|me| me.profile.as_ref())
                .map(|saved| saved.languages.clone());
            if let Some(list) = languages {
                if !state.editing_profile {
                    state.preferred_languages = list;
                }
            }
            state.safety = responses
                .get(1)
                .and_then(|r| parse::<SafetySettings>(&r.body));
            state.notification_prefs = responses
                .get(2)
                .and_then(|r| parse::<NotificationPreferences>(&r.body));
            state.blocked = responses
                .get(3)
                .and_then(|r| parse::<BlockedUsersResponse>(&r.body))
                .map(|r| r.users)
                .unwrap_or_default();
            state.restrictions = responses
                .get(4)
                .and_then(|r| parse::<RestrictionListResponse>(&r.body))
                .map(|r| r.restrictions)
                .unwrap_or_default();
            state.my_devices = responses
                .get(5)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.devices)
                .unwrap_or_default();
            state.pin_set = responses
                .get(5)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.approval_pin_set)
                .unwrap_or(false);
            // The last two calls are trusted contacts and running check-ins.
            if responses.len() >= 2 {
                if let Some(list) =
                    parse::<TrustedContactsResponse>(&responses[responses.len() - 2].body)
                {
                    state.trusted_contacts = list.contacts;
                }
                if let Some(list) =
                    parse::<SafetyCheckInsResponse>(&responses[responses.len() - 1].body)
                {
                    state.check_ins = list.check_ins;
                }
            }
        }
        Action::ApproveDevice { .. } => {
            state.my_devices = responses
                .get(1)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.devices)
                .unwrap_or_default();
            state.flash = Some("Device approved.".into());
        }
        Action::SetApprovalPin => {
            state.pin_set = true;
            state.pin_new = TextEdit::new("");
            state.flash = Some("Approval PIN saved.".into());
        }
        Action::ApproveWithPin { .. } => {
            if let Some(list) = responses
                .get(1)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
            {
                state.my_devices = list.devices;
                state.pin_set = list.approval_pin_set;
            }
            state.device_pending = false;
            state.pin_approve = TextEdit::new("");
            state.flash = Some("Device approved.".into());
        }
        Action::UpdateSafety { .. } => {
            state.safety = parse::<SafetySettings>(&first.body);
            state.flash = Some("Safety settings saved.".into());
        }
        Action::UpdateNotifications { .. } => {
            state.notification_prefs = parse::<NotificationPreferences>(&first.body);
            state.flash = Some("Notification settings saved.".into());
        }
        Action::Unblock { user_id } => {
            state.blocked.retain(|blocked| blocked.user_id != user_id);
            state.flash = Some("Unblocked.".into());
        }
        Action::StartCheckIn { conversation_id } => {
            if let Some(checkin) = parse::<SafetyCheckIn>(&first.body) {
                state
                    .check_ins
                    .retain(|running| running.conversation_id != conversation_id);
                state.check_ins.push(checkin);
                state.flash =
                    Some("Safety check-in started. Confirm you're safe when you're done.".into());
            }
        }
        Action::ResolveCheckIn { id } => {
            state.check_ins.retain(|checkin| checkin.id != id);
            state.flash = Some("Safety check-in closed.".into());
        }
        Action::AddTrustedContact => {
            if let Some(list) = parse::<TrustedContactsResponse>(&first.body) {
                state.trusted_contacts = list.contacts;
                state.trusted_name = TextEdit::new("");
                state.trusted_phone = TextEdit::new("");
                state.flash = Some("Trusted contact saved.".into());
            }
        }
        Action::RemoveTrustedContact { id } => {
            state.trusted_contacts.retain(|contact| contact.id != id);
            state.flash = Some("Trusted contact removed.".into());
        }
        Action::ReportUser { .. } => {
            if parse::<ReportAcknowledged>(&first.body).is_some() {
                state.screen = Screen::Main;
                state.report_category = "harassment".into();
                state.report_details = TextEdit::new("");
                state.flash = Some(
                    "Report sent. Our safety team will review it. You can also block this person."
                        .into(),
                );
            }
        }
        Action::Logout => {
            state.sign_out_locally();
            state.flash = Some("Signed out.".into());
        }
        Action::DeleteAccount => {
            state.sign_out_locally();
            state.flash = Some("Your account has been deleted.".into());
        }
    }
}
