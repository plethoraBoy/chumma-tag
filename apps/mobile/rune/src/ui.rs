//! Design tokens and shared UI building blocks.
//!
//! One visual language in any theme: every colour resolves from the active
//! [`ThemeTokens`] palette, and semantic relationships (readable ink on a
//! fill, soft tints, shadows) are derived here instead of being authored.
//! Inter carries every size; hierarchy comes from weight and tracking, not
//! from a second display face.

use rune::{
    el, text, text_input, Color, Curve, Easing, El, Family, Icon, ScrollSpec, Spring, TextEdit,
    TextStyle, Transition,
};

use crate::theme::color::{
    best_ink, mix, oklab_distance, readable_on, with_alpha, COMFORTABLE, GRAPHIC, READABLE,
};
use crate::theme::{ThemeTokens, TokenId};

const UI_FAMILY: Family = Family::Named("Inter");

// ---------------------------------------------------------------------------
// Type scale
// ---------------------------------------------------------------------------

/// The wordmark.
pub const WORDMARK: TextStyle = TextStyle::new(18.0, 750.0)
    .family(UI_FAMILY)
    .lh(21.0)
    .tracking(-0.4);

/// The wordmark at header size.
pub const WORDMARK_SM: TextStyle = TextStyle::new(15.0, 750.0)
    .family(UI_FAMILY)
    .lh(18.0)
    .tracking(-0.3);

/// Screen titles: the big left-aligned name at the top of each tab.
pub const DISPLAY: TextStyle = TextStyle::new(40.0, 800.0)
    .family(UI_FAMILY)
    .lh(43.0)
    .tracking(-1.3);

/// Hero headlines.
pub const TITLE: TextStyle = TextStyle::new(33.0, 800.0)
    .family(UI_FAMILY)
    .lh(36.0)
    .tracking(-1.0);

/// Card and section headings.
pub const HEADING: TextStyle = TextStyle::new(20.0, 720.0)
    .family(UI_FAMILY)
    .lh(24.0)
    .tracking(-0.4);

/// Small headings inside cards.
pub const SUBHEAD: TextStyle = TextStyle::new(16.0, 650.0).lh(21.0).tracking(-0.1);

/// Reading copy.
pub const BODY: TextStyle = TextStyle::new(15.0, 450.0).lh(22.0);

/// Emphasised reading copy and names.
pub const BODY_STRONG: TextStyle = TextStyle::new(15.0, 620.0).lh(21.0);

/// Secondary copy.
pub const CAPTION: TextStyle = TextStyle::new(13.5, 450.0).lh(19.0);

/// Metadata and micro labels.
pub const MICRO: TextStyle = TextStyle::new(11.0, 600.0).lh(14.0).tracking(0.2);

/// Button labels.
pub const BUTTON: TextStyle = TextStyle::new(15.0, 650.0).lh(18.0).tracking(0.0);
pub const BUTTON_SM: TextStyle = TextStyle::new(13.5, 650.0).lh(17.0).tracking(0.1);

/// Chips and pills.
pub const CHIP: TextStyle = TextStyle::new(13.0, 550.0).lh(17.0).tracking(0.0);

/// Bottom navigation labels.
pub const NAV: TextStyle = TextStyle::new(10.5, 600.0).lh(13.0).tracking(0.1);

/// Text fields.
pub const INPUT: TextStyle = TextStyle::new(15.0, 450.0).lh(20.0);

/// One-time-code digits: big, tracked out like a pincode pad.
pub const CODE: TextStyle = TextStyle::new(26.0, 600.0).lh(32.0).tracking(10.0);

/// Safety numbers need to be read out loud digit by digit.
pub const NUMERIC: TextStyle = TextStyle::new(13.0, 620.0).lh(19.0).tracking(1.1);

/// Emergency phone numbers.
pub const NUMERAL: TextStyle = TextStyle::new(26.0, 800.0)
    .family(UI_FAMILY)
    .lh(28.0)
    .tracking(-0.5);

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

