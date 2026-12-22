use super::*;

// ---------------------------------------------------------------------------
// Chats
// ---------------------------------------------------------------------------

fn open_conversation(s: &mut State, id: Uuid) {
    let Some(peer) = s
        .conversations
        .iter()
        .find(|conversation| conversation.id == id)
        .map(|conversation| conversation.peer.user_id)
    else {
        return;
    };
    // Make sure this device is published, then fetch the history, the peer's
    // device keys (to decrypt) and, only without a session, a pre-key bundle.
    s.register_device();
    let claim_bundle = !s.has_session_with(peer);
    let mut calls = vec![
        PendingCall::get(format!("/v1/chat/conversations/{id}/messages")),
        PendingCall::get(format!("/v1/chat/users/{peer}/devices")),
    ];
    // Verified last: the device history must match what we pinned before.
    if claim_bundle {
        calls.push(PendingCall::get(format!("/v1/chat/users/{peer}/bundle")));
    }
    calls.push(PendingCall::get(format!(
        "/v1/chat/transparency/users/{peer}"
    )));
    // Last: the running check-in for this chat (if any).
    calls.push(PendingCall::get("/v1/safety/checkins"));
    s.request(
        Action::OpenConversation {
            id,
            peer,
            claim_bundle,
        },
        calls,
    );
}

pub(super) fn chats(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("chats")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(16.0);
    column = column.child(ui::screen_title(
        "Chats",
        Some("One-on-one and end-to-end encrypted."),
        None,
        p,
    ));
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    let mut list = col().key("conversation-list").w_full().gap(10.0);
    let my_id = state.my_id();
    for conversation in &state.conversations {
        let id = conversation.id;
        let raw_preview = conversation
            .last_message
            .as_ref()
            .map(|m| match m.kind.as_str() {
                "image" => "Photo".to_string(),
                _ if m.ciphertext.is_some() && m.body.is_empty() => "Encrypted message".to_string(),
                _ => m.body.clone(),
            })
            .unwrap_or_else(|| "Say hi first.".to_string());
        let mine = conversation
            .last_message
            .as_ref()
            .is_some_and(|m| Some(m.sender_id) == my_id);
        let raw_preview = if mine {
            format!("You: {raw_preview}")
        } else {
            raw_preview
        };
        let preview = if raw_preview.chars().count() > 90 {
            format!("{}…", raw_preview.chars().take(90).collect::<String>())
        } else {
            raw_preview
        };
        let name = conversation.peer.display_name.clone();
        let unread = conversation.unread_count;
        let when = relative_time(conversation.updated_at);
        let row_label = if unread > 0 {
            format!("Chat with {name}. {unread} unread. {preview}")
        } else {
            format!("Chat with {name}. {preview}")
        };
        list = list.child(ui::pressable(
            ui::card(&format!("conversation-{id}"), p)
                .padding(16.0)
                .label(row_label)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(ui::avatar(&name, 48.0, p))
                        .child(
                            col()
                                .grow(1.0)
                                .gap(3.0)
                                .child(
                                    row()
                                        .w_full()
                                        .justify_between()
                                        .center_y()
                                        .gap(8.0)
                                        .child(
                                            text(name)
                                                .font(ui::BODY_STRONG)
                                                .color(p.text)
                                                .truncate()
                                                .grow(1.0),
                                        )
                                        .child(ui::micro(when, p).color(if unread > 0 {
                                            p.mint
                                        } else {
                                            p.faint
                                        })),
                                )
                                .child(
                                    row()
                                        .w_full()
                                        .gap(8.0)
                                        .center_y()
                                        .child(
                                            text(preview)
                                                .font(ui::CAPTION)
                                                .color(if unread > 0 { p.text } else { p.muted })
                                                .truncate()
                                                .grow(1.0),
                                        )
                                        .child(if unread > 0 {
                                            ui::count_pill(unread.to_string(), p)
                                        } else {
                                            el()
                                        }),
                                ),
                        ),
                )
                .on_press(move |s: &mut State| open_conversation(s, id)),
        ));
    }
    if state.conversations.is_empty() {
        list = list.child(if state.busy {
            ui::loading_state(
                "Loading chats…",
                "Conversations appear after a mutual Tag.",
                p,
            )
        } else {
            ui::empty_state_action(
                "No conversations yet",
                "Chats open automatically when you have a mutual Tag.",
                Some(
                    ui::small_button("See your tags", "chats-empty-tags", p)
                        .self_start()
                        .on_press(|s: &mut State| s.switch_tab(Tab::Matches)),
                ),
                p,
            )
        });
    }
    column.child(list)
}

