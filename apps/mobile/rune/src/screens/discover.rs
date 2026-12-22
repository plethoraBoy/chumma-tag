use super::*;

// ---------------------------------------------------------------------------
// Discover
// ---------------------------------------------------------------------------

/// Concentric radar rings with a sweeping beam while discovery is live.
fn radar(p: &Palette, active: bool) -> El {
    let size = 264.0;
    let mut shell = el().w(size).h(size).center().key("radar");
    for (diameter, border) in [
        (size, p.border),
        (192.0, p.border),
        (120.0, p.border_strong),
    ] {
        let inset = (size - diameter) / 2.0;
        shell = shell.child(
            el().key(format!("ring-{diameter}"))
                .absolute(inset, inset)
                .w(diameter)
                .h(diameter)
                .radius(diameter / 2.0)
                .border(1.0, border),
        );
    }
    if active {
        shell = shell.child(
            el().key("sweep")
                .absolute(0.0, 0.0)
                .w(size)
                .h(size)
                .looping(LoopSpec::rotation(6.0))
                .child(icon(&ui::ICON_SWEEP, size).color(p.mint)),
        );
    }
    shell.child(
        el().key("radar-center")
            .w(12.0)
            .h(12.0)
            .radius(6.0)
            .fill(p.mint),
    )
}

fn searching_caption(p: &Palette) -> El {
    row()
        .w_full()
        .justify_center()
        .center_y()
        .gap(7.0)
        .child(ui::dot(p.mint))
        .child(ui::dot(p.mint.alpha(0.5)))
        .child(ui::dot(p.mint.alpha(0.22)))
        .child(
            text("Looking for people you crossed paths with")
                .font(ui::CAPTION)
                .color(p.muted),
        )
}

fn start_discovery(s: &mut State) {
    s.request(
        Action::StartSession,
        vec![PendingCall::post("/v1/discovery/sessions", json!({}))],
    );
}

fn stop_discovery(s: &mut State) {
    s.request(
        Action::StopSession,
        vec![PendingCall::post("/v1/discovery/sessions/stop", json!({}))],
    );
}

fn refresh_cards(s: &mut State) {
    s.request(
        Action::LoadCards,
        vec![PendingCall::get("/v1/discovery/cards")],
    );
}

fn decision_call(pair_id: Uuid, tag: bool) -> PendingCall {
    PendingCall::post(
        format!("/v1/matching/pairs/{pair_id}/decision"),
        json!({ "decision": if tag { "tag" } else { "skip" } }),
    )
}

/// Send a decision now. A Skip still in its undo window rides along in the
/// same batch, so both decisions reach the server in order.
fn decide(s: &mut State, pair_id: Uuid, tag: bool) {
    let mut calls = Vec::new();
    if let Some(pending) = s.pending_skip.take() {
        calls.push(decision_call(pending.card.pair_id, false));
    }
    calls.push(decision_call(pair_id, tag));
    s.swipe_x = 0.0;
    s.request(Action::Decide { pair_id, tag }, calls);
}

/// The quiet row that keeps a skipped card undoable until its window ends.
fn undo_bar(state: &State, p: &Palette) -> Option<El> {
    state.pending_skip.as_ref()?;
    Some(ui::fade_in(
        ui::pressable(
            row()
                .key("undo-skip")
                .w_full()
                .h(48.0)
                .px(14.0)
                .gap(10.0)
                .center_y()
                .radius(16.0)
                .fill(p.surface_alt)
                .role("button")
                .label("Undo skip")
                .child(ui::dot(p.muted))
                .child(ui::caption("Skipped someone", p).grow(1.0))
                .child(text("Undo").font(ui::BUTTON_SM).color(p.text)),
        )
        .on_press(|s: &mut State| s.undo_skip()),
    ))
}