/// ChummaTag's semantic colours for one appearance, resolved from a theme.
/// Solid colours only; tints are explicit alpha colours.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface_alt: Color,
    pub input: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    /// Primary action colour, with its readable foreground.
    pub brand: Color,
    pub on_brand: Color,
    /// The accent when it is read as text on the ground, not filled.
    pub brand_text: Color,
    /// Bright butter highlight, always paired with dark ink.
    pub butter: Color,
    pub on_butter: Color,
    /// Danger red used for destructive actions and errors.
    pub coral: Color,
    pub coral_soft: Color,
    /// Success green: presence, toggles, counts.
    pub mint: Color,
    pub mint_soft: Color,
    pub on_mint: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub info: Color,
    pub info_soft: Color,
    pub border: Color,
    pub border_strong: Color,
    pub shadow: Color,
    /// Avatar disc and the initial drawn on it.
    pub avatar_fill: Color,
    pub avatar_ink: Color,
    // Solid pastel sticker colours for illustrations.
    pub lilac: Color,
    pub peach: Color,
    pub mint_fill: Color,
    pub on_pastel: Color,
    // Navigation.
    pub nav_bg: Color,
    pub nav_active: Color,
    pub nav_active_ink: Color,
    pub nav_inactive: Color,
    /// Glyphs that are not tied to a status.
    pub icon: Color,
    pub focus: Color,
    pub disabled: Color,
}

/// Resolve authored tokens into the semantic palette screens draw with.
///
/// Readability is enforced, not trusted: text colours are lifted until they
/// meet their contrast floor on every surface they can land on, ink on fills
/// is chosen automatically, and success is kept perceptually apart from the
/// fixed safety red.
pub fn palette_from_tokens(tokens: &ThemeTokens, dark: bool) -> Palette {
    let fallback = ThemeTokens::fallback(dark);
    let clean = tokens.sanitized(&fallback);
    let read = |id: TokenId| -> Color {
        clean
            .color(id)
            .or_else(|| fallback.color(id))
            .unwrap_or(Color::WHITE)
    };

    let bg = read(TokenId::Bg);
    let surface = read(TokenId::Surface);
    let surface_alt = read(TokenId::SurfaceAlt);
    let input = read(TokenId::Input);
    let ground = [bg, surface, surface_alt, input];

    let text = readable_on(read(TokenId::Text), &ground, COMFORTABLE);
    let muted = readable_on(read(TokenId::Muted), &ground, READABLE);
    let faint = readable_on(read(TokenId::Faint), &ground, READABLE);

    let brand = read(TokenId::Brand);
    let on_brand = best_ink(brand);
    let brand_text = readable_on(brand, &[bg, surface], READABLE);

    let nav_bg = read(TokenId::NavBg);
    let nav_active = read(TokenId::NavActive);
    let nav_active_ink = best_ink(nav_active);
    let nav_inactive = readable_on(read(TokenId::NavInactive), &[nav_bg], READABLE);
    let icon = readable_on(read(TokenId::Icon), &ground, GRAPHIC);

    // Safety red is the anchor: success is moved away from it, never the
    // other way round, so a custom theme can't blur "safe" into "danger".
    let danger = readable_on(read(TokenId::Danger), &[bg, surface], READABLE);
    let mut success = readable_on(read(TokenId::Success), &[bg, surface], GRAPHIC);
    if oklab_distance(success, danger) < 0.12 {
        // A "safe" colour too close to the safety red is rotated a third of
        // the hue circle away from it (red becomes green) and re-checked.
        let [l, a, b, _] = danger.to_oklab();
        let rotated = Color::from_oklab_mapped([
            l.clamp(0.3, 0.9),
            -0.5 * a - 0.866 * b,
            0.866 * a - 0.5 * b,
            1.0,
        ]);
        let rotated = readable_on(rotated, &[bg, surface], GRAPHIC);
        if oklab_distance(rotated, danger) >= 0.12 {
            success = rotated;
        }
    }
    let on_mint = best_ink(success);
    let warning = readable_on(read(TokenId::Warning), &[bg, surface], GRAPHIC);
    let info = readable_on(read(TokenId::Info), &[bg, surface], GRAPHIC);

    let border = read(TokenId::Border);
    let border_strong = mix(border, text, 0.3);
    let shadow = if dark {
        Color::BLACK.alpha(0.5)
    } else {
        Color::BLACK.alpha(0.08)
    };
    let avatar_fill = surface_alt;
    let avatar_ink = readable_on(text, &[surface_alt], READABLE);

    Palette {
        dark,
        bg,
        surface,
        surface_alt,
        input,
        text,
        muted,
        faint,
        brand,
        on_brand,
        brand_text,
        butter: warning,
        on_butter: best_ink(warning),
        coral: danger,
        coral_soft: with_alpha(danger, if dark { 0.16 } else { 0.1 }),
        mint: success,
        mint_soft: with_alpha(success, if dark { 0.16 } else { 0.1 }),
        on_mint,
        warning,
        warning_soft: with_alpha(warning, if dark { 0.16 } else { 0.1 }),
        info,
        info_soft: with_alpha(info, if dark { 0.16 } else { 0.1 }),
        border,
        border_strong,
        shadow,
        avatar_fill,
        avatar_ink,
        lilac: mix(brand, surface, 0.78),
        peach: mix(warning, surface, 0.78),
        mint_fill: mix(success, surface, 0.78),
        on_pastel: text,
        nav_bg,
        nav_active,
        nav_active_ink,
        nav_inactive,
        icon,
        focus: readable_on(brand, &[bg], GRAPHIC),
        disabled: muted.alpha(0.45),
    }
}

