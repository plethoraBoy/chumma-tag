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
    if s.busy {
        return;
    }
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
    // One verification at a time: a second tap must not replace the first
    // request (its answer would be dropped).
    if s.busy {
        return;
    }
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

/// Ask for another code, but only when the cooldown is over and nothing else
/// is in flight.
fn resend_otp(s: &mut State) {
    if s.otp_cooldown > 0.0 {
        return;
    }
    request_otp(s);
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

/// Resend stays visible but reads as unavailable until the cooldown ends.
fn resend_action(state: &State, p: &Palette) -> El {
    let waiting = state.otp_cooldown > 0.0;
    let label = if waiting {
        format!("Send a new code in {}s", state.otp_cooldown.ceil() as i64)
    } else {
        "Send a new code".to_string()
    };
    ui::pressable(
        el().key("resend-code")
            .w_full()
            .h(44.0)
            .center()
            .radius(10.0)
            .role("button")
            .label(label.clone())
            .child(
                text(label)
                    .font(ui::BUTTON_SM)
                    .color(if waiting { p.faint } else { p.muted }),
            ),
    )
    .on_press(|s: &mut State| resend_otp(s))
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
    let entered = state
        .otp_digits
        .iter()
        .filter(|digit| !digit.text.trim().is_empty())
        .count();
    card = card
        .child(digits)
        .child(ui::caption(format!("{entered} of 6 digits entered."), p))
        .child(ui::primary_button("Verify", "verify", p).on_press(|s: &mut State| submit_otp(s)))
        .child(ui::divider(p))
        .child(resend_action(state, p))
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

/// Shown only while the profile service's onboarding flags are in flight.
pub(super) fn checking(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Getting things ready", p))
        .child(ui::caption("Checking what is left of your setup.", p).w_full());
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    if state.error.is_some() {
        card = card.child(
            ui::primary_button("Try again", "retry-onboarding", p).on_press(|s: &mut State| {
                s.error = None;
                s.reconcile_onboarding();
            }),
        );
    }
    col()
        .w_full()
        .h_full()
        .padding(24.0)
        .gap(18.0)
        .child(row().w_full().child(ui::brand_row(p)))
        .child(col().w_full().grow(1.0).center().child(card))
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
        1,
        "18+ only.",
        "No exceptions.",
        "First the age check, then your profile.",
        card,
    )
}

fn submit_profile(s: &mut State) {
    if s.busy {
        return;
    }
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
    let mut body = json!({ "display_name": display_name, "bio": bio });
    // Only send the avatar when it changed: an uploaded path, or "" to clear.
    if let Some(url) = &s.avatar_url {
        body["avatar_url"] = json!(url);
    } else if s.avatar_removed {
        body["avatar_url"] = json!("");
    }
    s.request(
        Action::SaveProfile,
        vec![PendingCall::put("/v1/profile/me", body)],
    );
}

/// Normalize the picked file's type, falling back to its extension when the
/// platform does not report a useful MIME type.
fn avatar_mime(mime: Option<&str>, name: &str) -> String {
    let mime = mime.unwrap_or("").to_ascii_lowercase();
    if mime == "image/jpg" {
        return "image/jpeg".into();
    }
    if matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp") {
        return mime;
    }
    let name = name.to_ascii_lowercase();
    if name.ends_with(".png") {
        "image/png"
    } else if name.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
    .into()
}

fn pick_avatar(tx: &mut Tx) {
    let options =
        FileDialogOptions::new().filter("Images", &["image/*", "png", "jpg", "jpeg", "webp"]);
    tx.pick_file(options, |s: &mut State, result, _tx| {
        let Ok(Some(handle)) = result else {
            return;
        };
        let Ok(bytes) = handle.read_bytes() else {
            s.error = Some("Could not read the chosen file.".into());
            return;
        };
        let mime = avatar_mime(handle.mime(), handle.name());
        s.pick_avatar(&mime, bytes);
    });
}

