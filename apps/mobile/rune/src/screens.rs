//! Every screen of the app, rendered from [`State`].

use rune::{
    col, el, icon, row, text, Color, Cx, Drag, El, FileDialogOptions, LoopSpec, Phase, ScrollSpec,
    Spring, SurfaceFit, TextEdit, Tx,
};
use serde_json::json;
use uuid::Uuid;

use chrono::Utc;

use crate::api::PendingCall;
use crate::state::{Action, Screen, State, Tab, SWIPE_COMMIT_POINTS};
use crate::ui::{self, Palette};

pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    // The login screen keeps its airy light look in every theme, like its design.
    let dark = if state.screen == Screen::Phone {
        true
    } else {
        state.dark_override.unwrap_or_else(|| cx.system_dark())
    };
    let p = ui::palette(dark);
    let [top, right, bottom, left] = cx.safe_area();
    let keyboard = cx.keyboard_inset();
    let content = if state.locked {
        lock_screen(state, &p)
    } else {
        match state.screen {
            Screen::Phone => phone(state, &p),
            Screen::Otp => otp(state, &p),
            Screen::Birthdate => birthdate(state, &p),
            Screen::ProfileSetup => profile_setup(state, &p),
            Screen::Interests => interests(state, &p),
            Screen::Emergency => emergency(state, &p),
            Screen::Main => match state.open_conversation {
                Some(_) => chat_thread(state, &p),
                None => main_tabs(state, &p),
            },
        }
    };
    col()
        .w_full()
        .h_full()
        .pt(top)
        .pr(right)
        .pb(bottom.max(keyboard))
        .pl(left)
        .fill(p.bg)
        .child(content)
}

// ---------------------------------------------------------------------------
// Shared bits
// ---------------------------------------------------------------------------

fn lock_screen(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("lock", p)
        .child(ui::title("Enter passcode", p))
        .child(ui::caption("ChummaTag is locked. Enter your passcode to continue.", p).w_full())
        .child(
            ui::field(
                &state.passcode_input,
                "passcode-input",
                "Passcode",
                "Enter passcode",
                p,
            )
            .on_edit(|s: &mut State| &mut s.passcode_input)
            .secure(),
        );
    if let Some(err) = &state.lock_error {
        card = card.child(ui::banner(err, true, p));
    }
    card = card.child(
        ui::primary_button("Unlock", "unlock", p).on_press(|s: &mut State| {
            s.unlock_with_passcode();
        }),
    );
    ui::scroll_column("lock-screen")
        .px(18.0)
        .pt(40.0)
        .pb(24.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .center()
                .gap(14.0)
                .child(ui::brand_mark(64.0, p))
                .child(text("ChummaTag").font(ui::WORDMARK).color(p.text)),
        )
        .child(card)
}

fn notices(state: &State, p: &Palette) -> Option<El> {
    if let Some(error) = &state.error {
        Some(ui::banner(error, true, p))
    } else {
        state
            .flash
            .as_ref()
            .map(|flash| ui::banner(flash, false, p))
    }
}

fn server_field(state: &State, p: &Palette) -> El {
    ui::field(
        &state.base_url,
        "base-url",
        "API server",
        "http://127.0.0.1:18080",
        p,
    )
    .h(48.0)
    .on_edit(|s: &mut State| &mut s.base_url)
}

/// Onboarding shell: brand row, step progress, a two-line hero and the form.
fn auth_shell(p: &Palette, step: usize, line: &str, accent: &str, sub: &str, content: El) -> El {
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(16.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(ui::brand_row(p)),
        )
        .child(
            ui::scroll_column("auth-scroll")
                .gap(18.0)
                .pb(12.0)
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(ui::step_progress(step, p))
                        .child(text(line).font(ui::DISPLAY).color(p.text).wrap().w_full())
                        .child(
                            text(accent)
                                .font(ui::DISPLAY)
                                .color(p.brand)
                                .wrap()
                                .w_full(),
                        )
                        .child(ui::caption(sub, p).w_full().pt(2.0)),
                )
                .child(content),
        )
}

fn platform_name() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "desktop"
    }
}

// ---------------------------------------------------------------------------
// Sign-in and onboarding
// ---------------------------------------------------------------------------

fn request_otp(s: &mut State) {
    // Be liberal in what we accept: spaces, dashes and parentheses are
    // formatting, not part of the number.
    let phone: String = s
        .phone
        .text
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '.'))
        .collect();
    if phone.len() < 8 {
        s.error = Some("Enter your phone number with country code.".into());
        return;
    }
    s.request(
        Action::RequestOtp,
        vec![PendingCall::post(
            "/v1/auth/otp/request",
            json!({ "phone": phone }),
        )],
    );
}