// ---------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------

/// Press-down curve for controls: quick and ease-out, so the press is felt
/// immediately rather than easing in.
pub const PRESS_DOWN: Curve = Curve::tween(0.10, Easing::EASE_OUT);
/// Release curve: a touch softer so the control settles instead of snapping.
pub const PRESS_UP: Curve = Curve::tween(0.16, Easing::EASE_OUT);

/// Standard press feedback: a hint of scale, retargeted from wherever the
/// press currently is. Rune lands it instantly under Reduce Motion.
pub fn pressable(target: El) -> El {
    target.press_scale(0.97).press_motion(PRESS_DOWN, PRESS_UP)
}

/// A quick opacity fade used when content swaps in or out.
pub fn fade_in(target: El) -> El {
    target.transition(Transition::opacity()).transition_motion(
        Curve::tween(0.16, Easing::EASE_OUT),
        Curve::tween(0.10, Easing::EASE_IN),
    )
}

// ---------------------------------------------------------------------------
// Type helpers
// ---------------------------------------------------------------------------

pub fn display(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref())
        .font(DISPLAY)
        .color(p.text)
        .wrap()
        .w_full()
}

pub fn title(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref())
        .font(TITLE)
        .color(p.text)
        .wrap()
        .w_full()
}

pub fn heading(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(HEADING).color(p.text).wrap()
}

pub fn body(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref())
        .font(BODY)
        .color(p.text)
        .wrap()
        .w_full()
}

pub fn caption(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(CAPTION).color(p.muted).wrap()
}

pub fn micro(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(MICRO).color(p.faint).wrap()
}

/// Quiet sentence-case label above a group of controls.
pub fn eyebrow(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(CAPTION).color(p.muted).wrap()
}

/// Alias that reads better at settings call sites.
pub fn section_label(value: impl AsRef<str>, p: &Palette) -> El {
    eyebrow(value, p)
}

/// A faint caption-sized row of type tokens for compact metadata.
pub fn metadata(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(MICRO).color(p.faint)
}

/// The big left-aligned screen name with an optional line under it.
pub fn screen_title(
    value: impl AsRef<str>,
    subtitle: Option<&str>,
    trailing: Option<El>,
    p: &Palette,
) -> El {
    let mut top = rune::row().w_full().items_end().gap(12.0).child(
        text(value.as_ref())
            .font(DISPLAY)
            .color(p.text)
            .wrap()
            .grow(1.0),
    );
    if let Some(trailing) = trailing {
        top = top.child(trailing);
    }
    let mut block = rune::col().w_full().gap(6.0).child(top);
    if let Some(subtitle) = subtitle {
        block = block.child(
            text(subtitle.to_string())
                .font(CAPTION)
                .color(p.muted)
                .wrap()
                .w_full(),
        );
    }
    block
}

// ---------------------------------------------------------------------------
// Surfaces
// ---------------------------------------------------------------------------