/// Photo picker with a live preview of the chosen image.
pub(super) fn avatar_editor(state: &State, p: &Palette) -> El {
    let preview = match &state.avatar_preview {
        Some(image) => el()
            .w(72.0)
            .h(72.0)
            .radius(36.0)
            .clip_rounded(36.0)
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => ui::avatar(&state.display_name.text, 72.0, p),
    };
    let mut actions = col().gap(8.0).grow(1.0).child(
        ui::secondary_button("Choose photo", "pick-avatar", p)
            .on_press(|_s: &mut State, tx: &mut Tx| pick_avatar(tx)),
    );
    if state.avatar_url.is_some() || state.avatar_preview.is_some() {
        actions = actions.child(
            ui::secondary_button("Remove photo", "remove-avatar", p)
                .on_press(|s: &mut State| s.remove_avatar()),
        );
    }
    row()
        .w_full()
        .gap(14.0)
        .center_y()
        .child(preview)
        .child(actions)
}

/// What a mutual Tag will reveal: name, photo and one line.
fn profile_preview(state: &State, p: &Palette) -> El {
    let raw_name = state.display_name.text.trim();
    let name = if raw_name.is_empty() {
        "Your name"
    } else {
        raw_name
    };
    let raw_bio = state.bio.text.trim();
    let bio = if raw_bio.is_empty() {
        "A line about you."
    } else {
        raw_bio
    };
    ui::card("profile-preview", p).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(ui::avatar(name, 44.0, p))
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(text(name.to_string()).font(ui::BODY_STRONG).color(p.text))
                    .child(
                        text(bio.to_string())
                            .font(ui::CAPTION)
                            .color(p.muted)
                            .wrap(),
                    ),
            ),
    )
}

pub(super) fn profile_setup(state: &State, p: &Palette) -> El {
    let name_len = state.display_name.text.chars().count();
    let bio_len = state.bio.text.chars().count();
    let mut card = ui::feature_card("auth", p)
        .child(ui::heading("Create your profile", p))
        .child(ui::caption("Only people you mutually Tag will ever see this.", p).w_full());
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card
        .child(avatar_editor(state, p))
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
        .child(ui::micro(format!("{name_len}/40"), p))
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
        .child(ui::micro(format!("{bio_len}/500"), p))
        .child(profile_preview(state, p))
        .child(
            ui::primary_button("Continue", "save-profile", p)
                .on_press(|s: &mut State| submit_profile(s)),
        );
    auth_shell(
        p,
        2,
        "Make it yours.",
        "Stay private.",
        "Your name, photo and bio only appear after a mutual Tag.",
        card,
    )
}

fn submit_interests(s: &mut State) {
    if s.busy {
        return;
    }
    if s.selected_interests.is_empty() {
        s.error = Some("Pick at least one interest so people can find common ground.".into());
        return;
    }
    let interests = s.selected_interests.clone();
    s.request(
        Action::SaveInterests,
        vec![PendingCall::put(
            "/v1/profile/me",
            json!({ "interests": interests }),
        )],
    );
}

const LOOKING_FOR_OPTIONS: [(&str, &str); 4] = [
    ("friends", "Friends"),
    ("chat", "Chat"),
    ("activities", "Activities"),
    ("community", "Community"),
];

