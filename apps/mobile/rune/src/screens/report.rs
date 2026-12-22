use super::*;

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

/// Every category the trust-safety service accepts, with its label.
pub(super) const REPORT_CATEGORIES: &[(&str, &str)] = &[
    ("harassment", "Harassment"),
    ("sexual_harassment", "Sexual harassment"),
    ("stalking", "Stalking"),
    ("threats", "Threats"),
    ("blackmail", "Blackmail"),
    ("impersonation", "Impersonation"),
    ("fake_account", "Fake account"),
    ("hate_speech", "Hate speech"),
    ("physical_threats", "Physical threats"),
    ("unwanted_sexual_content", "Unwanted sexual content"),
    ("ncii", "Intimate image without consent"),
    ("doxxing", "Doxxing"),
    ("fraud", "Fraud"),
    ("scam", "Scam"),
    ("repeated_unwanted_contact", "Repeated unwanted contact"),
    ("circumventing_blocks", "Circumventing a block"),
    ("underage", "Underage person"),
    ("safety_concern", "Safety concern"),
    ("inappropriate_content", "Inappropriate content"),
    ("spam", "Spam"),
    ("other", "Something else"),
];

pub(super) fn report(state: &State, p: &Palette) -> El {
    let conversation = state.open_conversation.and_then(|id| {
        state
            .conversations
            .iter()
            .find(|conversation| conversation.id == id)
    });
    let peer_name = conversation
        .map(|conversation| conversation.peer.display_name.clone())
        .unwrap_or_else(|| "this person".to_string());
    let peer_id = conversation.map(|conversation| conversation.peer.user_id);
    let conversation_id = state.open_conversation;

    let mut column = ui::scroll_column("report")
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
                ui::icon_button(&ui::ICON_BACK, 40.0, "report-back", "Back", false, p)
                    .on_press(|s: &mut State| s.screen = Screen::Main),
            )
            .child(ui::title("Report", p)),
    );
    column = column.child(
        ui::card("report-intro", p)
            .child(
                text(format!("What did {peer_name} do?"))
                    .font(ui::SUBHEAD)
                    .color(p.text),
            )
            .child(
                ui::caption(
                    "The safety team sees your account, the person you report and this conversation. Serious categories are triaged first.",
                    p,
                )
                .w_full(),
            ),
    );

    // Categories, two chips per row so long labels still fit.
    column = column.child(ui::section_label("Category", p));
    let mut category_rows = col()
        .w_full()
        .px(14.0)
        .py(14.0)
        .gap(8.0)
        .child(ui::caption("Pick the closest match.", p).w_full());
    for pair in REPORT_CATEGORIES.chunks(2) {
        let mut line = row().w_full().gap(8.0);
        for (value, label) in pair {
            let selected = state.report_category == *value;
            line = line.child(
                ui::chip(*label, selected, p).on_press(move |s: &mut State| {
                    s.report_category = (*value).to_string();
                }),
            );
        }
        category_rows = category_rows.child(line);
    }
    column = column.child(ui::group("report-categories", p).child(category_rows));

    column = column.child(ui::section_label("Details", p));
    column = column.child(ui::group("report-details-group", p).child(
        col()
            .w_full()
            .px(14.0)
            .py(14.0)
            .gap(8.0)
            .child(
                ui::field_tall(
                    &state.report_details,
                    "report-details",
                    "What happened",
                    "Optional. Times, places, what was said.",
                    p,
                )
                .on_edit(|s: &mut State| &mut s.report_details),
            )
            .child(
                ui::caption(
                    "Do not include passwords, one-time codes or anything you don't want moderators to read.",
                    p,
                )
                .w_full(),
            ),
    ));

    match (peer_id, conversation_id) {
        (Some(peer_id), Some(conversation_id)) => {
            column = column.child(
                ui::primary_button("Send report", "report-submit", p)
                    .w_full()
                    .on_press(move |s: &mut State| s.submit_report(peer_id, conversation_id)),
            );
        }
        _ => {
            column = column.child(ui::banner(
                "Open a conversation to report someone.",
                true,
                p,
            ));
        }
    }
    column
}
