use super::*;

// ---------------------------------------------------------------------------
// Profile & settings
// ---------------------------------------------------------------------------

/// Write a passphrase-encrypted copy of the device identity to a file the
/// user picks.
fn export_backup(s: &mut State, tx: &mut Tx) {
    if s.backup_passphrase.text.len() < 8 {
        s.error = Some("Use a backup passphrase of at least 8 characters.".into());
        return;
    }
    if s.stored_device().is_none() {
        s.error = Some("Encryption is not set up on this device yet.".into());
        return;
    }
    let options = FileDialogOptions {
        file_name: Some("chummatag-backup.json".into()),
        ..Default::default()
    }
    .filter("ChummaTag backup", &["json"]);
    tx.pick_save_file(options, move |s: &mut State, result, _tx| {
        let Ok(Some(handle)) = result else {
            return;
        };
        let Some(device) = s.stored_device() else {
            return;
        };
        let written = crate::backup::export(&s.backup_passphrase.text, &device).and_then(|bytes| {
            handle
                .write_bytes(&bytes)
                .map_err(|_| "Could not write the backup file.".to_string())
        });
        match written {
            Ok(()) => {
                s.error = None;
                s.flash = Some("Encrypted backup saved. Keep it and its passphrase safe.".into());
                s.backup_passphrase = TextEdit::new("");
            }
            Err(err) => s.error = Some(err),
        }
    });
}

