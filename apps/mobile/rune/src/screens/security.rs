use super::*;

// ---------------------------------------------------------------------------
// Security Centre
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

/// Passcode, device approvals, encryption keys and backup in one place.
pub(super) fn security_center(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("security")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(18.0);
    column = column.child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(
                ui::icon_button(&ui::ICON_BACK, 40.0, "security-back", "Back", false, p).on_press(
                    |s: &mut State| {
                        s.screen = Screen::Main;
                        s.tab = Tab::Profile;
                    },
                ),
            )
            .child(ui::title("Security Centre", p)),
    );
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    // At-a-glance status of this device's protection.
    let approved = state
        .my_devices
        .iter()
        .any(|device| Some(device.device_id) == state.device_id && device.approved_at.is_some());
    let device_status = if state.device_pending {
        "Waiting for approval"
    } else if approved {
        "Approved"
    } else if state.my_devices.is_empty() {
        "Not loaded"
    } else {
        "Not approved"
    };
    let approval_pill = if state.device_pending {
        ui::outline_pill("Waiting", p)
    } else if approved {
        ui::count_pill("Approved", p)
    } else {
        ui::outline_pill("Unknown", p)
    };
    let device_line = match state.device_id {
        Some(id) => format!("Device {}", &id.to_string()[..8]),
        None => "No device identity yet".to_string(),
    };
    let verified_line = format!("{} verified", state.verified.len());
    let overview = ui::card("security-overview", p)
        .child(text("This device").font(ui::SUBHEAD).color(p.text))
        .child(ui::caption(device_line, p).w_full())
        .child(ui::divider(p))
        .child(ui::setting_row(
            "security-approval",
            "Device approval",
            Some(device_status),
            Some(approval_pill),
            p,
        ))
        .child(ui::row_divider(p))
        .child(ui::setting_row(
            "security-keys",
            "Encryption keys",
            Some(if state.keys_loaded {
                "Ready on this device"
            } else {
                "Not loaded yet"
            }),
            None,
            p,
        ))
        .child(ui::row_divider(p))
        .child(ui::setting_row(
            "security-passcode",
            "App passcode",
            Some(if state.passcode.is_some() {
                "On"
            } else {
                "Off"
            }),
            None,
            p,
        ))
        .child(ui::row_divider(p))
        .child(ui::setting_row(
            "security-pin",
            "Approval PIN",
            Some(if state.pin_set { "Set" } else { "Not set" }),
            None,
            p,
        ))
        .child(ui::row_divider(p))
        .child(ui::setting_row(
            "security-verified",
            "Verified contacts",
            Some(&verified_line),
            None,
            p,
        ));
    column = column.child(overview);

    // Trusted contacts: the people to alert if a check-in is missed.
    column = column.child(ui::section_label("Trusted contacts", p));
    let mut trusted = ui::group("trusted-contacts", p);
    if state.trusted_contacts.is_empty() {
        trusted = trusted.child(
            col().w_full().px(18.0).py(14.0).gap(4.0).child(
                ui::caption(
                    "Nobody yet. A trusted contact can be alerted if you miss a safety check-in.",
                    p,
                )
                .w_full(),
            ),
        );
    }
    for contact in &state.trusted_contacts {
        let id = contact.id;
        trusted = trusted.child(ui::row_divider(p)).child(ui::setting_row(
            &format!("trusted-{id}"),
            &contact.name,
            Some(contact.phone.as_str()),
            Some(
                ui::small_danger("Remove", &format!("trusted-remove-{id}"), p)
                    .on_press(move |s: &mut State| s.remove_trusted_contact(id)),
            ),
            p,
        ));
    }
    if state.trusted_contacts.len() < 3 {
        trusted = trusted.child(ui::row_divider(p)).child(
            col()
                .w_full()
                .px(18.0)
                .py(14.0)
                .gap(10.0)
                .child(
                    ui::field(&state.trusted_name, "trusted-name", "Name", "e.g. Mum", p)
                        .on_edit(|s: &mut State| &mut s.trusted_name),
                )
                .child(
                    ui::field(
                        &state.trusted_phone,
                        "trusted-phone",
                        "Phone",
                        "With country code",
                        p,
                    )
                    .on_edit(|s: &mut State| &mut s.trusted_phone),
                )
                .child(
                    ui::secondary_button("Add trusted contact", "trusted-add", p)
                        .on_press(|s: &mut State| s.add_trusted_contact()),
                ),
        );
    }
    column = column.child(trusted);

    // Running safety check-ins, including ones started from a chat.
    column = column.child(ui::section_label("Safety check-ins", p));
    let mut checkins = ui::group("safety-checkins", p);
    if state.check_ins.is_empty() {
        checkins = checkins.child(ui::setting_row(
            "checkins-empty",
            "No running check-ins",
            Some("Start one from a chat's options."),
            None,
            p,
        ));
    }
    for checkin in &state.check_ins {
        let id = checkin.id;
        let due = format!("Due by {}", checkin.expected_by.format("%H:%M UTC"));
        checkins = checkins.child(ui::row_divider(p)).child(ui::setting_row(
            &format!("running-{id}"),
            if checkin.status == "overdue" {
                "Overdue check-in"
            } else {
                "Active check-in"
            },
            Some(due.as_str()),
            Some(
                ui::small_button("I'm safe", &format!("checkin-safe-{id}"), p)
                    .on_press(move |s: &mut State| s.resolve_checkin(id, true)),
            ),
            p,
        ));
    }
    column = column.child(checkins);

    // App lock: passcode.
    column = column.child(ui::section_label("App lock", p));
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

    column
}
