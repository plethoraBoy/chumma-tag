use super::*;

// ---------------------------------------------------------------------------
// Sign-in and onboarding
// ---------------------------------------------------------------------------

/// The two fields as one E.164-ish number: `+` then the dialling code and the
/// national number, with all formatting removed.
fn full_phone(state: &State) -> String {
    let digits = |text: &str| -> String { text.chars().filter(|c| c.is_ascii_digit()).collect() };
    format!(
        "+{}{}",
        digits(&state.country_code.text),
        digits(&state.phone.text)
    )
}

fn request_otp(s: &mut State) {
    let country = s.country_code.text.trim();
    if country.is_empty() || !country.chars().all(|c| c.is_ascii_digit() || c == '+') {
        s.error = Some("Country code: digits only, like +1 or +91.".into());
        return;
    }
    let phone = full_phone(s);
    if let Err(issue) = chummatag_validation::parse_phone(&phone, None) {
        s.error = Some(issue.message);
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
            row()
                .w_full()
                .gap(8.0)
                .child(
                    ui::field(&state.country_code, "country-code", "Code", "+1", p)
                        .w(84.0)
                        .on_edit(|s: &mut State| &mut s.country_code),
                )
                .child(
                    ui::field(&state.phone, "phone", "Phone number", "555 010 9999", p)
                        .grow(1.0)
                        .on_edit(|s: &mut State| &mut s.phone)
                        .on_submit(|s: &mut State, _| request_otp(s)),
                ),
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
fn otp_code(state: &State) -> String {
    state
        .otp_digits
        .iter()
        .map(|digit| digit.text.trim())
        .collect()
}

fn submit_otp(s: &mut State) {
    let code = otp_code(s);
    if let Err(issue) = chummatag_validation::validate_otp_code(&code) {
        s.error = Some(issue.message);
        return;
    }
    let phone = full_phone(s);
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
    let mut digits = row().w_full().gap(6.0);
    for index in 0..6 {
        digits = digits.child(
            ui::code_box_input(
                &state.otp_digits[index],
                &format!("otp-digit-{index}"),
                &format!("Digit {}", index + 1),
                p,
            )
            .on_edit(move |s: &mut State| &mut s.otp_digits[index])
            .on_submit(|s: &mut State, _| submit_otp(s)),
        );
    }
    card = card
        .child(digits)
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
                                format!("We sent a six-digit code to {}.", full_phone(state)),
                                p,
                            )
                            .w_full(),
                        ),
                )
                .child(card)
                .child(ui::micro("We never ask for a password.", p)),
        )
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn days_in_month(year: i32, month: u32) -> u32 {
    use chrono::Datelike;
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    chrono::NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .and_then(|first| first.pred_opt())
        .map(|last| last.day())
        .unwrap_or(31)
}

fn birthdate_parts(state: &State) -> (i32, u32, u32) {
    use chrono::Datelike;
    let raw = state.birthdate.text.trim().to_string();
    let mut parts = raw.split('-');
    let year = parts.next().and_then(|v| v.parse().ok());
    let month = parts.next().and_then(|v| v.parse().ok());
    let day = parts.next().and_then(|v| v.parse().ok());
    match (year, month, day) {
        (Some(year), Some(month), Some(day)) => (year, month, day),
        _ => (Utc::now().year() - 25, 1, 1),
    }
}

fn set_birthdate(s: &mut State, year: i32, month: u32, day: u32) {
    let day = day.clamp(1, days_in_month(year, month));
    s.birthdate = TextEdit::new(format!("{year:04}-{month:02}-{day:02}"));
}

fn age_on(year: i32, month: u32, day: u32) -> Option<i32> {
    use chrono::Datelike;
    let birth = chrono::NaiveDate::from_ymd_opt(year, month, day)?;
    let today = Utc::now().date_naive();
    let mut age = today.year() - birth.year();
    if (today.month(), today.day()) < (birth.month(), birth.day()) {
        age -= 1;
    }
    Some(age)
}

fn submit_birthdate(s: &mut State) {
    use chrono::Datelike;
    let value = s.birthdate.text.trim().to_string();
    let Some(date) = chrono::NaiveDate::parse_from_str(&value, "%Y-%m-%d").ok() else {
        s.error = Some("Pick a valid date.".into());
        return;
    };
    if age_on(date.year(), date.month(), date.day()).unwrap_or(0) < 18 {
        s.error = Some("You must be 18 or older to use ChummaTag.".into());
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
    use chrono::Datelike;
    let (year, month, day) = birthdate_parts(state);
    let this_year = Utc::now().year();
    let (floor, ceiling) = (this_year - 100, this_year - 18);
    let age = age_on(year, month, day);

    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Your birthday", p))
        .child(
            ui::caption(
                "ChummaTag is 18+ only. Tap to choose; nothing here is ever shown to others.",
                p,
            )
            .w_full(),
        );
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }

    let year_row = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(text("Year").font(ui::BODY_STRONG).color(p.text).grow(1.0))
        .child(
            ui::small_button("−", "birth-year-minus", p).on_press(move |s: &mut State| {
                let (y, m, d) = birthdate_parts(s);
                set_birthdate(s, (y - 1).max(floor), m, d);
            }),
        )
        .child(text(year.to_string()).font(ui::NUMERAL).color(p.text))
        .child(
            ui::small_button("+", "birth-year-plus", p).on_press(move |s: &mut State| {
                let (y, m, d) = birthdate_parts(s);
                set_birthdate(s, (y + 1).min(ceiling), m, d);
            }),
        );

    let mut months = row().w_full().gap(6.0).flex_wrap();
    for (index, name) in MONTHS.iter().enumerate() {
        let value = index as u32 + 1;
        months = months.child(
            ui::chip(*name, value == month, p).on_press(move |s: &mut State| {
                let (y, _, d) = birthdate_parts(s);
                set_birthdate(s, y, value, d);
            }),
        );
    }

    let mut days = row().w_full().gap(6.0).flex_wrap();
    for value in 1..=days_in_month(year, month) {
        days = days.child(ui::chip(value.to_string(), value == day, p).on_press(
            move |s: &mut State| {
                let (y, m, _) = birthdate_parts(s);
                set_birthdate(s, y, m, value);
            },
        ));
    }

    let summary = match age {
        Some(age) => format!(
            "{} {} {} · {age} years old",
            day,
            MONTHS[(month - 1) as usize],
            year
        ),
        None => "Pick a real date.".to_string(),
    };

    card = card
        .child(year_row)
        .child(ui::micro("Month", p))
        .child(months)
        .child(ui::micro("Day", p))
        .child(days)
        .child(ui::caption(summary, p))
        .child(
            ui::primary_button("Continue", "save-birthdate", p)
                .on_press(|s: &mut State| submit_birthdate(s)),
        );
    auth_shell(
        p,
        5,
        "18+ only.",
        "No exceptions.",
        "One quick check, then you're in.",
        card,
    )
}