fn looking_for_labels(ids: &[String]) -> String {
    ids.iter()
        .filter_map(|id| {
            LOOKING_FOR_OPTIONS
                .iter()
                .find(|(known, _)| known == id)
                .map(|(_, label)| *label)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Language tags with add/remove, capped at six like the server.
pub(super) fn language_editor(state: &State, p: &Palette) -> El {
    let mut chips = row().key("languages").w_full().gap(8.0).flex_wrap();
    for tag in &state.preferred_languages {
        let value = tag.clone();
        chips = chips.child(
            ui::chip(tag.to_uppercase(), true, p)
                .key(format!("language-{tag}"))
                .on_press(move |s: &mut State| s.remove_language(&value)),
        );
    }
    col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    ui::field(
                        &state.language_input,
                        "language-input",
                        "",
                        "en, hi, pt-BR…",
                        p,
                    )
                    .grow(1.0)
                    .on_edit(|s: &mut State| &mut s.language_input)
                    .on_submit(|s: &mut State, _| {
                        let value = s.language_input.text.clone();
                        s.add_language(&value);
                    }),
                )
                .child(
                    ui::small_button("Add", "add-language", p).on_press(|s: &mut State| {
                        let value = s.language_input.text.clone();
                        s.add_language(&value);
                    }),
                ),
        )
        .child(chips)
        .child(ui::micro(
            format!(
                "{}/6 · Tap a tag to remove it. Shared languages show on cards.",
                state.preferred_languages.len()
            ),
            p,
        ))
}

fn submit_preferences(s: &mut State) {
    if s.busy {
        return;
    }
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
    let mut body = json!({
        "age_min": age_min,
        "age_max": age_max,
        // The user's choice, never a hardcoded true.
        "discoverable": s.discoverable,
        "languages": s.preferred_languages,
    });
    if !s.looking_for.is_empty() {
        body["looking_for"] = json!(s.looking_for);
    }
    s.request(
        Action::SavePreferences,
        vec![
            PendingCall::put("/v1/profile/me/preferences", body),
            // Re-read the onboarding flags after saving.
            PendingCall::get("/v1/profile/me"),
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
                .on_press(move |s: &mut State| s.toggle_interest(&id)),
        );
    }
    let count = state.selected_interests.len();
    let mut card = ui::feature_card("auth", p);
    if let Some(notice) = notices(state, p) {
        card = card.child(notice);
    }
    card = card.child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .child(ui::micro("Pick a few", p))
            .child(ui::count_pill(
                format!("{count}/{}", State::MAX_INTERESTS),
                p,
            )),
    );
    if state.interests_catalog.is_empty() {
        card = card.child(if state.busy {
            ui::loading_state("Loading interests", "One moment.", p)
        } else {
            ui::empty_state_action(
                "Interests didn't load",
                "Check your connection and try again.",
                Some(
                    ui::small_button("Retry", "retry-interests", p).on_press(|s: &mut State| {
                        s.request(
                            Action::LoadInterests,
                            vec![PendingCall::get("/v1/profile/interests")],
                        );
                    }),
                ),
                p,
            )
        });
    } else {
        card = card.child(chips);
    }
    card = card
        .child(ui::caption(
            if count < 3 {
                "Pick at least 3 so cards can show common ground."
            } else {
                "Shared interests are the first thing a card shows."
            },
            p,
        ))
        .child(
            ui::primary_button("Continue", "save-interests", p)
                .on_press(|s: &mut State| submit_interests(s)),
        );
    auth_shell(
        p,
        3,
        "What are you into?",
        "Pick a few.",
        "Your interests help people find common ground before anyone's name is shown.",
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
    let mut looking = row().key("looking-for").w_full().gap(8.0).flex_wrap();
    for (id, label) in LOOKING_FOR_OPTIONS {
        let selected = state.looking_for.iter().any(|existing| existing == id);
        looking = looking.child(
            ui::chip(label, selected, p)
                .key(format!("looking-{id}"))
                .on_press(move |s: &mut State| s.toggle_looking_for(id)),
        );
    }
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
        .child(ui::micro("Looking for", p))
        .child(looking)
        .child(ui::micro("Languages you speak", p))
        .child(language_editor(state, p))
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
        .child(ui::divider(p))
        .child(
            ui::switch_row_detail(
                "Appear in discovery",
                "Off hides your card from new people. Your chats stay open.",
                state.discoverable,
                "discoverable",
                p,
            )
            .on_press(|s: &mut State| s.discoverable = !s.discoverable),
        )
        .child(
            ui::card("discovery-privacy", p)
                .child(ui::heading("How discovery works", p))
                .child(
                    ui::caption(
                        "ChummaTag uses Bluetooth proximity only to notice that you crossed paths. Your card shows shared interests, never your name or photo; those appear only after you both Tag. You can hide from discovery at any time here or in Profile.",
                        p,
                    )
                    .w_full(),
                ),
        )
        .child(ui::caption(
            {
                let labels = looking_for_labels(&state.looking_for);
                if labels.is_empty() {
                    format!("Ages {min}–{max}. Open to anyone in that range.")
                } else {
                    format!("Ages {min}–{max}. Open to {labels}.")
                }
            },
            p,
        ))
        .child(
            ui::primary_button("Start meeting people", "save-preferences", p)
                .on_press(|s: &mut State| submit_preferences(s)),
        );
    auth_shell(
        p,
        4,
        "Your range.",
        "Their range.",
        "You only meet people whose range includes you too.",
        card,
    )
}