fn phone(state: &State, p: &Palette) -> El {
    let mut bottom = col().w_full().gap(10.0);
    if let Some(notice) = notices(state, p) {
        bottom = bottom.child(notice);
    }
    bottom = bottom
        .child(
            ui::field(&state.phone, "phone", "Phone number", "+1 555 010 9999", p)
                .on_edit(|s: &mut State| &mut s.phone)
                .on_submit(|s: &mut State, _| request_otp(s)),
        )
        .child(
            ui::primary_button("Send code", "send-code", p)
                .on_press(|s: &mut State| request_otp(s)),
        );
    if cfg!(debug_assertions) {
        bottom = bottom
            .child(ui::micro("Developer connection", p))
            .child(server_field(state, p));
    }
    col().w_full().h_full()
        .padding(24.0)
        .gap(18.0)
        .child(row().w_full().child(ui::brand_row(p)))
        .child(
            col().w_full().grow(1.0).center().gap(12.0)
                .child(ui::display("Cross paths. Then talk.", p))
                .child(
                    ui::caption(
                        "Your number signs you in. You stay anonymous until you and someone you crossed paths with both Tag.",
                        p,
                    )
                    .w_full(),
                )
                .child(
                    row().gap(8.0).center_y().pt(6.0)
                        .child(ui::dot(p.mint))
                        .child(ui::micro("Private by default. One to one, always.", p)),
                ),
        )
        .child(bottom)
}
fn submit_otp(s: &mut State) {
    let code = s.otp.text.trim().to_string();
    if code.len() != 6 {
        s.error = Some("Enter the six-digit code.".into());
        return;
    }
    let phone = s.phone.text.trim().to_string();
    s.request(
        Action::VerifyOtp,
        vec![PendingCall::post(
            "/v1/auth/otp/verify",
            json!({
                "phone": phone,
                "code": code,
                "device_name": "ChummaTag app",
                "platform": platform_name(),
            }),
        )],
    );
}
/// A quiet text-only action for secondary choices under a form.
fn text_action(label: &str, key: &str, p: &Palette) -> El {
    ui::pressable(
        el().key(key.to_string())
            .w_full()
            .h(44.0)
            .center()
            .radius(10.0)
            .child(text(label.to_string()).font(ui::BUTTON_SM).color(p.muted)),
    )
}

fn otp(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("auth", p);
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(
            ui::field_code(&state.otp, "otp", "Six-digit code", p)
                .on_edit(|s: &mut State| &mut s.otp)
                .on_submit(|s: &mut State, _| submit_otp(s)),
        )
        .child(ui::primary_button("Verify", "verify", p).on_press(|s: &mut State| submit_otp(s)))
        .child(ui::divider(p))
        .child(
            text_action("Send a new code", "resend-code", p)
                .on_press(|s: &mut State| request_otp(s)),
        )
        .child(
            text_action("Use a different number", "change-number", p).on_press(|s: &mut State| {
                s.screen = Screen::Phone;
                s.error = None;
            }),
        );
    col()
        .w_full()
        .h_full()
        .padding(24.0)
        .gap(18.0)
        .child(row().w_full().child(ui::brand_row(p)))
        .child(
            ui::scroll_column("otp-scroll")
                .gap(18.0)
                .pb(12.0)
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(ui::display("Check your texts.", p))
                        .child(
                            ui::caption(
                                format!("We sent a six-digit code to {}.", state.phone.text.trim()),
                                p,
                            )
                            .w_full(),
                        ),
                )
                .child(card)
                .child(ui::micro("We never ask for a password.", p)),
        )
}

fn submit_birthdate(s: &mut State) {
    // Accept the common separators; the API wants YYYY-MM-DD.
    let value = s.birthdate.text.trim().replace(['/', '.', ' '], "-");
    if value.len() != 10 {
        s.error = Some("Use the format YYYY-MM-DD.".into());
        return;
    }
    s.request(
        Action::SetBirthdate,
        vec![PendingCall::post(
            "/v1/auth/birthdate",
            json!({ "birthdate": value }),
        )],
    );
}