/// A full-width flat card: graphite on ink, hairline border, generous radius.
pub fn card(key: &str, p: &Palette) -> El {
    rune::col()
        .key(key.to_string())
        .w_full()
        .padding(20.0)
        .radius(24.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .gap(12.0)
        .continuous_corners()
}

/// A raised card for focal content (auth forms, consent, encounters, profile).
pub fn feature_card(key: &str, p: &Palette) -> El {
    card(key, p).border(1.0, p.border_strong)
}

/// A short solid brand bar that marks a section.
pub fn section_title(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref())
        .font(SUBHEAD)
        .color(p.text)
        .wrap()
        .w_full()
        .pt(2.0)
}

pub fn divider(p: &Palette) -> El {
    el().w_full().h(1.0).fill(p.border)
}

/// A scrolling column for long screens and lists.
pub fn scroll_column(key: &str) -> El {
    rune::col()
        .key(key.to_string())
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}

/// Onboarding progress; `step` is 1-based out of `total`.
pub fn step_progress(step: usize, total: usize, p: &Palette) -> El {
    let mut row = rune::row().w_full().gap(6.0);
    for index in 1..=total.max(1) {
        let filled = index <= step;
        row = row.child(el().h(3.0).grow(1.0).radius(2.0).fill(if filled {
            p.brand
        } else {
            p.border_strong
        }));
    }
    row
}

/// A settings group: one card holding rows separated by hairlines.
pub fn group(key: &str, p: &Palette) -> El {
    rune::col()
        .key(key.to_string())
        .w_full()
        .radius(24.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .continuous_corners()
}

/// Inset hairline between rows of a group.
pub fn row_divider(p: &Palette) -> El {
    el().w_full()
        .px(18.0)
        .child(el().w_full().h(1.0).fill(p.border))
}

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

/// The app mark: a solid tile with a plain C.
pub fn brand_mark(size: f32, p: &Palette) -> El {
    el().w(size)
        .h(size)
        .center()
        .radius(size * 0.3)
        .fill(p.brand)
        .continuous_corners()
        .child(
            text("C")
                .font(
                    TextStyle::new(size * 0.46, 800.0)
                        .family(UI_FAMILY)
                        .lh(size * 0.52),
                )
                .color(p.on_brand),
        )
}

pub fn brand_row(p: &Palette) -> El {
    rune::row()
        .gap(10.0)
        .center_y()
        .child(brand_mark(32.0, p))
        .child(text("ChummaTag").font(WORDMARK).color(p.text))
}

/// A solid disc with the first letter of a name.
pub fn avatar(name: &str, size: f32, p: &Palette) -> El {
    let initial = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string());
    el().w(size)
        .h(size)
        .center()
        .radius(999.0)
        .fill(p.avatar_fill)
        .continuous_corners()
        .child(
            text(initial)
                .font(TextStyle::new(size * 0.38, 700.0).lh(size * 0.44))
                .color(p.avatar_ink),
        )
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

/// Full-width solid primary action: the white pill.
pub fn primary_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    let label = label.as_ref().to_string();
    pressable(
        el().key(key.to_string())
            .h(52.0)
            .center()
            .radius(999.0)
            .fill(p.brand)
            .continuous_corners()
            .role("button")
            .label(label.clone())
            .child(text(label).font(BUTTON).color(p.on_brand)),
    )
}

/// Quiet action on a card surface.
pub fn secondary_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    let label = label.as_ref().to_string();
    pressable(
        el().key(key.to_string())
            .h(48.0)
            .px(18.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(p.surface_alt)
            .continuous_corners()
            .role("button")
            .label(label.clone())
            .child(text(label).font(BUTTON_SM).color(p.text)),
    )
}

/// A compact action for headers and rows.
pub fn small_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    let label = label.as_ref().to_string();
    pressable(
        el().key(key.to_string())
            .h(44.0)
            .px(16.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(p.surface_alt)
            .continuous_corners()
            .role("button")
            .label(label.clone())
            .child(text(label).font(BUTTON_SM).color(p.text)),
    )
}

/// A tinted red action for destructive or safety-critical steps.
pub fn danger_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    let label = label.as_ref().to_string();
    pressable(
        el().key(key.to_string())
            .h(48.0)
            .px(18.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(p.coral_soft)
            .continuous_corners()
            .role("button")
            .label(label.clone())
            .child(text(label).font(BUTTON_SM).color(p.coral)),
    )
}

