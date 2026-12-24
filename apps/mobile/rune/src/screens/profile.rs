use super::*;

// ---------------------------------------------------------------------------
// Profile & settings
// ---------------------------------------------------------------------------

pub(super) fn profile(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("profile")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(18.0);
    column = column.child(ui::screen_title("You", None, None, p));
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    let me = state.me();
    let name = me
        .and_then(|session| session.user.display_name.clone())
        .unwrap_or_else(|| "You".to_string());
    let phone = me
        .map(|session| session.user.phone_masked.clone())
        .unwrap_or_default();
    let bio = state
        .profile
        .as_ref()
        .and_then(|profile| profile.profile.as_ref())
        .map(|profile| profile.bio.clone())
        .unwrap_or_default();
    let mut me_card = ui::card("me", p).child(
        row()
            .w_full()
            .gap(14.0)
            .center_y()
            .child(ui::avatar(&name, 60.0, p))
            .child(
                col()
                    .grow(1.0)
                    .gap(3.0)
                    .child(text(name.clone()).font(ui::HEADING).color(p.text))
                    .child(ui::caption(phone, p)),
            ),
    );
    if !bio.is_empty() {
        me_card = me_card.child(ui::caption(bio, p).w_full());
    }
    let languages = state
        .profile
        .as_ref()
        .and_then(|profile| profile.profile.as_ref())
        .map(|profile| profile.languages.clone())
        .unwrap_or_default();
    if !languages.is_empty() {
        let mut tags = row().w_full().gap(6.0).flex_wrap();
        for tag in languages {
            tags = tags.child(ui::outline_pill(tag.to_uppercase(), p));
        }
        me_card = me_card.child(tags);
    }
    column = column.child(me_card);

    // Your details: edit the name, bio and interests shown after a mutual tag.
    column = column.child(ui::section_label("Your details", p));
    if state.editing_profile {
        let mut editor = ui::group("profile-editor", p).child(
            col()
                .w_full()
                .px(18.0)
                .py(14.0)
                .gap(10.0)
                .child(
                    ui::field(&state.display_name, "edit-name", "Display name", "Aria", p)
                        .on_edit(|s: &mut State| &mut s.display_name),
                )
                .child(
                    ui::field_tall(
                        &state.bio,
                        "edit-bio",
                        "Short bio",
                        "Coffee, live music, long walks.",
                        p,
                    )
                    .on_edit(|s: &mut State| &mut s.bio),
                )
                .child(avatar_editor(state, p))
                .child(ui::micro("Languages", p))
                .child(language_editor(state, p))
                .child(ui::micro("Interests", p)),
        );
        if state.interests_catalog.is_empty() {
            editor = editor.child(ui::setting_row(
                "interests-loading",
                "Interests",
                Some("Loading the catalog…"),
                None,
                p,
            ));
        } else {
            let entries: Vec<(String, String)> = state
                .interests_catalog
                .iter()
                .map(|interest| {
                    (
                        interest.id.clone(),
                        format!("{} {}", interest.emoji, interest.label),
                    )
                })
                .collect();
            for pair in entries.chunks(2) {
                let mut line = row().w_full().gap(8.0).px(18.0);
                for (id, label) in pair {
                    let selected = state.selected_interests.contains(id);
                    let id = id.clone();
                    line = line.child(
                        ui::chip(label.clone(), selected, p)
                            .on_press(move |s: &mut State| s.toggle_interest(&id)),
                    );
                }
                editor = editor.child(line);
            }
        }
        editor = editor.child(
            row()
                .w_full()
                .px(18.0)
                .pb(14.0)
                .gap(8.0)
                .child(
                    ui::secondary_button("Cancel", "profile-edit-cancel", p)
                        .grow(1.0)
                        .on_press(|s: &mut State| s.cancel_profile_edit()),
                )
                .child(
                    ui::primary_button("Save", "profile-edit-save", p)
                        .grow(1.0)
                        .on_press(|s: &mut State| s.save_profile_edit()),
                ),
        );
        column = column.child(editor);
    } else {
        column = column.child(
            ui::group("profile-details", p).child(
                ui::setting_row(
                    "edit-profile",
                    "Edit profile",
                    Some("Name, bio and interests"),
                    Some(icon(&ui::ICON_CHEVRON_RIGHT, 16.0).color(p.faint)),
                    p,
                )
                .on_press(|s: &mut State| s.begin_profile_edit()),
            ),
        );
    }

    // Discovery.
    column = column.child(ui::section_label("Discovery", p));
    let mut discovery = ui::group("discovery", p).child(
        ui::switch_row_detail(
            "Appear in discovery",
            "Off hides your card from new people. Your chats stay open.",
            state.discoverable,
            "discoverable",
            p,
        )
        .on_press(|s: &mut State| {
            let next = !s.discoverable;
            s.discoverable = next;
            s.request(
                Action::UpdateDiscoverable,
                vec![PendingCall::put(
                    "/v1/profile/me/preferences",
                    json!({ "discoverable": next }),
                )],
            );
        }),
    );
    if let Some(settings) = &state.safety {
        discovery = discovery
            .child(ui::row_divider(p))
            .child(
                ui::switch_row_detail(
                    "Pause discovery",
                    "Nobody new can tag you. Chats stay open.",
                    settings.paused_matching,
                    "paused-matching",
                    p,
                )
                .on_press(|s: &mut State| {
                    let paused = s
                        .safety
                        .as_ref()
                        .map(|safety| !safety.paused_matching)
                        .unwrap_or(true);
                    s.request(
                        Action::UpdateSafety {
                            require_mutual: None,
                            paused: Some(paused),
                        },
                        vec![PendingCall::patch(
                            "/v1/safety/settings",
                            json!({ "paused_matching": paused }),
                        )],
                    );
                }),
            )
            .child(ui::row_divider(p))
            .child(
                ui::switch_row_detail(
                    "Only shared interests",
                    "Cards only show people who share an interest with you.",
                    settings.require_mutual_interests,
                    "mutual-interests",
                    p,
                )
                .on_press(|s: &mut State| {
                    let require = s
                        .safety
                        .as_ref()
                        .map(|safety| !safety.require_mutual_interests)
                        .unwrap_or(true);
                    s.request(
                        Action::UpdateSafety {
                            require_mutual: Some(require),
                            paused: None,
                        },
                        vec![PendingCall::patch(
                            "/v1/safety/settings",
                            json!({ "require_mutual_interests": require }),
                        )],
                    );
                }),
            );
    } else {
        discovery = discovery.child(ui::setting_row(
            "discovery-loading",
            "Discovery settings",
            Some("Not loaded yet."),
            None,
            p,
        ));
    }
    column = column.child(discovery);

    // Notifications.
    column = column.child(ui::section_label("Notifications", p));
    let mut notifications = ui::group("notifications", p);
    if let Some(prefs) = &state.notification_prefs {
        let rows = [
            ("Matches", prefs.matches, "notif-matches", "matches"),
            ("Messages", prefs.messages, "notif-messages", "messages"),
            ("Safety", prefs.safety, "notif-safety", "safety"),
            ("Social", prefs.social, "notif-social", "social"),
        ];
        for (index, (label, value, key, field)) in rows.into_iter().enumerate() {
            if index > 0 {
                notifications = notifications.child(ui::row_divider(p));
            }
            notifications = notifications.child(ui::switch_row(label, value, key, p).on_press(
                move |s: &mut State| {
                    let next = !value;
                    let (matches, messages, safety, social) = match field {
                        "matches" => (Some(next), None, None, None),
                        "messages" => (None, Some(next), None, None),
                        "safety" => (None, None, Some(next), None),
                        _ => (None, None, None, Some(next)),
                    };
                    s.request(
                        Action::UpdateNotifications {
                            matches,
                            messages,
                            safety,
                            social,
                        },
                        vec![PendingCall::patch(
                            "/v1/notifications/preferences",
                            json!({ field: next }),
                        )],
                    );
                },
            ));
        }
    } else {
        notifications = notifications.child(ui::setting_row(
            "notifications-loading",
            "Notifications",
            Some("Not loaded yet."),
            None,
            p,
        ));
    }
    column = column.child(notifications);

    // Safety.
    column = column.child(ui::section_label("Safety", p));
    let blocked_detail = if state.blocked.is_empty() {
        "Nobody right now".to_string()
    } else {
        format!("{} blocked", state.blocked.len())
    };
    let mut safety = ui::group("blocked", p)
        .child(
            ui::setting_row(
                "emergency-help",
                "Emergency help",
                Some("Official numbers and next steps"),
                Some(icon(&ui::ICON_CHEVRON_RIGHT, 16.0).color(p.faint)),
                p,
            )
            .on_press(|s: &mut State| {
                s.screen = Screen::Emergency;
            }),
        )
        .child(ui::row_divider(p))
        .child(ui::setting_row(
            "blocked-people",
            "Blocked people",
            Some(&blocked_detail),
            None,
            p,
        ));
    for user in &state.blocked {
        let user_id = user.user_id;
        let short = format!("{}…", &user_id.to_string()[..8]);
        safety = safety.child(ui::row_divider(p)).child(ui::setting_row(
            &format!("blocked-{user_id}"),
            &short,
            None,
            Some(
                ui::small_danger("Unblock", &format!("unblock-{user_id}"), p).on_press(
                    move |s: &mut State| {
                        s.request(
                            Action::Unblock { user_id },
                            vec![PendingCall::delete(format!("/v1/safety/blocks/{user_id}"))],
                        );
                    },
                ),
            ),
            p,
        ));
    }
    column = column.child(safety);

    // Active restrictions.
    if !state.restrictions.is_empty() {
        column = column.child(ui::section_label("Restrictions", p));
        let mut restrictions = ui::group("restrictions", p);
        for restriction in &state.restrictions {
            restrictions = restrictions.child(ui::setting_row(
                &format!("restriction-{}", restriction.id),
                &restriction.action.replace('_', " "),
                Some(&restriction.reason),
                None,
                p,
            ));
        }
        column = column.child(restrictions);
    }

    // Security Centre: passcode, devices and encryption backup live there.
    column = column.child(ui::section_label("Security", p));
    column = column.child(
        ui::group("security-centre-group", p).child(
            ui::setting_row(
                "security-centre",
                "Security Centre",
                Some(if state.passcode.is_some() {
                    "Passcode on"
                } else {
                    "Passcode off"
                }),
                Some(icon(&ui::ICON_CHEVRON_RIGHT, 16.0).color(p.faint)),
                p,
            )
            .on_press(|s: &mut State| s.screen = Screen::SecurityCenter),
        ),
    );

    // Appearance: the Theme Studio owns the mode, presets and custom themes.
    let theme_detail = format!(
        "{} · {}",
        state.theme.active_name(),
        state.theme.settings.appearance.label()
    );
    column = column.child(ui::section_label("Appearance", p)).child(
        ui::group("appearance", p).child(
            ui::setting_row(
                "customize-theme",
                "Customize theme",
                Some(&theme_detail),
                Some(icon(&ui::ICON_CHEVRON_RIGHT, 16.0).color(p.icon)),
                p,
            )
            .on_press(|s: &mut State| s.open_theme_studio()),
        ),
    );

    // Account.
    column = column.child(ui::section_label("Account", p));
    let mut account = ui::group("account", p).child(
        col().w_full().padding(14.0).gap(10.0).child(
            ui::secondary_button("Sign out", "sign-out", p)
                .w_full()
                .on_press(|s: &mut State| {
                    s.request(
                        Action::Logout,
                        vec![PendingCall::post(
                            "/v1/auth/logout",
                            json!({ "all_sessions": false }),
                        )],
                    );
                }),
        ),
    );
    if state.confirm_delete {
        account = account.child(ui::row_divider(p)).child(
            col()
                .w_full()
                .px(14.0)
                .py(14.0)
                .gap(10.0)
                .child(
                    ui::caption(
                        "This deletes your account and content. It cannot be undone.",
                        p,
                    )
                    .w_full(),
                )
                .child(
                    ui::danger_button(
                        "Tap again to delete permanently",
                        "delete-account-confirm",
                        p,
                    )
                    .on_press(|s: &mut State| {
                        s.request(
                            Action::DeleteAccount,
                            vec![PendingCall::delete_with_body(
                                "/v1/auth/account",
                                json!({ "confirmation": "DELETE" }),
                            )],
                        );
                        s.confirm_delete = false;
                    }),
                ),
        );
    } else {
        account = account.child(ui::row_divider(p)).child(
            col().w_full().px(14.0).py(14.0).child(
                ui::danger_button("Delete my account", "delete-account", p)
                    .w_full()
                    .on_press(|s: &mut State| s.confirm_delete = true),
            ),
        );
    }
    column = column.child(account);

    if cfg!(debug_assertions) {
        column = column.child(ui::section_label("Developer", p)).child(
            ui::card("developer", p)
                .child(ui::micro("Developer connection", p))
                .child(server_field(state, p)),
        );
    }
    column
}