/// Who this person is looking for: the saved age range, editable in place.
fn age_filter(state: &State, p: &Palette) -> El {
    if state.editing_age {
        return col()
            .key("age-editor")
            .w_full()
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(
                        ui::field(&state.age_min, "age-min", "Minimum age", "18", p)
                            .grow(1.0)
                            .h(48.0)
                            .on_edit(|s: &mut State| &mut s.age_min),
                    )
                    .child(text("to").font(ui::CAPTION).color(p.muted))
                    .child(
                        ui::field(&state.age_max, "age-max", "Maximum age", "99", p)
                            .grow(1.0)
                            .h(48.0)
                            .on_edit(|s: &mut State| &mut s.age_max),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        ui::secondary_button("Cancel", "age-cancel", p)
                            .grow(1.0)
                            .h(44.0)
                            .on_press(|s: &mut State| s.cancel_age_edit()),
                    )
                    .child(
                        ui::primary_button("Save range", "age-save", p)
                            .grow(1.0)
                            .h(44.0)
                            .on_press(|s: &mut State| s.save_age_range()),
                    ),
            );
    }
    el().key("age-pill")
        .w_full()
        .h(62.0)
        .px(16.0)
        .center()
        .radius(999.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .gap(1.0)
                        .child(ui::micro("Looking for", p))
                        .child(
                            text(format!(
                                "Ages {}–{}",
                                state.age_min.text.trim(),
                                state.age_max.text.trim()
                            ))
                            .font(ui::BODY_STRONG)
                            .color(p.text),
                        ),
                )
                .child(
                    ui::small_button("Change", "age-edit", p)
                        .on_press(|s: &mut State| s.begin_age_edit()),
                ),
        )
}