pub fn small_danger(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    let label = label.as_ref().to_string();
    pressable(
        el().key(key.to_string())
            .h(44.0)
            .px(16.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(p.coral_soft)
            .continuous_corners()
            .role("button")
            .label(label.clone())
            .child(text(label).font(BUTTON_SM).color(p.coral)),
    )
}

/// A round icon-only control (back, attach, send).
pub fn icon_button(
    glyph: &'static Icon,
    size: f32,
    key: &str,
    label: &str,
    filled: bool,
    p: &Palette,
) -> El {
    pressable(
        el().key(key.to_string())
            .w(size)
            .h(size)
            .center()
            .radius(999.0)
            .fill(if filled { p.brand } else { p.surface_alt })
            .continuous_corners()
            .role("button")
            .label(label.to_string())
            .child(rune::icon(glyph, size * 0.46).color(if filled { p.on_brand } else { p.icon })),
    )
}

// ---------------------------------------------------------------------------
// Small parts
// ---------------------------------------------------------------------------

pub fn chip(label: impl AsRef<str>, selected: bool, p: &Palette) -> El {
    pressable(
        el().h(34.0)
            .px(14.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(if selected { p.brand } else { p.surface_alt })
            .continuous_corners()
            .child(text(label.as_ref()).font(CHIP).color(if selected {
                p.on_brand
            } else {
                p.text
            })),
    )
}

/// Quiet capsule for statuses.
pub fn pill(label: impl AsRef<str>, p: &Palette) -> El {
    el().h(26.0)
        .px(11.0)
        .center_y()
        .center()
        .radius(999.0)
        .fill(p.surface_alt)
        .child(text(label.as_ref()).font(MICRO).color(p.muted))
}

/// Green count capsule.
pub fn count_pill(label: impl AsRef<str>, p: &Palette) -> El {
    el().h(26.0)
        .px(11.0)
        .center_y()
        .center()
        .radius(999.0)
        .fill(p.mint)
        .child(text(label.as_ref()).font(MICRO).color(p.on_mint))
}

/// A quiet outlined capsule.
pub fn outline_pill(label: impl AsRef<str>, p: &Palette) -> El {
    el().h(26.0)
        .px(11.0)
        .center_y()
        .center()
        .radius(999.0)
        .fill(Color::TRANSPARENT)
        .border(1.0, p.border_strong)
        .child(text(label.as_ref()).font(MICRO).color(p.muted))
}

/// Small green count badge for tabs.
pub fn badge(count: i64, p: &Palette) -> El {
    el().w(16.0)
        .h(16.0)
        .center()
        .radius(999.0)
        .fill(p.mint)
        .child(
            text(if count > 9 {
                "9+".to_string()
            } else {
                count.to_string()
            })
            .font(TextStyle::new(9.5, 700.0).lh(11.0))
            .color(p.on_mint),
        )
}

pub fn dot(color: Color) -> El {
    el().w(7.0).h(7.0).radius(999.0).fill(color)
}

pub fn banner(message: &str, error: bool, p: &Palette) -> El {
    let (fill, ink) = if error {
        (p.coral_soft, p.coral)
    } else {
        // The dot carries the green; the message itself stays readable.
        (p.mint_soft, p.text)
    };
    fade_in(
        rune::row()
            .key("banner")
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .center_y()
            .radius(16.0)
            .fill(fill)
            .child(dot(if error { p.coral } else { p.mint }))
            .child(text(message).font(CAPTION).color(ink).wrap().grow(1.0)),
    )
}

/// Styled text field. Chain `.on_edit` and `.on_submit` at the call site.
pub fn field(edit: &TextEdit, key: &str, label: &str, placeholder: &str, p: &Palette) -> El {
    let field = text_input(edit, INPUT)
        .key(key.to_string())
        .placeholder(placeholder, p.faint)
        .color(p.text)
        .h(54.0)
        .padding(15.0)
        .radius(16.0)
        .fill(p.input)
        .border(1.0, p.border);
    if label.is_empty() {
        field
    } else {
        field.label(label)
    }
}

/// A taller field for bios.
pub fn field_tall(edit: &TextEdit, key: &str, label: &str, placeholder: &str, p: &Palette) -> El {
    field(edit, key, label, placeholder, p).h(96.0)
}

/// One-time-code entry: large digits with wide tracking, like a pincode pad.
pub fn field_code(edit: &TextEdit, key: &str, label: &str, p: &Palette) -> El {
    text_input(edit, CODE)
        .key(key.to_string())
        .placeholder("000000", p.faint)
        .color(p.text)
        .h(64.0)
        .padding(18.0)
        .radius(16.0)
        .fill(p.input)
        .border(1.0, p.border)
        .label(label)
}

/// One digit of a segmented code entry: sized to share a row, and hard-limited
/// to a single character so one box can never hold a whole code.
pub const OTP_DIGIT: TextStyle = TextStyle::new(22.0, 700.0).lh(28.0).tracking(0.0);

/// One box of a segmented code entry. Every box is a real text input, so the
/// platform keyboard, IME and focus behave exactly as in any other field.
pub fn code_box_input(edit: &TextEdit, key: &str, label: &str, p: &Palette) -> El {
    let filled = !edit.text.trim().is_empty();
    text_input(edit, OTP_DIGIT)
        .key(key.to_string())
        .placeholder("•", p.faint)
        .color(p.text)
        .h(54.0)
        .grow(1.0)
        // Without this the field's minimum is its content, and six of them
        // overflow the card.
        .min_w(0.0)
        .padding(10.0)
        .radius(14.0)
        .fill(if filled { p.surface_alt } else { p.input })
        .border(1.0, if filled { p.brand } else { p.border })
        // The focused box is the one the keyboard types into: make that
        // obvious in every theme.
        .focus_ring(2.0, 2.0, p.focus)
        .label(label)
        .max_len(1)
        .input_mode(rune::InputMode::Numeric)
}

/// The switch track and knob. `key` belongs on the track.
pub fn toggle(value: bool, key: &str, p: &Palette) -> El {
    let track = if value { p.mint } else { p.surface_alt };
    let knob = el()
        .w(24.0)
        .h(24.0)
        .radius(999.0)
        .fill(best_ink(track))
        .shadow(3.0, 2.0, p.shadow)
        .offset(if value { 20.0 } else { 0.0 }, 0.0)
        .offset_motion(Spring::SNAPPY);
    rune::row()
        .key(key.to_string())
        .w(50.0)
        .h(30.0)
        .padding(3.0)
        .radius(999.0)
        .fill(track)
        .border(1.0, if value { p.mint } else { p.border_strong })
        .motion(Spring::SNAPPY)
        .center_y()
        .justify_start()
        .child(knob)
}

/// One settings row: label, optional detail line and a trailing control.
pub fn setting_row(
    key: &str,
    label: &str,
    detail: Option<&str>,
    control: Option<El>,
    p: &Palette,
) -> El {
    let mut left = rune::col().grow(1.0).gap(2.0).child(
        text(label.to_string())
            .font(BODY_STRONG)
            .color(p.text)
            .wrap(),
    );
    if let Some(detail) = detail {
        left = left.child(
            text(detail.to_string())
                .font(CAPTION)
                .color(p.muted)
                .wrap()
                .w_full(),
        );
    }
    let mut row = rune::row()
        .key(key.to_string())
        .w_full()
        .min_h(56.0)
        .px(18.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(left);
    if let Some(control) = control {
        row = row.child(control);
    }
    row
}

/// A settings row with a real switch. The row carries `key`; the track carries
/// `key-value`. The knob slides between ends and the track colour springs.
pub fn switch_row(label: impl AsRef<str>, value: bool, key: &str, p: &Palette) -> El {
    setting_row(
        key,
        label.as_ref(),
        None,
        Some(toggle(value, &format!("{key}-value"), p)),
        p,
    )
}

/// A switch row with a supporting line under the label.
pub fn switch_row_detail(
    label: impl AsRef<str>,
    detail: impl AsRef<str>,
    value: bool,
    key: &str,
    p: &Palette,
) -> El {
    setting_row(
        key,
        label.as_ref(),
        Some(detail.as_ref()),
        Some(toggle(value, &format!("{key}-value"), p)),
        p,
    )
}

/// Simple empty-state block.
pub fn empty_state(title: &str, hint: &str, p: &Palette) -> El {
    empty_state_action(title, hint, None, p)
}

/// Empty state with the one thing to do next, so it is never a dead end.
pub fn empty_state_action(title: &str, hint: &str, action: Option<El>, p: &Palette) -> El {
    let mut block = card("empty", p)
        .child(text(title.to_string()).font(SUBHEAD).color(p.text).wrap())
        .child(
            text(hint.to_string())
                .font(CAPTION)
                .color(p.muted)
                .wrap()
                .w_full(),
        );
    if let Some(action) = action {
        block = block.child(action);
    }
    block
}

/// The same footprint as [`empty_state`] while a request is in flight, so a
/// slow server reads as "working", not "nothing here" (Doherty Threshold).
pub fn loading_state(title: &str, hint: &str, p: &Palette) -> El {
    card("loading", p)
        .child(text(title.to_string()).font(SUBHEAD).color(p.text).wrap())
        .child(
            text(hint.to_string())
                .font(CAPTION)
                .color(p.muted)
                .wrap()
                .w_full(),
        )
}

// ---------------------------------------------------------------------------
// Icons (SVG bodies drawn in the element's colour)
// ---------------------------------------------------------------------------

pub static ICON_DISCOVER: Icon = Icon {
    name: "ct-discover",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.8" stroke="currentColor" stroke-width="1.8" fill="none"/><circle cx="12" cy="12" r="2.7" fill="currentColor"/>"#,
};

pub static ICON_MATCHES: Icon = Icon {
    name: "ct-tags",
    view: 24.0,
    body: r#"<path d="M4.5 6.2C4.5 5.3 5.3 4.5 6.2 4.5H11.3C11.8 4.5 12.3 4.7 12.6 5L19 11.4C19.6 12 19.6 13 19 13.6L13.6 19C13 19.6 12 19.6 11.4 19L5 12.6C4.7 12.3 4.5 11.8 4.5 11.3V6.2Z" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linejoin="round"/><circle cx="8.6" cy="8.6" r="1.4" fill="currentColor"/>"#,
};

pub static ICON_CHATS: Icon = Icon {
    name: "ct-chats",
    view: 24.0,
    body: r#"<path d="M4.5 7.2C4.5 5.7 5.7 4.5 7.2 4.5H16.8C18.3 4.5 19.5 5.7 19.5 7.2V13.8C19.5 15.3 18.3 16.5 16.8 16.5H10.2L5.9 19.8V16.1C5.1 15.7 4.5 14.8 4.5 13.8V7.2Z" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linejoin="round"/>"#,
};

pub static ICON_PROFILE: Icon = Icon {
    name: "ct-profile",
    view: 24.0,
    body: r#"<circle cx="12" cy="8.2" r="3.7" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M4.8 19.5C5.6 16.3 8.5 14.3 12 14.3C15.5 14.3 18.4 16.3 19.2 19.5" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linecap="round"/>"#,
};

pub static ICON_BACK: Icon = Icon {
    name: "ct-back",
    view: 24.0,
    body: r#"<path d="M14.5 5.5L8 12L14.5 18.5" stroke="currentColor" stroke-width="2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_SEND: Icon = Icon {
    name: "ct-send",
    view: 24.0,
    body: r#"<path d="M12 19V5.5M6 11.5L12 5.5L18 11.5" stroke="currentColor" stroke-width="2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_PLUS: Icon = Icon {
    name: "ct-plus",
    view: 24.0,
    body: r#"<path d="M12 5V19M5 12H19" stroke="currentColor" stroke-width="1.9" fill="none" stroke-linecap="round"/>"#,
};

pub static ICON_CHEVRON_RIGHT: Icon = Icon {
    name: "ct-chevron-right",
    view: 24.0,
    body: r#"<path d="M9.5 5.5L16 12L9.5 18.5" stroke="currentColor" stroke-width="1.9" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_CHECK: Icon = Icon {
    name: "ct-check",
    view: 24.0,
    body: r#"<path d="M5 12.5L10 17.5L19 7" stroke="currentColor" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

// Radar sweep: a soft filled wedge, rotated by the caller.

pub static ICON_SWEEP: Icon = Icon {
    name: "ct-sweep",
    view: 240.0,
    body: r#"<path d="M120 120 L120 12 A108 108 0 0 1 200 50 Z" fill="currentColor" fill-opacity="0.18"/>"#,
};
