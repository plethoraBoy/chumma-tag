//! Every screen of the app, rendered from [`State`].

use rune::{
    col, el, icon, row, text, Color, Cx, El, FileDialogOptions, LoopSpec, ScrollSpec, Spring,
    SurfaceFit, TextEdit, Tx,
};
use serde_json::json;
use uuid::Uuid;

use crate::api::PendingCall;
use crate::state::{Action, Screen, State, Tab};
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
    let content = match state.screen {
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

fn notices(state: &State, p: &Palette) -> Option<El> {
    if let Some(error) = &state.error {
        Some(ui::banner(error, true, p))
    } else if let Some(flash) = &state.flash {
        Some(ui::banner(flash, false, p))
    } else {
        None
    }
}

fn server_field(state: &State, p: &Palette) -> El {
    ui::field(
        &state.base_url,
        "base-url",
        "API server",
        "http://127.0.0.1:8080",
        p,
    )
    .h(48.0)
    .on_edit(|s: &mut State| &mut s.base_url)
}

/// Onboarding shell: brand row, step progress, a two-line hero and the form.
fn auth_shell(
    p: &Palette,
    step: usize,
    line: &str,
    accent: &str,
    sub: &str,
    content: El,
) -> El {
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
                        .child(text(accent).font(ui::DISPLAY).color(p.brand).wrap().w_full())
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

fn submit_phone(s: &mut State) {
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
            row().w_full().gap(8.0).center_y()
                .padding(6.0)
                .radius(999.0)
                .fill(p.brand.alpha(0.18))
                .border(1.0, p.border_strong)
                .child(
                    ui::field(&state.phone, "phone", "Phone number", "+1 555 010 9999", p)
                        .grow(1.0)
                        .h(52.0)
                        .radius(999.0)
                        .on_edit(|s: &mut State| &mut s.phone)
                        .on_submit(|s: &mut State, _| submit_phone(s)),
                )
                .child(
                    ui::pressable(
                        el().key("send-code").label("Send code").w(52.0).h(52.0).center().radius(999.0)
                            .fill(p.brand)
                            .child(icon(&ui::ICON_CHATS, 20.0).color(p.on_brand)),
                    )
                    .on_press(|s: &mut State| submit_phone(s)),
                ),
        );
    if cfg!(debug_assertions) {
        bottom = bottom
            .child(ui::micro("Developer connection", p))
            .child(server_field(state, p));
    }
    col().w_full().h_full()
        .padding(24.0)
        .gap(16.0)
        .child(
            col().w_full().grow(1.0).center().gap(14.0)
                .child(
                    el().w(96.0).h(96.0).radius(48.0).fill(p.brand)
                        .shadow(20.0, 60.0, p.brand.alpha(0.45))
                        .center()
                        .child(text("C").font(ui::DISPLAY).color(p.on_brand)),
                )
                .child(
                    row().w_full().justify_center()
                        .child(text("Meet people nearby.").font(ui::DISPLAY).color(p.text)),
                )
                .child(
                    row().w_full().justify_center()
                        .child(text("Anonymous until you both Tag.").font(ui::DISPLAY).color(p.brand)),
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
fn otp(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Enter your code", p))
        .child(
            ui::caption(
                format!(
                    "Sent to {}. Local development prints it in the server log.",
                    state.phone.text.trim()
                ),
                p,
            )
            .w_full(),
        );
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
        .child(
            ui::secondary_button("Use a different number", "change-number", p).on_press(
                |s: &mut State| {
                    s.screen = Screen::Phone;
                    s.error = None;
                },
            ),
        );
    auth_shell(
        p,
        2,
        "Check your texts.",
        "One code. That's it.",
        "We never ask for a password.",
        card,
    )
}

fn submit_birthdate(s: &mut State) {
    // Accept the common separators; the API wants YYYY-MM-DD.
    let value = s
        .birthdate
        .text
        .trim()
        .replace(['/', '.', ' '], "-");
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
            ui::field(&state.display_name, "display-name", "Display name", "Aria", p)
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
                .key(format!("interest-{id}"))
                .on_press(move |s: &mut State| toggle_interest(s, &id)),
        );
    }
    if state.interests_catalog.is_empty() {
        chips = chips.child(ui::caption("Loading interests…", p));
    }
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("What are you into?", p))
        .child(ui::caption("Shared interests are what cards show before a match.", p).w_full());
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
        .child(app_header(state, p))
        .child(content)
        .child(tab_bar(state, p))
}

fn app_header(state: &State, p: &Palette) -> El {
    let name = state
        .me()
        .and_then(|session| session.user.display_name.clone())
        .unwrap_or_else(|| "ChummaTag".to_string());
    row()
        .w_full()
        .px(18.0)
        .pt(14.0)
        .pb(10.0)
        .gap(12.0)
        .center_y()
        .child(ui::avatar(&name, 44.0, p))
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(ui::eyebrow("YOUR CHUMMATAG", p))
                .child(
                    text(name.clone())
                        .font(ui::HEADING)
                        .color(p.text)
                        .truncate(),
                ),
        )
        .child(if state.busy {
            ui::outline_pill("Syncing", p)
        } else if state.device_pending {
            ui::outline_pill("Device review", p)
        } else {
            el()
        })
}

