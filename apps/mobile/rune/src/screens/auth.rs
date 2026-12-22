use super::*;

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

pub(super) fn phone(state: &State, p: &Palette) -> El {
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

pub(super) fn otp(state: &State, p: &Palette) -> El {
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

pub(super) fn birthdate(state: &State, p: &Palette) -> El {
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

pub(super) fn profile_setup(state: &State, p: &Palette) -> El {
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

pub(super) fn toggle_interest(s: &mut State, id: &str) {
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

pub(super) fn interests(state: &State, p: &Palette) -> El {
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
