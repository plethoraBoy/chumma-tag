use super::*;

// ---------------------------------------------------------------------------
// Tags (matches)
// ---------------------------------------------------------------------------

pub(super) fn matches(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("matches")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(16.0);
    column = column.child(ui::screen_title(
        "Tags",
        Some("Who tagged you, and who you tagged."),
        if state.matches.is_empty() {
            None
        } else {
            Some(ui::count_pill(state.matches.len().to_string(), p))
        },
        p,
    ));
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }
    if state.new_match.is_some() {
        column = column.child(
            ui::feature_card("new-match", p)
                .child(ui::heading("It's mutual!", p))
                .child(
                    ui::caption(
                        "You both tagged. Only now can you see each other's profile and chat.",
                        p,
                    )
                    .w_full(),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            ui::secondary_button("Later", "new-match-later", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.new_match = None),
                        )
                        .child(
                            ui::primary_button("Say hi", "new-match-chat", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| {
                                    s.new_match = None;
                                    s.switch_tab(Tab::Chats);
                                }),
                        ),
                ),
        );
    }

    column = column.child(ui::section_label("Mutual tags", p));
    let mut list = col().key("match-list").w_full().gap(12.0);
    for m in &state.matches {
        let match_id = m.id;
        let peer_id = m.peer.user_id;
        let name = m.peer.display_name.clone();
        let mut card = ui::card(&format!("match-{match_id}"), p)
            .padding(18.0)
            .gap(12.0)
            .role("group")
            .label(format!("Match with {name}"))
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(ui::avatar(&name, 48.0, p))
                    .child(
                        col()
                            .grow(1.0)
                            .gap(2.0)
                            .child(
                                text(name.clone())
                                    .font(ui::SUBHEAD)
                                    .color(p.text)
                                    .truncate(),
                            )
                            .child(ui::micro(
                                format!("Matched {}", m.matched_at.format("%b %d")),
                                p,
                            )),
                    ),
            );
        if !m.peer.bio.is_empty() {
            card = card.child(ui::caption(&m.peer.bio, p).w_full());
        }
        if !m.peer.interests.is_empty() {
            let mut chips = row().w_full().gap(6.0).flex_wrap();
            for interest in m.peer.interests.iter().take(4) {
                chips = chips.child(ui::chip(interest.clone(), false, p));
            }
            card = card.child(chips);
        }
        card = card.child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(
                    ui::small_danger("Unmatch", &format!("unmatch-{match_id}"), p).on_press(
                        move |s: &mut State| {
                            s.request(
                                Action::Unmatch { match_id, peer_id },
                                vec![PendingCall::post(
                                    format!("/v1/matching/matches/{match_id}/unmatch"),
                                    json!({ "reason": "user_unmatched" }),
                                )],
                            );
                        },
                    ),
                )
                .child(
                    ui::primary_button("Say hi", &format!("chat-{match_id}"), p)
                        .h(44.0)
                        .px(18.0)
                        .on_press(move |s: &mut State| {
                            s.tab = Tab::Chats;
                            s.request(
                                Action::LoadConversationForPeer { peer_id },
                                vec![PendingCall::get("/v1/chat/conversations")],
                            );
                        }),
                ),
        );
        list = list.child(card);
    }
    if state.matches.is_empty() {
        list = list.child(if state.busy {
            ui::loading_state("Checking for tags…", "Mutual tags land here.", p)
        } else {
            ui::empty_state_action(
                "No tags yet",
                "When you and someone you crossed paths with both Tag, you match here.",
                Some(
                    ui::small_button("Start discovering", "tags-empty-discover", p)
                        .self_start()
                        .on_press(|s: &mut State| s.switch_tab(Tab::Discover)),
                ),
                p,
            )
        });
    }
    column.child(list)
}