/// Floating bottom dock: icon-only tabs, the active one a filled circle.
fn tab_bar(state: &State, p: &Palette) -> El {
    let mut dock = row()
        .w_full()
        .h(82.0)
        .padding(9.0)
        .gap(2.0)
        .center_y()
        .radius(26.0)
        .fill(p.surface_alt)
        .border(1.0, p.border)
        .shadow(14.0, 34.0, p.shadow)
        .continuous_corners()
        .justify_between();
    for tab in [Tab::Discover, Tab::Matches, Tab::Chats, Tab::Profile] {
        let active = state.tab == tab;
        let glyph = match tab {
            Tab::Discover => &ui::ICON_DISCOVER,
            Tab::Matches => &ui::ICON_MATCHES,
            Tab::Chats => &ui::ICON_CHATS,
            Tab::Profile => &ui::ICON_PROFILE,
        };
        dock = dock.child(
            col()
                .w_full()
                .gap(4.0)
                .center()
                .child(ui::pressable(
                    el()
                        .key(format!("tab-{}", tab.label()))
                        .w(46.0)
                        .h(42.0)
                        .center()
                        .radius(15.0)
                        .fill(if active { p.brand } else { Color::TRANSPARENT })
                        .border(
                            1.0,
                            if active {
                                p.on_brand.alpha(0.18)
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .motion(Spring::SNAPPY)
                        .role("button")
                        .label(tab.label())
                        .child(
                            icon(glyph, 19.0)
                                .color(if active { p.on_brand } else { p.muted }),
                        )
                        .on_press(move |s: &mut State| s.switch_tab(tab)),
                ))
                .child(
                    text(tab.label())
                        .font(ui::NAV)
                        .color(if active { p.text } else { p.faint }),
                ),
        );
    }
    col().w_full().px(18.0).pt(6.0).pb(12.0).child(dock)
}

// ---------------------------------------------------------------------------
// Discover
// ---------------------------------------------------------------------------

/// Concentric radar rings: you in the middle, one nearby profile at a time.
fn radar(p: &Palette) -> El {
    el().w(172.0)
        .h(172.0)
        .radius(86.0)
        .border(1.0, p.border)
        .center()
        .child(
            el().w(122.0)
                .h(122.0)
                .radius(61.0)
                .border(1.0, p.border_strong)
                .center()
                .child(
                    el().w(82.0)
                        .h(82.0)
                        .radius(41.0)
                        .shadow(10.0, 26.0, p.shadow)
                        .center()
                        .child(ui::avatar("You", 82.0, p)),
                ),
        )
        // One nearby profile only: the next person you cross paths with.
        .child(
            el().absolute(126.0, 16.0)
                .w(48.0)
                .h(48.0)
                .radius(24.0)
                .border(3.0, p.surface)
                .center()
                .child(ui::avatar("?", 42.0, p)),
        )
        .child(
            el().absolute(0.0, 0.0)
                .w(172.0)
                .h(172.0)
                .radius(86.0)
                .looping(LoopSpec::rotation(6.0))
                .child(
                    el().absolute(150.0, 82.0)
                        .w(6.0)
                        .h(6.0)
                        .radius(3.0)
                        .fill(p.butter),
                ),
        )
        .child(
            el().absolute(26.0, 100.0)
                .w(9.0)
                .h(9.0)
                .radius(4.5)
                .fill(p.butter),
        )
}

fn discover(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("discover")
        .px(18.0)
        .pt(6.0)
        .pb(12.0)
        .gap(16.0);
    column = column.child(
        row()
            .w_full()
            .justify_between()
            .items_end()
            .child(
                col()
                    .gap(4.0)
                    .grow(1.0)
                    .child(ui::eyebrow("CROSS PATHS, NOT PROFILES", p))
                    .child(ui::title("Discover", p)),
            )
            .child(if state.discovering {
                ui::pill("Live", p)
            } else {
                ui::outline_pill("Off", p)
            }),
    );
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    if !state.discovering {
        return column
            .child(
                ui::feature_card("consent", p)
                    .child(
                        row()
                            .w_full()
                            .justify_center()
                            .pt(6.0)
                            .pb(4.0)
                            .child(radar(p)),
                    )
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
                            .on_press(|s: &mut State| {
                                s.request(
                                    Action::StartSession,
                                    vec![PendingCall::post("/v1/discovery/sessions", json!({}))],
                                );
                            }),
                    ),
            )
            .child(
                ui::small_button("Refresh cards", "refresh-cards", p).self_start().on_press(
                    |s: &mut State| {
                        s.request(
                            Action::LoadCards,
                            vec![PendingCall::get("/v1/discovery/cards")],
                        );
                    },
                ),
            );
    }

    column = column.child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(10.0)
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(ui::dot(p.mint))
                    .child(
                        col()
                            .gap(1.0)
                            .child(
                                text("Discovering nearby")
                                    .font(ui::BODY_STRONG)
                                    .color(p.text),
                            )
                            .child(ui::micro("Only while this screen is open", p)),
                    ),
            )
            .child(
                ui::small_danger("Stop", "stop-session", p).on_press(|s: &mut State| {
                    s.request(
                        Action::StopSession,
                        vec![PendingCall::post("/v1/discovery/sessions/stop", json!({}))],
                    );
                }),
            ),
    );

    match state.cards.first() {
        Some(card) => {
            let card_id = card.card_id;
            let pair_id = card.pair_id;
            let short_id = card_id.to_string()[..8].to_string();
            let mut shared = row().w_full().gap(6.0).flex_wrap();
            for interest in &card.shared_interests {
                shared = shared.child(ui::chip(interest.clone(), false, p));
            }
            if card.shared_interests.is_empty() {
                shared = shared.child(ui::caption("No shared interests listed.", p));
            }
            column = column.child(
                ui::feature_card("encounter", p)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .child(ui::pill("Anonymous", p))
                            .child(ui::micro(format!("Card {short_id}"), p)),
                    )
                    .child(
                        row().w_full().justify_center().pt(4.0).pb(2.0).child(
                            el().w(112.0)
                                .h(112.0)
                                .radius(56.0)
                                .fill(p.peach)
                                .shadow(10.0, 30.0, p.shadow)
                                .center()
                                .child(text("?").font(ui::DISPLAY).color(p.on_pastel)),
                        ),
                    )
                    .child(ui::heading("Someone crossed your path", p))
                    .child(ui::caption("Anonymous until you both Tag.", p).w_full())
                    .child(shared)
                    .child(ui::divider(p))
                    .child(
                        row()
                            .w_full()
                            .gap(10.0)
                            .child(
                                ui::secondary_button("Skip", "skip", p)
                                    .grow(1.0)
                                    .on_press(move |s: &mut State| {
                                        s.request(
                                            Action::Decide {
                                                pair_id,
                                                tag: false,
                                            },
                                            vec![PendingCall::post(
                                                format!("/v1/matching/pairs/{pair_id}/decision"),
                                                json!({ "decision": "skip" }),
                                            )],
                                        );
                                    }),
                            )
                            .child(
                                ui::primary_button("Tag", "tag", p)
                                    .grow(1.0)
                                    .on_press(move |s: &mut State| {
                                        s.request(
                                            Action::Decide { pair_id, tag: true },
                                            vec![PendingCall::post(
                                                format!("/v1/matching/pairs/{pair_id}/decision"),
                                                json!({ "decision": "tag" }),
                                            )],
                                        );
                                    }),
                            ),
                    ),
            );
        }
        None => {
            column = column.child(if state.discovering {
                ui::feature_card("searching", p)
                    .child(
                        row()
                            .w_full()
                            .justify_center()
                            .pt(6.0)
                            .pb(4.0)
                            .child(radar(p)),
                    )
                    .child(ui::heading("Searching nearby…", p))
                    .child(
                        ui::caption(
                            "Keep the app open. Cards appear when you and someone else cross paths.",
                            p,
                        )
                        .w_full(),
                    )
            } else if state.busy {
                ui::loading_state("Looking around…", "Nearby cards appear here.", p)
            } else {
                ui::empty_state(
                    "No cards right now",
                    "Keep your phone nearby: cards appear when you and someone else see each other.",
                    p,
                )
            });
        }
    }
    column
}