fn submit_profile(s: &mut State) {
    let display_name = match chummatag_validation::validate_display_name(&s.display_name.text) {
        Ok(name) => name,
        Err(issue) => {
            s.error = Some(format!("Display name: {}", issue.message));
            return;
        }
    };
    let bio = match chummatag_validation::validate_bio(&s.bio.text) {
        Ok(bio) => bio,
        Err(issue) => {
            s.error = Some(format!("Bio: {}", issue.message));
            return;
        }
    };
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
        3,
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
    let interests = s.selected_interests.clone();
    s.request(
        Action::SaveInterests,
        vec![PendingCall::put(
            "/v1/profile/me",
            json!({ "interests": interests }),
        )],
    );
}

fn submit_preferences(s: &mut State) {
    let parse_age = |text: &str, fallback: i32| -> Result<i32, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(fallback);
        }
        trimmed
            .parse::<i32>()
            .map_err(|_| "Ages are whole numbers.".to_string())
    };
    let age_min = match parse_age(&s.age_min.text, 18) {
        Ok(value) => value,
        Err(message) => {
            s.error = Some(message);
            return;
        }
    };
    let age_max = match parse_age(&s.age_max.text, 99) {
        Ok(value) => value,
        Err(message) => {
            s.error = Some(message);
            return;
        }
    };
    // Never silently swap or clamp: that would change what the user asked for.
    if let Err(issue) = chummatag_validation::cross::age_range(age_min, age_max) {
        s.error = Some(issue.message);
        return;
    }
    s.request(
        Action::SavePreferences,
        vec![PendingCall::put(
            "/v1/profile/me/preferences",
            json!({ "age_min": age_min, "age_max": age_max, "discoverable": true }),
        )],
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
    card = card.child(chips).child(
        ui::primary_button("Continue", "save-interests", p)
            .on_press(|s: &mut State| submit_interests(s)),
    );
    auth_shell(
        p,
        4,
        "What are you into?",
        "Pick a few.",
        "Shared interests are the first thing a card shows.",
        card,
    )
}

fn bump_age(field: &mut TextEdit, delta: i32, floor: i32, ceiling: i32) {
    let current: i32 = field
        .text
        .trim()
        .parse()
        .unwrap_or(floor)
        .clamp(floor, ceiling);
    let next = (current + delta).clamp(floor, ceiling);
    *field = TextEdit::new(next.to_string());
}

pub(super) fn preferences(state: &State, p: &Palette) -> El {
    let min: i32 = state
        .age_min
        .text
        .trim()
        .parse()
        .unwrap_or(18)
        .clamp(18, 99);
    let max: i32 = state
        .age_max
        .text
        .trim()
        .parse()
        .unwrap_or(99)
        .clamp(min, 99);
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Who do you want to see?", p))
        .child(
            ui::caption(
                "A match needs both people inside each other's range, so this filters both ways. Tap, don't type.",
                p,
            )
            .w_full(),
        );
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text("Youngest")
                        .font(ui::BODY_STRONG)
                        .color(p.text)
                        .grow(1.0),
                )
                .child(
                    ui::small_button("−", "age-min-minus", p)
                        .on_press(move |s: &mut State| bump_age(&mut s.age_min, -1, 18, max)),
                )
                .child(text(min.to_string()).font(ui::NUMERAL).color(p.text))
                .child(
                    ui::small_button("+", "age-min-plus", p)
                        .on_press(move |s: &mut State| bump_age(&mut s.age_min, 1, 18, max)),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(text("Oldest").font(ui::BODY_STRONG).color(p.text).grow(1.0))
                .child(
                    ui::small_button("−", "age-max-minus", p)
                        .on_press(move |s: &mut State| bump_age(&mut s.age_max, -1, min, 99)),
                )
                .child(text(max.to_string()).font(ui::NUMERAL).color(p.text))
                .child(
                    ui::small_button("+", "age-max-plus", p)
                        .on_press(move |s: &mut State| bump_age(&mut s.age_max, 1, min, 99)),
                ),
        )
        .child(
            ui::primary_button("Start meeting people", "save-preferences", p)
                .on_press(|s: &mut State| submit_preferences(s)),
        );
    auth_shell(
        p,
        6,
        "Your range.",
        "Their range.",
        "You only meet people whose range includes you too.",
        card,
    )
}