/// Short, scannable age of a timestamp: now, 5m, 3h, Yesterday, Wed, Mar 04.
fn relative_time(at: chrono::DateTime<Utc>) -> String {
    let now = Utc::now();
    let diff = now.signed_duration_since(at);
    let minutes = diff.num_minutes();
    if minutes < 1 {
        "now".to_string()
    } else if minutes < 60 {
        format!("{minutes}m")
    } else if at.date_naive() == now.date_naive() {
        format!("{}h", diff.num_hours())
    } else if at.date_naive() == (now - chrono::Duration::days(1)).date_naive() {
        "Yesterday".to_string()
    } else if diff.num_days() < 7 {
        at.format("%a").to_string()
    } else {
        at.format("%b %d").to_string()
    }
}

fn send_message(s: &mut State, conversation_id: Uuid) {
    let body = s.message.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    if s.device_pending {
        s.flash = Some("This device is waiting for approval before it can send.".into());
        return;
    }
    if !s.device_registered {
        s.flash = Some("Setting up secure messaging. Try again in a moment.".into());
        return;
    }
    let envelopes = match s.encrypt_for_conversation(conversation_id, &body) {
        Ok(envelopes) => envelopes,
        Err(err) => {
            s.flash = Some(err);
            return;
        }
    };
    s.request(
        Action::SendMessage {
            conversation_id,
            plaintext: body,
        },
        vec![PendingCall::post(
            format!("/v1/chat/conversations/{conversation_id}/messages"),
            json!({
                "kind": "text",
                "device_id": s.device_id,
                "envelopes": envelopes,
            }),
        )],
    );
}

