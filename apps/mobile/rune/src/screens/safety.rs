use super::*;

/// Out-of-band verification panel: one fingerprint per active peer device,
/// plus an approval step whenever the peer's device set changed.
pub(super) fn safety_panel(state: &State, peer: Uuid, p: &Palette) -> El {
    let mut panel = ui::card("safety-number", p).padding(16.0);
    let devices = state.peer_device_safety(peer);
    if devices.is_empty() {
        return panel.child(ui::caption(
            "Send or open a message first to establish a secure session.",
            p,
        ));
    }
    panel = panel
        .child(ui::section_title("Safety numbers", p))
        .child(match state.transparency.iter().find(|(user, _, _)| *user == peer) {
            Some(_) => ui::pill("Key history verified", p),
            None => ui::outline_pill("Key history not pinned yet", p),
        })
        .child(
            ui::caption(
                "Compare each number with the other person in person or over a trusted channel. Matching numbers mean that device is the one you are talking to.",
                p,
            )
            .w_full(),
        );
    if state.has_device_change(peer) {
        panel = panel
            .child(ui::banner(
                "This contact's device list changed. Approve it only if they expect it.",
                true,
                p,
            ))
            .child(
                ui::secondary_button("Approve devices", "approve-devices", p)
                    .on_press(move |s: &mut State| s.approve_peer_devices(peer)),
            );
    }
    for (device, number, verified) in devices {
        let short = device.to_string()[..8].to_string();
        panel = panel.child(
            col()
                .key(format!("safety-{device}"))
                .w_full()
                .gap(8.0)
                .padding(14.0)
                .radius(18.0)
                .fill(p.input)
                .border(1.0, p.border)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(ui::micro(format!("Device {short}"), p))
                        .child(if verified {
                            ui::pill("Verified", p)
                        } else {
                            ui::outline_pill("Unverified", p)
                        }),
                )
                .child(text(number).font(ui::NUMERIC).color(p.text).wrap().w_full())
                .child(
                    ui::small_button(
                        if verified { "Verified" } else { "Verify" },
                        &format!("verify-{device}"),
                        p,
                    )
                    .on_press(move |s: &mut State| s.toggle_verified_device(device)),
                ),
        );
    }
    panel
}

// ---------------------------------------------------------------------------
// Emergency help
// ---------------------------------------------------------------------------

/// Emergency information for India. Nothing here dispatches police or
/// monitors users: it shows the official numbers and channels.
pub(super) fn emergency(_state: &State, p: &Palette) -> El {
    let line = |label: &str, number: &str| {
        row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(12.0)
            .py(6.0)
            .child(
                text(label.to_string())
                    .font(ui::BODY)
                    .color(p.text)
                    .wrap()
                    .grow(1.0),
            )
            .child(text(number.to_string()).font(ui::NUMERAL).color(p.coral))
    };
    let mut column = ui::scroll_column("emergency")
        .px(18.0)
        .pt(2.0)
        .pb(10.0)
        .gap(14.0);
    column = column
        .child(ui::title("Emergency help", p))
        .child(
            ui::caption(
                "If you are in immediate danger, call 112 first. Everything here is an official channel; ChummaTag never dispatches help for you.",
                p,
            )
            .w_full(),
        );
    column = column.child(
        ui::feature_card("emergency-numbers", p)
            .child(ui::section_title("Official numbers", p))
            .child(line("Emergency (police, fire, medical)", "112"))
            .child(ui::divider(p))
            .child(line("Cybercrime helpline", "1930"))
            .child(ui::divider(p))
            .child(line("Women's helpline", "181"))
            .child(ui::divider(p))
            .child(
                ui::caption(
                    "National Cyber Crime Reporting Portal: cybercrime.gov.in",
                    p,
                )
                .w_full(),
            ),
    );
    column = column
        .child(
            ui::card("emergency-guidance", p)
                .child(ui::section_title("If it is safe", p))
                .child(
                    ui::caption(
                        "If you are in immediate danger, call 112 first. Then, if it is safe: block the person (Chats → open the conversation → Block), keep screenshots of what happened, and do not delete the conversation.",
                        p,
                    )
                    .w_full(),
                )
                .child(
                    ui::caption(
                        "ChummaTag cannot dispatch police and does not monitor emergencies. These are official channels only.",
                        p,
                    )
                    .w_full(),
                ),
        )
        .child(
            ui::card("emergency-actions", p)
                .child(ui::section_title("Next steps", p))
                .child(
                    ui::secondary_button("Block or report", "emergency-report", p).on_press(
                        |s: &mut State| {
                            s.screen = Screen::Main;
                            s.tab = Tab::Chats;
                            s.request(
                                Action::LoadConversations,
                                vec![PendingCall::get("/v1/chat/conversations")],
                            );
                        },
                    ),
                )
                .child(
                    ui::secondary_button("Back to safety settings", "emergency-back", p)
                        .on_press(|s: &mut State| {
                            s.screen = Screen::Main;
                            s.tab = Tab::Profile;
                        }),
                ),
        );
    column
}