pub(super) fn discover(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("discover")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(18.0);
    let subtitle = if !state.discovering {
        "Crossed paths, not profiles."
    } else if state.cards.is_empty() {
        "Searching nearby"
    } else {
        "Someone crossed your path"
    };
    column =
        column.child(ui::screen_title("Discover", Some(subtitle), None, p).key("discover-title"));
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }
    column = column.child(age_filter(state, p));
    if let Some(undo) = undo_bar(state, p) {
        column = column.child(undo);
    }

    if !state.discovering {
        return column
            .child(col().key("consent-radar").w_full().pt(10.0).pb(4.0).center().child(radar(p, false)))
            .child(
                ui::feature_card("consent", p)
                    .child(ui::heading("Crossed paths with someone?", p))
                    .child(
                        ui::caption(
                            "Discovering uses Bluetooth Low Energy nearby. Nothing about where you are is ever stored or shown. One connection at a time: you choose Tag or Skip for each anonymous card.",
                            p,
                        )
                        .w_full(),
                    )
                    .child(
                        ui::primary_button("Start discovering", "start-session", p)
                            .on_press(|s: &mut State| start_discovery(s)),
                    ),
            )
            .child(
                ui::small_button("Refresh cards", "refresh-cards", p)
                    .key("consent-refresh")
                    .self_start()
                    .on_press(|s: &mut State| refresh_cards(s)),
            );
    }

    if state.cards.is_empty() {
        column = column
            .child(
                col()
                    .key("search-radar")
                    .w_full()
                    .pt(16.0)
                    .pb(8.0)
                    .center()
                    .child(radar(p, true)),
            )
            .child(searching_caption(p).key("search-caption"));
        if state.busy {
            column = column.child(ui::loading_state(
                "Looking around...",
                "Nearby cards appear here.",
                p,
            ));
        }
        return column
            .child(
                row()
                    .w_full()
                    .key("search-hint")
                    .justify_center()
                    .child(ui::micro(
                        "Keep the app open. Cards appear as people cross your path.",
                        p,
                    )),
            )
            .child(
                row()
                    .key("search-actions")
                    .w_full()
                    .justify_center()
                    .gap(10.0)
                    .child(
                        ui::small_button("Refresh", "refresh-cards", p)
                            .on_press(|s: &mut State| refresh_cards(s)),
                    )
                    .child(
                        ui::small_danger("Stop", "stop-session", p)
                            .on_press(|s: &mut State| stop_discovery(s)),
                    ),
            );
    }

    if let Some(card) = state.cards.first() {
        let card_id = card.card_id;
        let pair_id = card.pair_id;
        let short_id = card_id.to_string()[..8].to_string();
        let dx = state.swipe_x;
        let armed = if dx >= SWIPE_COMMIT_POINTS {
            Some(true)
        } else if dx <= -SWIPE_COMMIT_POINTS {
            Some(false)
        } else {
            None
        };
        let interests_line = if card.shared_interests.is_empty() {
            "No shared interests listed.".to_string()
        } else {
            format!("Shared interests: {}.", card.shared_interests.join(", "))
        };
        let card_label = format!(
            "Anonymous encounter card. {interests_line} Swipe left to skip, right to tag, or use the buttons below."
        );
        let mut shared = row().w_full().gap(6.0).flex_wrap();
        for interest in &card.shared_interests {
            shared = shared.child(ui::chip(interest.clone(), false, p));
        }
        if card.shared_interests.is_empty() {
            shared = shared.child(ui::caption("No shared interests listed.", p));
        }
        column = column
            .child(
                ui::feature_card("encounter", p)
                    .padding(24.0)
                    .gap(14.0)
                    .offset(dx, 0.0)
                    .rotate(dx * 0.0012)
                    .offset_motion(Spring::SNAPPY)
                    .touch_drag_axis(true)
                    .claims_drag_axis(true)
                    .role("group")
                    .label(card_label)
                    .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| match d.phase {
                        Phase::Down => s.swipe_x = 0.0,
                        Phase::Move => {
                            s.swipe_x = d.dx;
                            // The card tracks the finger instead of easing after it.
                            tx.instant();
                        }
                        Phase::Up => {
                            s.swipe_x = 0.0;
                            if d.cancelled() {
                                return;
                            }
                            if d.dx >= SWIPE_COMMIT_POINTS {
                                decide(s, pair_id, true);
                            } else if d.dx <= -SWIPE_COMMIT_POINTS {
                                s.skip_card(pair_id);
                            }
                        }
                    })
                    .child(
                        row()
                            .w_full()
                            .justify_center()
                            .pb(2.0)
                            .child(
                                el().w(44.0).h(5.0).radius(3.0).fill(match armed {
                                    Some(true) => p.mint,
                                    Some(false) => p.coral,
                                    None => p.border_strong,
                                }),
                            ),
                    )
                    .child(
                        text("Someone")
                            .font(ui::DISPLAY)
                            .color(p.text)
                            .wrap()
                            .w_full(),
                    )
                    .child(
                        ui::caption(
                            "You crossed paths just now. Your name stays hidden until you both Tag.",
                            p,
                        )
                        .w_full(),
                    )
                    .child(shared)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .pt(2.0)
                            .child(ui::dot(p.mint))
                            .child(ui::micro("Crossed paths nearby", p).grow(1.0))
                            .child(ui::micro(format!("Card {short_id}"), p)),
                    ),
            )
            .child(
                row()
                    .key("encounter-actions")
                    .w_full()
                    .gap(12.0)
                    .child(
                        ui::secondary_button("Skip", "skip", p)
                            .grow(1.0)
                            .h(52.0)
                            .on_press(move |s: &mut State| s.skip_card(pair_id)),
                    )
                    .child(
                        ui::primary_button("Tag", "tag", p)
                            .grow(1.0)
                            .on_press(move |s: &mut State| decide(s, pair_id, true)),
                    ),
            )
            .child(
                row()
                    .key("encounter-status")
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(ui::dot(p.mint))
                            .child(ui::micro("Discovering nearby", p)),
                    )
                    .child(
                        ui::small_danger("Stop", "stop-session", p)
                            .on_press(|s: &mut State| stop_discovery(s)),
                    ),
            );
    }
    column
}