// ---------------------------------------------------------------------------
// Matches
// ---------------------------------------------------------------------------

fn matches(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("matches")
        .px(18.0)
        .pt(6.0)
        .pb(12.0)
        .gap(14.0);
    column = column.child(
        row()
            .w_full()
            .justify_between()
            .items_end()
            .child(
                col()
                    .gap(4.0)
                    .grow(1.0)
                    .child(ui::eyebrow("MUTUAL CONNECTIONS", p))
                    .child(ui::title("Matches", p)),
            )
            .child(if state.matches.is_empty() {
                ui::outline_pill("None yet", p)
            } else {
                ui::pill(format!("{}", state.matches.len()), p)
            }),
    );
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    let mut list = col().key("match-list").w_full().gap(12.0);
    for m in &state.matches {
        let match_id = m.id;
        let peer_id = m.peer.user_id;
        let conversation_id = state
            .conversations
            .iter()
            .find(|conversation| conversation.peer.user_id == peer_id)
            .map(|conversation| conversation.id);
        let mut card = ui::card(&format!("match-{match_id}"), p).child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(ui::avatar(&m.peer.display_name, 46.0, p))
                .child(
                    col()
                        .grow(1.0)
                        .gap(2.0)
                        .child(
                            text(m.peer.display_name.clone())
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
        card = card
            .child(ui::divider(p))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        ui::secondary_button("Say hi", &format!("chat-{match_id}"), p)
                            .grow(1.0)
                            .on_press(move |s: &mut State| {
                                s.tab = Tab::Chats;
                                if let Some(conversation_id) = conversation_id {
                                    open_conversation(s, conversation_id);
                                } else {
                                    s.request(
                                        Action::LoadConversations,
                                        vec![PendingCall::get("/v1/chat/conversations")],
                                    );
                                }
                            }),
                    )
                    .child(
                        ui::danger_button("Unmatch", &format!("unmatch-{match_id}"), p)
                            .on_press(move |s: &mut State| {
                                s.request(
                                    Action::Unmatch { match_id, peer_id },
                                    vec![PendingCall::post(
                                        format!("/v1/matching/matches/{match_id}/unmatch"),
                                        json!({ "reason": "user_unmatched" }),
                                    )],
                                );
                            }),
                    ),
            );
        list = list.child(card);
    }
    if state.matches.is_empty() {
        list = list.child(if state.busy {
            ui::loading_state("Checking for matches…", "Mutual Tags land here.", p)
        } else {
            ui::empty_state(
                "No matches yet",
                "When you and someone you crossed paths with both Tag, you match here.",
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
    calls.push(PendingCall::get(format!("/v1/chat/transparency/users/{peer}")));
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
        .px(18.0)
        .pt(6.0)
        .pb(12.0)
        .gap(14.0);
    column = column.child(
        row()
            .w_full()
            .justify_between()
            .items_end()
            .child(
                col()
                    .gap(4.0)
                    .grow(1.0)
                    .child(ui::eyebrow("CONVERSATIONS", p))
                    .child(ui::title("Chats", p)),
            )
            .child(if state.conversations.is_empty() {
                ui::outline_pill("Quiet", p)
            } else {
                ui::pill(format!("{}", state.conversations.len()), p)
            }),
    );
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    let mut list = col().key("conversation-list").w_full().gap(10.0);
    for conversation in &state.conversations {
        let id = conversation.id;
        let raw_preview = conversation
            .last_message
            .as_ref()
            .map(|m| {
                if m.ciphertext.is_some() && m.body.is_empty() {
                    "Encrypted message".to_string()
                } else {
                    m.body.clone()
                }
            })
            .unwrap_or_else(|| "Say hi first.".to_string());
        let preview = if raw_preview.chars().count() > 90 {
            format!("{}…", raw_preview.chars().take(90).collect::<String>())
        } else {
            raw_preview
        };
        let mut title_row = row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(8.0)
            .child(
                text(conversation.peer.display_name.clone())
                    .font(ui::BODY_STRONG)
                    .color(p.text)
                    .truncate()
                    .grow(1.0),
            );
        if conversation.unread_count > 0 {
            title_row = title_row.child(ui::pill(format!("{} new", conversation.unread_count), p));
        }
        list = list.child(ui::pressable(
            ui::card(&format!("conversation-{id}"), p)
                .padding(14.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(ui::avatar(&conversation.peer.display_name, 46.0, p))
                        .child(
                            col()
                                .grow(1.0)
                                .gap(3.0)
                                .child(title_row)
                                .child(
                                    text(preview)
                                        .font(ui::CAPTION)
                                        .color(p.muted)
                                        .truncate()
                                        .w_full(),
                                ),
                        ),
                )
                .on_press(move |s: &mut State| open_conversation(s, id)),
        ));
    }
    if state.conversations.is_empty() {
        list = list.child(if state.busy {
            ui::loading_state("Loading chats…", "Conversations appear after a mutual Tag.", p)
        } else {
            ui::empty_state(
                "No conversations yet",
                "Chats open automatically when you have a mutual Tag.",
                p,
            )
        });
    }
    column.child(list)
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
            meta = meta.child(
                text("Not encrypted").font(ui::MICRO).color(if mine {
                    p.on_brand.alpha(0.86)
                } else {
                    p.coral
                }),
            );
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
            .border(
                1.0,
                if mine {
                    Color::TRANSPARENT
                } else {
                    p.border
                },
            )
            .child(content)
            .child(meta);
        let line = if mine {
            row().w_full().justify_end()
        } else {
            row().w_full().justify_start()
        };
        messages = messages.child(
            ui::fade_in(line.key(format!("message-{}", message.id))).child(bubble),
        );
    }
    if state.messages.is_empty() {
        messages = messages.child(ui::empty_state("No messages yet", "Break the ice.", p));
    }

    let mut header = col()
        .w_full()
        .px(14.0)
        .pt(10.0)
        .pb(8.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    ui::small_button("Back", "chat-back", p).on_press(|s: &mut State| {
                        s.open_conversation = None;
                        s.messages.clear();
                        s.show_safety = false;
                        s.request(
                            Action::LoadConversations,
                            vec![PendingCall::get("/v1/chat/conversations")],
                        );
                    }),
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
        header = header.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    ui::secondary_button("Safety numbers", "chat-verify", p)
                        .grow(1.0)
                        .h(42.0)
                        .on_press(|s: &mut State| s.show_safety = !s.show_safety),
                )
                .child(
                    ui::danger_button("Block", "chat-block", p)
                        .h(42.0)
                        .on_press(move |s: &mut State| {
                            s.request(
                                Action::LoadConversations,
                                vec![
                                    PendingCall::post(
                                        "/v1/safety/blocks",
                                        json!({ "user_id": peer_id }),
                                    ),
                                    PendingCall::get("/v1/chat/conversations"),
                                ],
                            );
                            s.open_conversation = None;
                            s.messages.clear();
                            s.show_safety = false;
                            s.flash = Some("Blocked. You won't see each other again.".into());
                        }),
                ),
        );
    }

    let mut thread = col().w_full().h_full();
    thread = thread.child(header);
    if let Some(notice) = notices(state, p) {
        thread = thread.child(notice);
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
                .gap(6.0)
                .center_y()
                .radius(28.0)
                .fill(p.surface)
                .border(1.0, p.border)
                .shadow(10.0, 26.0, p.shadow)
                .child(ui::pressable(
                    el().key("attach")
                        .w(44.0)
                        .h(44.0)
                        .center()
                        .radius(22.0)
                        .fill(p.input)
                        .border(1.0, p.border)
                        .child(text("+").font(ui::HEADING).color(p.text))
                        .on_press(move |_s: &mut State, tx: &mut Tx| {
                            let options = FileDialogOptions::new().filter(
                                "Images",
                                &["image/*", "png", "jpg", "jpeg", "webp"],
                            );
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
                ))
                .child(
                    ui::field(&state.message, "message", "", "Message…", p)
                        .grow(1.0)
                        .h(44.0)
                        .padding(11.0)
                        .radius(22.0)
                        .on_edit(|s: &mut State| &mut s.message)
                        .on_submit(move |s: &mut State, _| send_message(s, conversation_id)),
                )
                .child(
                    ui::primary_button("Send", "send", p)
                        .w(72.0)
                        .h(42.0)
                        .radius(21.0)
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
                        .child(ui::micro(format!("Device {short}…"), p))
                        .child(if verified {
                            ui::pill("Verified", p)
                        } else {
                            ui::outline_pill("Unverified", p)
                        }),
                )
                .child(
                    text(number)
                        .font(ui::NUMERIC)
                        .color(p.text)
                        .wrap()
                        .w_full(),
                )
                .child(
                    ui::small_button(
                        if verified { "Verified ✓" } else { "Verify" },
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

fn stat_tile(label: &str, value: usize, p: &Palette) -> El {
    col()
        .grow(1.0)
        .padding(12.0)
        .radius(18.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .gap(2.0)
        .child(text(value.to_string()).font(ui::HEADING).color(p.text))
        .child(ui::micro(label, p))
}

fn profile(state: &State, p: &Palette) -> El {
    let mut column = ui::scroll_column("profile")
        .px(18.0)
        .pt(6.0)
        .pb(12.0)
        .gap(16.0);
    let status = if state
        .safety
        .as_ref()
        .map(|safety| safety.paused_matching)
        .unwrap_or(false)
    {
        ui::outline_pill("Paused", p)
    } else {
        ui::pill("Active", p)
    };
    column = column.child(
        row()
            .w_full()
            .justify_between()
            .items_end()
            .child(
                col()
                    .gap(4.0)
                    .grow(1.0)
                    .child(ui::eyebrow("YOUR ACCOUNT & PRIVACY", p))
                    .child(ui::title("Profile", p)),
            )
            .child(status),
    );
    if let Some(notice) = notices(state, p) {
        column = column.child(notice);
    }

    let me = state.me();
    let name = me
        .map(|session| {
            session
                .user
                .display_name
                .clone()
                .unwrap_or_else(|| "You".to_string())
        })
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
    let mut me_card = ui::feature_card("me", p).child(
        row()
            .w_full()
            .gap(14.0)
            .center_y()
            .child(ui::avatar(&name, 62.0, p))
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
    column = column
        .child(me_card)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(stat_tile("Matches", state.matches.len(), p))
                .child(stat_tile("Chats", state.conversations.len(), p))
                .child(stat_tile("Blocked", state.blocked.len(), p)),
        );

    // Appearance: light and dark, following the system until picked here.
    let dark = p.dark;
    column = column.child(
        ui::card("appearance", p)
            .child(ui::section_title("Appearance", p))
            .child(
                ui::switch_row("Dark mode", dark, "theme-dark", p).on_press(
                    move |s: &mut State| {
                        s.dark_override = Some(!dark);
                    },
                ),
            )
            .child(ui::caption(
                if state.dark_override.is_some() {
                    "Picked here; the system setting is ignored until launch."
                } else {
                    "Following your system setting."
                },
                p,
            )),
    );

    // Devices of this account: approve a new device before it can chat.
    let mut devices = ui::card("devices", p)
        .child(ui::section_title("Devices", p))
        .child(
            ui::caption(
                "A new device must be approved by an existing device before it can send or receive messages.",
                p,
            )
            .w_full(),
        );
    if state.device_pending {
        devices = devices.child(ui::banner(
            "This device is waiting for approval. Open ChummaTag on an approved device of your account.",
            true,
            p,
        ));
    }
    let this_device = state.device_id;
    let this_approved = state
        .my_devices
        .iter()
        .any(|device| Some(device.device_id) == this_device && device.approved_at.is_some());
    if state.my_devices.is_empty() {
        devices = devices.child(ui::caption("No devices loaded yet.", p));
    }
    for device in &state.my_devices {
        let device_id = device.device_id;
        let short = device_id.to_string()[..8].to_string();
        let is_this = Some(device_id) == this_device;
        let status = if device.revoked_at.is_some() {
            ui::outline_pill("Revoked", p)
        } else if device.approved_at.is_some() {
            ui::pill("Approved", p)
        } else {
            ui::outline_pill("Waiting", p)
        };
        let mut entry = col()
            .key(format!("device-{device_id}"))
            .w_full()
            .gap(8.0)
            .padding(12.0)
            .radius(16.0)
            .fill(p.input)
            .border(1.0, p.border)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .gap(8.0)
                    .child(
                        col()
                            .grow(1.0)
                            .gap(1.0)
                            .child(
                                text(format!("Device {short}…"))
                                    .font(ui::BODY_STRONG)
                                    .color(p.text),
                            )
                            .child(ui::micro(
                                if is_this {
                                    "This device"
                                } else {
                                    "Another device"
                                },
                                p,
                            )),
                    )
                    .child(status),
            );
        if !is_this
            && device.approved_at.is_none()
            && device.revoked_at.is_none()
            && this_approved
        {
            entry = entry.child(
                ui::small_button("Approve this device", &format!("approve-{device_id}"), p)
                    .on_press(move |s: &mut State| s.approve_device(device_id)),
            );
        }
        devices = devices.child(entry);
    }
    devices = devices
        .child(ui::divider(p))
        .child(ui::micro("Approval PIN", p))
        .child(
            ui::caption(
                "A PIN lets you approve a new device when none of your approved devices is available. Set or change it from an approved device.",
                p,
            )
            .w_full(),
        )
        .child(
            ui::field(&state.pin_new, "approval-pin", "", "6-12 digits", p)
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
        );
    if state.device_pending {
        devices = devices
            .child(ui::divider(p))
            .child(ui::micro("Approve this device", p))
            .child(
                ui::field(&state.pin_approve, "pending-pin", "", "Your approval PIN", p)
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
            );
    }
    column = column.child(devices);

    // Safety settings.
    let mut safety = ui::card("safety", p).child(ui::section_title("Safety", p));
    if let Some(settings) = &state.safety {
        safety = safety
            .child(
                ui::switch_row(
                    "Pause matching",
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
            .child(ui::divider(p))
            .child(
                ui::switch_row(
                    "Only show people with shared interests",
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
        safety = safety.child(ui::caption("Not loaded.", p));
    }
    column = column.child(safety);

    // Encryption backup: export or restore the E2EE device identity.
    column = column.child(
        ui::feature_card("encryption-backup", p)
            .child(ui::section_title("Encryption backup", p))
            .child(
                ui::caption(
                    "Save this device's messaging identity in a passphrase-protected file, or restore one. The file alone is useless without the passphrase, but together they can read your messages: keep both secret.",
                    p,
                )
                .w_full(),
            )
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
    );

    // Notification preferences.
    let mut notifications =
        ui::card("notifications", p).child(ui::section_title("Notifications", p));
    if let Some(prefs) = &state.notification_prefs {
        let rows = [
            ("Matches", prefs.matches, "notif-matches", "matches"),
            ("Messages", prefs.messages, "notif-messages", "messages"),
            ("Safety", prefs.safety, "notif-safety", "safety"),
            ("Social", prefs.social, "notif-social", "social"),
        ];
        for (index, (label, value, key, field)) in rows.into_iter().enumerate() {
            if index > 0 {
                notifications = notifications.child(ui::divider(p));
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
        notifications = notifications.child(ui::caption("Not loaded.", p));
    }
    column = column.child(notifications);

    // Active restrictions.
    if !state.restrictions.is_empty() {
        let mut restrictions =
            ui::card("restrictions", p).child(ui::section_title("Restrictions", p));
        for restriction in &state.restrictions {
            restrictions = restrictions.child(ui::caption(
                format!(
                    "{}: {}",
                    restriction.action.replace('_', " "),
                    restriction.reason
                ),
                p,
            ));
        }
        column = column.child(restrictions);
    }

    // Blocked users.
    let mut blocked = ui::card("blocked", p).child(ui::section_title("Blocked", p));
    if state.blocked.is_empty() {
        blocked = blocked.child(ui::caption("You haven't blocked anyone.", p));
    }
    for user in &state.blocked {
        let user_id = user.user_id;
        let short = format!("{}…", &user_id.to_string()[..8]);
        blocked = blocked.child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(10.0)
                .child(ui::caption(short, p).grow(1.0))
                .child(
                    ui::small_danger("Unblock", &format!("unblock-{user_id}"), p).on_press(
                        move |s: &mut State| {
                            s.request(
                                Action::Unblock { user_id },
                                vec![PendingCall::delete(format!(
                                    "/v1/safety/blocks/{user_id}"
                                ))],
                            );
                        },
                    ),
                ),
        );
    }
    column = column.child(blocked);

    // Server + account.
    let mut account = ui::card("account", p)
        .child(ui::section_title("Account", p))
        .child(
            ui::danger_button("Emergency help", "emergency-help", p).on_press(|s: &mut State| {
                s.screen = Screen::Emergency;
            }),
        )
        .child(ui::divider(p))
        .child(
            ui::secondary_button("Sign out", "sign-out", p).on_press(|s: &mut State| {
                s.request(
                    Action::Logout,
                    vec![PendingCall::post(
                        "/v1/auth/logout",
                        json!({ "all_sessions": false }),
                    )],
                );
            }),
        );
    if state.confirm_delete {
        account = account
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
            );
    } else {
        account = account.child(
            ui::secondary_button("Delete my account", "delete-account", p)
                .on_press(|s: &mut State| s.confirm_delete = true),
        );
    }
    if cfg!(debug_assertions) {
        account = account
            .child(ui::divider(p))
            .child(ui::micro("Developer connection", p))
            .child(server_field(state, p));
    }
    column.child(account)
}