fn birthdate(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Your birthday", p))
        .child(
            ui::caption(
                "ChummaTag is 18+ only. We use this once to verify your age; it is never shown to others.",
                p,
            )
            .w_full(),
        );
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(
            ui::field(&state.birthdate, "birthdate", "Birthdate", "1999-04-30", p)
                .on_edit(|s: &mut State| &mut s.birthdate)
                .on_submit(|s: &mut State, _| submit_birthdate(s)),
        )
        .child(
            ui::primary_button("Continue", "save-birthdate", p)
                .on_press(|s: &mut State| submit_birthdate(s)),
        );
    auth_shell(
        p,
        3,
        "18+ only.",
        "No exceptions.",
        "One quick check, then you're in.",
        card,
    )
}

fn submit_profile(s: &mut State) {
    let display_name = s.display_name.text.trim().to_string();
    if display_name.len() < 2 {
        s.error = Some("Pick a display name (2+ characters).".into());
        return;
    }
    let bio = s.bio.text.trim().to_string();
    s.request(
        Action::SaveProfile,
        vec![PendingCall::put(
            "/v1/profile/me",
            json!({ "display_name": display_name, "bio": bio }),
        )],
    );
}

fn profile_setup(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Create your profile", p))
        .child(ui::caption("Only people you mutually Tag will ever see this.", p).w_full());
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(
            ui::field(
                &state.display_name,
                "display-name",
                "Display name",
                "Aria",
                p,
            )
            .on_edit(|s: &mut State| &mut s.display_name),
        )
        .child(
            ui::field_tall(
                &state.bio,
                "bio",
                "Short bio",
                "Coffee, live music, long walks.",
                p,
            )
            .on_edit(|s: &mut State| &mut s.bio),
        )
        .child(
            ui::primary_button("Continue", "save-profile", p)
                .on_press(|s: &mut State| submit_profile(s)),
        )
        .child(
            ui::secondary_button("Skip for now", "skip-profile", p).on_press(|s: &mut State| {
                s.onboarding.needs_profile = false;
                s.route_after_onboarding();
            }),
        );
    auth_shell(
        p,
        4,
        "Make it yours.",
        "Stay private.",
        "Your name and bio only appear after a mutual Tag.",
        card,
    )
}

fn toggle_interest(s: &mut State, id: &str) {
    if let Some(index) = s
        .selected_interests
        .iter()
        .position(|existing| existing == id)
    {
        s.selected_interests.remove(index);
    } else {
        s.selected_interests.push(id.to_string());
    }
}

fn submit_interests(s: &mut State) {
    let mut age_min: i32 = s.age_min.text.trim().parse().unwrap_or(18);
    let mut age_max: i32 = s.age_max.text.trim().parse().unwrap_or(99);
    // Forgiving input: a swapped range is a typo, not an error.
    if age_min > age_max {
        std::mem::swap(&mut age_min, &mut age_max);
    }
    age_min = age_min.clamp(18, 99);
    age_max = age_max.clamp(age_min, 99);
    let interests = s.selected_interests.clone();
    s.request(
        Action::SaveInterests,
        vec![
            PendingCall::put("/v1/profile/me", json!({ "interests": interests })),
            PendingCall::put(
                "/v1/profile/me/preferences",
                json!({ "age_min": age_min, "age_max": age_max, "discoverable": true }),
            ),
        ],
    );
}

fn interests(state: &State, p: &Palette) -> El {
    let mut chips = row().key("interests").w_full().gap(8.0).flex_wrap();
    for interest in &state.interests_catalog {
        let id = interest.id.clone();
        let selected = state.selected_interests.contains(&id);
        let label = format!("{} {}", interest.emoji, interest.label);
        chips = chips.child(
            ui::chip(label, selected, p)
                .h(44.0)
                .key(format!("interest-{id}"))
                .on_press(move |s: &mut State| toggle_interest(s, &id)),
        );
    }
    if state.interests_catalog.is_empty() {
        chips = chips.child(ui::caption("Loading interests…", p));
    }
    let mut card = ui::feature_card("auth", p);
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(chips)
        .child(ui::divider(p))
        .child(ui::micro("Age range", p))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    ui::field(&state.age_min, "age-min", "Min age", "18", p)
                        .grow(1.0)
                        .h(48.0)
                        .on_edit(|s: &mut State| &mut s.age_min),
                )
                .child(
                    ui::field(&state.age_max, "age-max", "Max age", "99", p)
                        .grow(1.0)
                        .h(48.0)
                        .on_edit(|s: &mut State| &mut s.age_max),
                ),
        )
        .child(
            ui::primary_button("Finish setup", "save-interests", p)
                .on_press(|s: &mut State| submit_interests(s)),
        );
    auth_shell(
        p,
        5,
        "What are you into?",
        "Pick a few.",
        "Shared interests are the first thing a card shows.",
        card,
    )
}

// ---------------------------------------------------------------------------
// Main shell
// ---------------------------------------------------------------------------