pub(super) fn chat_thread(state: &State, p: &Palette) -> El {
    let Some(conversation_id) = state.open_conversation else {
        return col();
    };
    let conversation = state
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id);
    let peer_name = conversation
        .map(|c| c.peer.display_name.clone())
        .unwrap_or_else(|| "Chat".to_string());
    let peer_id = conversation.map(|c| c.peer.user_id);

    let mut messages = col()
        .key("message-list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .padding(16.0)
        .gap(8.0)
        .scroll(ScrollSpec { stick_bottom: true });
    let my_id = state.my_id();
    for message in &state.messages {
        let mine = Some(message.sender_id) == my_id;
        let content = if let Some(image) = state.attachment_images.get(&message.id) {
            el().w(216.0)
                .h(176.0)
                .radius(14.0)
                .clip_rounded(14.0)
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
        } else {
            text(state.message_text(message))
                .font(ui::BODY)
                .color(if mine { p.on_brand } else { p.text })
                .wrap()
        };
        let unencrypted = message.ciphertext.is_none() && message.envelopes.is_empty();
        let mut meta = row().gap(8.0).center_y();
        if unencrypted {
            meta = meta.child(text("Not encrypted").font(ui::MICRO).color(if mine {
                p.on_brand.alpha(0.86)
            } else {
                p.coral
            }));
        }
        meta = meta.child(
            text(message.created_at.format("%H:%M").to_string())
                .font(ui::MICRO)
                .color(if mine {
                    p.on_brand.alpha(0.72)
                } else {
                    p.faint
                }),
        );
        let bubble = col()
            .max_w_frac(0.84)
            .padding(12.0)
            .gap(4.0)
            .corners(if mine {
                [18.0, 18.0, 6.0, 18.0]
            } else {
                [18.0, 18.0, 18.0, 6.0]
            })
            .fill(if mine { p.brand } else { p.surface })
            .border(1.0, if mine { Color::TRANSPARENT } else { p.border })
            .child(content)
            .child(meta);
        let line = if mine {
            row().w_full().justify_end()
        } else {
            row().w_full().justify_start()
        };
        messages =
            messages.child(ui::fade_in(line.key(format!("message-{}", message.id))).child(bubble));
    }
    if state.messages.is_empty() {
        messages = messages.child(ui::empty_state("No messages yet", "Break the ice.", p));
    }

    let mut header = col().w_full().px(16.0).pt(12.0).pb(8.0).gap(10.0).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(
                ui::icon_button(&ui::ICON_BACK, 40.0, "chat-back", "Back", false, p).on_press(
                    |s: &mut State| {
                        s.open_conversation = None;
                        s.messages.clear();
                        s.show_safety = false;
                        s.show_chat_options = false;
                        s.composing_plan = false;
                        s.request(
                            Action::LoadConversations,
                            vec![PendingCall::get("/v1/chat/conversations")],
                        );
                    },
                ),
            )
            .child(ui::avatar(&peer_name, 40.0, p))
            .child(
                col()
                    .grow(1.0)
                    .gap(1.0)
                    .child(text(peer_name).font(ui::SUBHEAD).color(p.text).truncate())
                    .child(ui::micro(
                        if peer_id
                            .map(|peer| state.has_session_with(peer))
                            .unwrap_or(false)
                        {
                            "End-to-end encrypted"
                        } else {
                            "Secure setup pending"
                        },
                        p,
                    )),
            ),
    );
    if let Some(peer_id) = peer_id {
        let match_id = state
            .matches
            .iter()
            .find(|m| m.peer.user_id == peer_id)
            .map(|m| m.id);
        let mut actions = row().w_full().gap(8.0).child(
            ui::secondary_button("Safety numbers", "chat-verify", p)
                .grow(1.0)
                .h(42.0)
                .on_press(|s: &mut State| {
                    s.show_safety = !s.show_safety;
                    s.show_chat_options = false;
                }),
        );
        actions = actions.child(
            ui::secondary_button("More", "chat-more", p)
                .h(42.0)
                .on_press(|s: &mut State| {
                    s.show_chat_options = !s.show_chat_options;
                    if s.show_chat_options {
                        s.composing_plan = false;
                    }
                }),
        );
        header = header.child(actions);

        if state.show_chat_options {
            let mut opts = ui::card("chat-options", p)
                .padding(14.0)
                .child(ui::section_title("Options", p))
                .child(
                    ui::secondary_button("Propose a plan", "plan-open", p).on_press(
                        |s: &mut State| s.open_plan(),
                    ),
                )
                .child(
                    ui::secondary_button("Start a safety check-in", "checkin-start", p).on_press(
                        move |s: &mut State| s.start_checkin(conversation_id),
                    ),
                )
                .child(
                    ui::secondary_button("Verify in person", "verify-person", p).on_press(
                        |s: &mut State| {
                            s.show_safety = true;
                            s.show_chat_options = false;
                        },
                    ),
                )
                .child(
                    ui::secondary_button("Share meetup with trusted contact", "share-meetup", p)
                        .on_press(|s: &mut State| {
                            s.show_chat_options = false;
                            s.flash = Some(
                                "Add a trusted contact in the Security Centre, then start a check-in to share it."
                                    .into(),
                            );
                        }),
                );
            if let Some(match_id) = match_id {
                opts = opts.child(
                    ui::secondary_button("Not interested", "chat-unmatch", p).on_press(
                        move |s: &mut State| {
                            s.request(
                                Action::Unmatch { match_id, peer_id },
                                vec![PendingCall::post(
                                    format!("/v1/matching/matches/{match_id}/unmatch"),
                                    json!({ "reason": "not_interested" }),
                                )],
                            );
                        },
                    ),
                );
            }
            opts = opts
                .child(ui::danger_button("Block", "chat-block", p).on_press(
                    move |s: &mut State| {
                        s.request(
                            Action::BlockUser { peer_id },
                            vec![PendingCall::post(
                                "/v1/safety/blocks",
                                json!({ "user_id": peer_id }),
                            )],
                        );
                    },
                ))
                .child(
                    ui::danger_button("Report", "chat-report", p).on_press(|s: &mut State| {
                        s.show_chat_options = false;
                        s.flash = Some("Report sent. Our safety team will review it.".into());
                    }),
                );
            header = header.child(opts);
        }

        if state.composing_plan {
            let plan = ui::card("plan-compose", p)
                .padding(14.0)
                .child(ui::section_title("Propose a plan", p))
                .child(
                    ui::caption("Pick a time and a place. They'll get it as a message.", p)
                        .w_full(),
                )
                .child(
                    ui::field(&state.plan_time, "plan-time", "When", "Tonight, 8 pm", p)
                        .on_edit(|s: &mut State| &mut s.plan_time),
                )
                .child(
                    ui::field(
                        &state.plan_place,
                        "plan-place",
                        "Where",
                        "Coffee / a walk / dinner",
                        p,
                    )
                    .on_edit(|s: &mut State| &mut s.plan_place),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            ui::secondary_button("Cancel", "plan-cancel", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.cancel_plan()),
                        )
                        .child(
                            ui::primary_button("Send plan", "plan-send", p)
                                .grow(1.0)
                                .on_press(move |s: &mut State| s.send_plan(conversation_id)),
                        ),
                );
            header = header.child(plan);
        }
    }

    let mut thread = col().w_full().h_full();
    thread = thread.child(header);
    thread = thread.child(
        col().w_full().px(16.0).pt(4.0).child(
            ui::caption(
                "One to one, text only. If either of you blocks or is not interested, the chat is deleted for both of you.",
                p,
            )
            .w_full(),
        ),
    );
    if let Some(notice) = notices(state, p) {
        thread = thread.child(notice);
    }
    if let Some(checkin) = state.checkin_for(conversation_id) {
        let id = checkin.id;
        let minutes_left = (checkin.expected_by - Utc::now()).num_minutes();
        let detail = if minutes_left <= 0 {
            "Check-in overdue: confirm you're safe.".to_string()
        } else if minutes_left < 60 {
            format!("Confirm you're safe within {minutes_left} min.")
        } else {
            format!(
                "Confirm you're safe within {} h {} min.",
                minutes_left / 60,
                minutes_left % 60
            )
        };
        thread = thread.child(
            col().w_full().px(16.0).pb(6.0).child(
                ui::card("checkin", p).padding(12.0).child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .gap(10.0)
                        .child(
                            col()
                                .grow(1.0)
                                .gap(2.0)
                                .child(text("Safety check-in").font(ui::SUBHEAD).color(p.text))
                                .child(ui::caption(detail, p).w_full()),
                        )
                        .child(
                            row()
                                .gap(6.0)
                                .child(
                                    ui::small_button("I'm safe", "checkin-ok", p)
                                        .on_press(move |s: &mut State| s.resolve_checkin(id, true)),
                                )
                                .child(
                                    ui::small_danger("Cancel", "checkin-cancel", p).on_press(
                                        move |s: &mut State| s.resolve_checkin(id, false),
                                    ),
                                ),
                        ),
                ),
            ),
        );
    }
    if state.show_safety {
        if let Some(peer) = peer_id {
            thread = thread.child(
                col()
                    .key("safety-scroll")
                    .w_full()
                    .h(310.0)
                    .px(14.0)
                    .pb(4.0)
                    .gap(10.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(safety_panel(state, peer, p)),
            );
        }
    }
    thread.child(messages).child(
        col().w_full().padding(12.0).child(
            row()
                .w_full()
                .padding(6.0)
                .gap(8.0)
                .center_y()
                .radius(999.0)
                .fill(p.surface)
                .border(1.0, p.border)
                .shadow(18.0, 10.0, p.shadow)
                .child(
                    ui::icon_button(&ui::ICON_PLUS, 44.0, "attach", "Attach a photo", false, p)
                        .on_press(move |_s: &mut State, tx: &mut Tx| {
                            let options = FileDialogOptions::new()
                                .filter("Images", &["image/*", "png", "jpg", "jpeg", "webp"]);
                            tx.pick_file(options, move |s: &mut State, result, _tx| {
                                let Ok(Some(handle)) = result else {
                                    return;
                                };
                                let Ok(bytes) = handle.read_bytes() else {
                                    s.error = Some("Could not read the chosen file.".into());
                                    return;
                                };
                                let mime = handle
                                    .mime()
                                    .unwrap_or("application/octet-stream")
                                    .to_string();
                                let name = handle.name().to_string();
                                s.attach_file(conversation_id, &name, &mime, bytes);
                            });
                        }),
                )
                .child(
                    ui::field(&state.message, "message", "Message", "Message…", p)
                        .grow(1.0)
                        .h(44.0)
                        .padding(11.0)
                        .radius(22.0)
                        .border(0.0, Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.message)
                        .on_submit(move |s: &mut State, _| send_message(s, conversation_id)),
                )
                .child(
                    ui::icon_button(&ui::ICON_SEND, 44.0, "send", "Send", true, p)
                        .on_press(move |s: &mut State| send_message(s, conversation_id)),
                ),
        ),
    )
}