/// Read a passphrase-encrypted backup file and adopt the identity it holds.
fn restore_backup(s: &mut State, tx: &mut Tx) {
    if s.backup_passphrase.text.is_empty() {
        s.error = Some("Enter the backup passphrase.".into());
        return;
    }
    let options = FileDialogOptions::new().filter("ChummaTag backup", &["json"]);
    tx.pick_file(options, move |s: &mut State, result, _tx| {
        let Ok(Some(handle)) = result else {
            return;
        };
        let bytes = match handle.read_bytes() {
            Ok(bytes) => bytes,
            Err(_) => {
                s.error = Some("Could not read the backup file.".into());
                return;
            }
        };
        match crate::backup::import(&s.backup_passphrase.text, &bytes) {
            Ok(device) => match s.adopt_device(device) {
                Ok(()) => {
                    // The restored identity must survive a restart.
                    s.save_device();
                    s.error = None;
                    s.flash = Some("Encryption backup restored.".into());
                    s.backup_passphrase = TextEdit::new("");
                }
                Err(err) => s.error = Some(err),
            },
            Err(err) => s.error = Some(err),
        }
    });
}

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
    column = column.child(me_card);

    // Discovery.
    column = column.child(ui::section_label("Discovery", p));
    let mut discovery = ui::group("discovery", p);
    if let Some(settings) = &state.safety {
        discovery = discovery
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

    // Security: app passcode.
    column = column.child(ui::section_label("Security", p));
    let mut passcode = ui::group("passcode-group", p);
    if state.passcode.is_some() {
        passcode = passcode
            .child(ui::setting_row(
                "passcode",
                "Passcode",
                Some("On. ChummaTag locks when you ask."),
                None,
                p,
            ))
            .child(ui::row_divider(p))
            .child(
                col().w_full().px(18.0).py(14.0).gap(8.0).child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            ui::secondary_button("Lock now", "lock-now", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.lock_now()),
                        )
                        .child(
                            ui::danger_button("Remove passcode", "remove-passcode", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.remove_passcode()),
                        ),
                ),
            );
    } else if state.setting_passcode {
        let mut form = col()
            .w_full()
            .px(18.0)
            .py(14.0)
            .gap(10.0)
            .child(
                ui::field(
                    &state.passcode_input,
                    "new-passcode",
                    "New passcode",
                    "At least 4 digits",
                    p,
                )
                .on_edit(|s: &mut State| &mut s.passcode_input)
                .secure(),
            )
            .child(
                ui::field(
                    &state.passcode_confirm,
                    "confirm-passcode",
                    "Confirm passcode",
                    "Enter it again",
                    p,
                )
                .on_edit(|s: &mut State| &mut s.passcode_confirm)
                .secure(),
            );
        if let Some(err) = &state.lock_error {
            form = form.child(ui::banner(err, true, p));
        }
        form = form.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    ui::secondary_button("Cancel", "cancel-passcode", p)
                        .grow(1.0)
                        .on_press(|s: &mut State| s.cancel_passcode_setup()),
                )
                .child(
                    ui::primary_button("Save passcode", "save-passcode", p)
                        .grow(1.0)
                        .on_press(|s: &mut State| s.save_passcode()),
                ),
        );
        passcode = passcode.child(form);
    } else {
        passcode = passcode.child(ui::setting_row(
            "passcode",
            "Passcode",
            Some("Not set. Add one to lock ChummaTag."),
            Some(
                ui::small_button("Set up", "setup-passcode", p)
                    .on_press(|s: &mut State| s.begin_passcode_setup()),
            ),
            p,
        ));
    }
    column = column.child(passcode);

    // Encryption backup: export or restore the E2EE device identity.
    column = column.child(
        ui::group("encryption-backup", p)
            .child(
                col()
                    .w_full()
                    .px(18.0)
                    .pt(16.0)
                    .gap(4.0)
                    .child(text("Encryption backup").font(ui::SUBHEAD).color(p.text))
                    .child(
                        ui::caption(
                            "Save this device's messaging identity in a passphrase-protected file, or restore one. The file alone is useless without the passphrase, but together they can read your messages: keep both secret.",
                            p,
                        )
                        .w_full(),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .px(18.0)
                    .pb(16.0)
                    .pt(8.0)
                    .gap(10.0)
                    .child(
                        ui::field(
                            &state.backup_passphrase,
                            "backup-passphrase",
                            "Backup passphrase",
                            "At least 8 characters",
                            p,
                        )
                        .on_edit(|s: &mut State| &mut s.backup_passphrase)
                        .secure(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(
                                ui::secondary_button("Export backup", "export-backup", p)
                                    .grow(1.0)
                                    .on_press(|s: &mut State, tx: &mut Tx| export_backup(s, tx)),
                            )
                            .child(
                                ui::secondary_button("Restore backup", "restore-backup", p)
                                    .grow(1.0)
                                    .on_press(|s: &mut State, tx: &mut Tx| restore_backup(s, tx)),
                            ),
                    ),
            ),
    );

    // Devices of this account: approve a new device before it can chat.
    column = column.child(ui::section_label("Devices", p));
    let mut devices = ui::group("devices", p).child(ui::setting_row(
        "devices-summary",
        "Your devices",
        Some("A new device must be approved by an existing device before it can send or receive messages."),
        None,
        p,
    ));
    if state.device_pending {
        devices = devices.child(ui::row_divider(p)).child(
            col().w_full().px(18.0).pb(12.0).child(ui::banner(
                "This device is waiting for approval. Open ChummaTag on an approved device of your account.",
                true,
                p,
            )),
        );
    }
    let this_device = state.device_id;
    let this_approved = state
        .my_devices
        .iter()
        .any(|device| Some(device.device_id) == this_device && device.approved_at.is_some());
    if state.my_devices.is_empty() {
        devices = devices.child(ui::row_divider(p)).child(ui::setting_row(
            "devices-empty",
            "No devices loaded",
            Some("Sign in again to list your devices."),
            None,
            p,
        ));
    }
    for device in &state.my_devices {
        let device_id = device.device_id;
        let short = device_id.to_string()[..8].to_string();
        let is_this = Some(device_id) == this_device;
        let status = if device.revoked_at.is_some() {
            ui::outline_pill("Revoked", p)
        } else if device.approved_at.is_some() {
            ui::count_pill("Approved", p)
        } else {
            ui::outline_pill("Waiting", p)
        };
        devices = devices.child(ui::row_divider(p)).child(ui::setting_row(
            &format!("device-{device_id}"),
            &format!("Device {short}"),
            Some(if is_this {
                "This device"
            } else {
                "Another device"
            }),
            Some(status),
            p,
        ));
        if !is_this && device.approved_at.is_none() && device.revoked_at.is_none() && this_approved
        {
            devices = devices.child(
                col().w_full().px(18.0).pb(12.0).child(
                    ui::secondary_button("Approve this device", &format!("approve-{device_id}"), p)
                        .on_press(move |s: &mut State| s.approve_device(device_id)),
                ),
            );
        }
    }
    devices = devices
        .child(ui::row_divider(p))
        .child(
            col()
                .w_full()
                .px(18.0)
                .py(14.0)
                .gap(10.0)
                .child(ui::micro("Approval PIN", p))
                .child(
                    ui::caption(
                        "A PIN lets you approve a new device when none of your approved devices is available. Set or change it from an approved device.",
                        p,
                    )
                    .w_full(),
                )
                .child(
                    ui::field(&state.pin_new, "approval-pin", "Approval PIN", "6-12 digits", p)
                        .on_edit(|s: &mut State| &mut s.pin_new)
                        .secure(),
                )
                .child(
                    ui::secondary_button(
                        if state.pin_set { "Change PIN" } else { "Set PIN" },
                        "save-pin",
                        p,
                    )
                    .on_press(|s: &mut State| s.set_approval_pin()),
                ),
        );
    if state.device_pending {
        devices = devices.child(ui::row_divider(p)).child(
            col()
                .w_full()
                .px(18.0)
                .py(14.0)
                .gap(10.0)
                .child(ui::micro("Approve this device", p))
                .child(
                    ui::field(
                        &state.pin_approve,
                        "pending-pin",
                        "Approval PIN",
                        "Your approval PIN",
                        p,
                    )
                    .on_edit(|s: &mut State| &mut s.pin_approve)
                    .secure(),
                )
                .child(
                    ui::primary_button("Approve with PIN", "approve-with-pin", p).on_press(
                        |s: &mut State| {
                            if let Some(device) = s.device_id {
                                s.approve_device_with_pin(device);
                            }
                        },
                    ),
                ),
        );
    }
    column = column.child(devices);

    // Appearance: light and dark, following the system until picked here.
    let light = !p.dark;
    column = column.child(ui::section_label("Appearance", p)).child(
        ui::group("appearance", p).child(
            ui::switch_row_detail(
                "Light theme",
                "Brighter surfaces for daytime.",
                light,
                "theme-light",
                p,
            )
            .on_press(move |s: &mut State| {
                s.dark_override = Some(light);
            }),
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