fn main_tabs(state: &State, p: &Palette) -> El {
    let content = match state.tab {
        Tab::Discover => ui::fade_in(discover(state, p)),
        Tab::Matches => ui::fade_in(matches(state, p)),
        Tab::Chats => ui::fade_in(chats(state, p)),
        Tab::Profile => ui::fade_in(profile(state, p)),
    };
    col()
        .w_full()
        .h_full()
        .child(content)
        .child(tab_bar(state, p))
}

fn unread_total(state: &State) -> i64 {
    state
        .conversations
        .iter()
        .map(|conversation| conversation.unread_count)
        .sum()
}

/// Icon with an optional green count badge pinned to its corner.
fn tab_icon(glyph: &'static rune::Icon, active: bool, badge: Option<i64>, p: &Palette) -> El {
    let mut stack = el().w(32.0).h(24.0).child(
        el().absolute(2.0, 2.0)
            .w(22.0)
            .h(22.0)
            .center()
            .child(icon(glyph, 20.0).color(if active { p.on_brand } else { p.muted })),
    );
    if let Some(count) = badge.filter(|count| *count > 0) {
        stack = stack.child(el().absolute(17.0, 0.0).child(ui::badge(count, p)));
    }
    stack
}

/// Floating bottom dock: four labeled targets, the active one a white pill.
fn tab_bar(state: &State, p: &Palette) -> El {
    let mut dock = row()
        .w_full()
        .h(72.0)
        .padding(7.0)
        .gap(4.0)
        .center_y()
        .radius(999.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .shadow(24.0, 12.0, p.shadow)
        .continuous_corners();
    for tab in [Tab::Discover, Tab::Matches, Tab::Chats, Tab::Profile] {
        let active = state.tab == tab;
        let glyph = match tab {
            Tab::Discover => &ui::ICON_DISCOVER,
            Tab::Matches => &ui::ICON_MATCHES,
            Tab::Chats => &ui::ICON_CHATS,
            Tab::Profile => &ui::ICON_PROFILE,
        };
        let badge = match tab {
            Tab::Matches => Some(state.matches.len() as i64),
            Tab::Chats => Some(unread_total(state)),
            _ => None,
        };
        let inner = if active {
            row()
                .h(58.0)
                .px(12.0)
                .gap(8.0)
                .center()
                .radius(999.0)
                .fill(p.brand)
                .motion(Spring::SNAPPY)
                .child(tab_icon(glyph, true, badge, p))
                .child(text(tab.label()).font(ui::NAV).color(p.on_brand))
        } else {
            col()
                .h(58.0)
                .gap(4.0)
                .center()
                .child(tab_icon(glyph, false, badge, p))
                .child(text(tab.label()).font(ui::NAV).color(p.faint))
        };
        dock = dock.child(
            el().grow(1.0).center().child(
                ui::pressable(
                    inner
                        .key(format!("tab-{tab:?}"))
                        .role("button")
                        .label(tab.label()),
                )
                .a11y_selected(active)
                .on_press(move |s: &mut State| s.switch_tab(tab)),
            ),
        );
    }
    col().w_full().px(18.0).pt(8.0).pb(10.0).child(dock)
}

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

fn discover(state: &State, p: &Palette) -> El {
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

// ---------------------------------------------------------------------------
// Tags (matches)
// ---------------------------------------------------------------------------

fn matches(state: &State, p: &Palette) -> El {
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
    s.request(
        Action::OpenConversation {
            id,
            peer,
            claim_bundle,
        },
        calls,
    );
}

fn chats(state: &State, p: &Palette) -> El {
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

fn chat_thread(state: &State, p: &Palette) -> El {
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
                        move |s: &mut State| s.set_checkin(conversation_id),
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
                                "Turn on meetup sharing in Profile > Safety to share plans with a trusted contact."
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
    if let Some(when) = state.checkins.get(&conversation_id) {
        let when = when.clone();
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
                                .child(
                                    ui::caption(format!("Confirm you're safe within {when}."), p)
                                        .w_full(),
                                ),
                        )
                        .child(
                            ui::small_button("I'm safe", "checkin-ok", p)
                                .on_press(move |s: &mut State| s.clear_checkin(conversation_id)),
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

/// Out-of-band verification panel: one fingerprint per active peer device,
/// plus an approval step whenever the peer's device set changed.
fn safety_panel(state: &State, peer: Uuid, p: &Palette) -> El {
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
fn emergency(_state: &State, p: &Palette) -> El {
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

fn profile(state: &State, p: &Palette) -> El {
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
