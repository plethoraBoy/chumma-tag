//! Design tokens and shared UI building blocks.
//!
//! Two finished themes (light and dark) built from solid colours only: no
//! gradients anywhere. A restrained ink-and-porcelain palette uses periwinkle
//! for actions, warm brass for highlights, coral for danger and mint for
//! success, with Bricolage Grotesque headlines and Inter body copy.

use rune::{
    el, text, text_input, Color, Curve, Easing, El, Family, Icon, ScrollSpec, Spring,
    TextEdit, TextStyle, Transition,
};

const DISPLAY_FAMILY: Family = Family::Named("Bricolage Grotesque");

// ---------------------------------------------------------------------------
// Type scale
// ---------------------------------------------------------------------------

/// The wordmark.
pub const WORDMARK: TextStyle = TextStyle::new(19.0, 700.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 32")
    .lh(22.0)
    .tracking(-0.4);

/// The wordmark at header size.
pub const WORDMARK_SM: TextStyle = TextStyle::new(16.0, 700.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 24")
    .lh(19.0)
    .tracking(-0.3);

/// Hero headlines.
pub const DISPLAY: TextStyle = TextStyle::new(34.0, 700.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 64")
    .lh(37.0)
    .tracking(-0.9);

/// Screen titles.
pub const TITLE: TextStyle = TextStyle::new(27.0, 700.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 48")
    .lh(30.0)
    .tracking(-0.6);

/// Card and section headings.
pub const HEADING: TextStyle = TextStyle::new(19.0, 650.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 32")
    .lh(23.0)
    .tracking(-0.3);

/// Small headings inside cards.
pub const SUBHEAD: TextStyle = TextStyle::new(15.5, 650.0).lh(20.0);

/// Reading copy.
pub const BODY: TextStyle = TextStyle::new(14.5, 430.0).lh(21.5);

/// Emphasised reading copy and names.
pub const BODY_STRONG: TextStyle = TextStyle::new(14.5, 620.0).lh(20.5);

/// Secondary copy.
pub const CAPTION: TextStyle = TextStyle::new(12.5, 450.0).lh(18.5);

/// Metadata and micro labels.
pub const MICRO: TextStyle = TextStyle::new(10.5, 700.0).lh(14.0).tracking(0.8);

/// Button labels.
pub const BUTTON: TextStyle = TextStyle::new(14.5, 650.0).lh(18.0).tracking(0.1);
pub const BUTTON_SM: TextStyle = TextStyle::new(13.0, 650.0).lh(16.0).tracking(0.1);

/// Chips and pills.
pub const CHIP: TextStyle = TextStyle::new(12.5, 600.0).lh(16.0).tracking(0.1);

/// Bottom navigation labels.
pub const NAV: TextStyle = TextStyle::new(10.5, 620.0).lh(13.0).tracking(0.2);

/// Text fields.
pub const INPUT: TextStyle = TextStyle::new(14.5, 450.0).lh(20.0);

/// One-time-code digits: big, tracked out like a pincode pad.
pub const CODE: TextStyle = TextStyle::new(26.0, 600.0).lh(32.0).tracking(12.0);

/// Safety numbers need to be read out loud digit by digit.
pub const NUMERIC: TextStyle = TextStyle::new(13.0, 620.0).lh(19.0).tracking(1.1);

/// Emergency phone numbers.
pub const NUMERAL: TextStyle = TextStyle::new(26.0, 700.0)
    .family(DISPLAY_FAMILY)
    .variations("'opsz' 32")
    .lh(28.0)
    .tracking(-0.5);

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

/// ChummaTag's semantic colours for one appearance. Solid colours only.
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
    /// Bright butter highlight, always paired with dark ink.
    pub butter: Color,
    pub on_butter: Color,
    /// Danger red used for destructive actions and errors.
    pub coral: Color,
    pub coral_soft: Color,
    /// Success green.
    pub mint: Color,
    pub mint_soft: Color,
    pub border: Color,
    pub border_strong: Color,
    pub shadow: Color,
    // Solid pastel sticker colours for avatars and illustrations.
    pub lilac: Color,
    pub peach: Color,
    pub mint_fill: Color,
    pub on_pastel: Color,
}

pub fn palette(dark: bool) -> Palette {
    let pastels = (
        Color::srgb(0xD9DDF4),
        Color::srgb(0xEED7C8),
        Color::srgb(0xCCE7DA),
        Color::srgb(0x1D2537),
    );
    if dark {
        Palette {
            dark,
            bg: Color::srgb(0x090D15),
            surface: Color::srgb(0x131B29),
            surface_alt: Color::srgb(0x1A2638),
            input: Color::srgb(0x101724),
            text: Color::srgb(0xF4F6FB),
            muted: Color::srgb(0xA5B2C7),
            faint: Color::srgb(0x7D8AA2),
            brand: Color::srgb(0x9FB3FF),
            on_brand: Color::srgb(0x111A32),
            butter: Color::srgb(0xE9CA82),
            on_butter: Color::srgb(0x211A0A),
            coral: Color::srgb(0xF08F94),
            coral_soft: Color::srgba(0xF08F9420),
            mint: Color::srgb(0x6DD7B0),
            mint_soft: Color::srgba(0x6DD7B01F),
            border: Color::srgb(0x29374D),
            border_strong: Color::srgb(0x3D4E69),
            shadow: Color::srgba(0x0000004D),
            lilac: pastels.0,
            peach: pastels.1,
            mint_fill: pastels.2,
            on_pastel: pastels.3,
        }
    } else {
        Palette {
            dark,
            bg: Color::srgb(0xF5F7FB),
            surface: Color::srgb(0xFFFFFF),
            surface_alt: Color::srgb(0xEDF1F7),
            input: Color::srgb(0xF5F7FC),
            text: Color::srgb(0x141B2A),
            muted: Color::srgb(0x57647B),
            faint: Color::srgb(0x7A879C),
            brand: Color::srgb(0x344FAE),
            on_brand: Color::srgb(0xFFFFFF),
            butter: Color::srgb(0xF0D798),
            on_butter: Color::srgb(0x34270D),
            coral: Color::srgb(0xC84C5A),
            coral_soft: Color::srgba(0xC84C5A14),
            mint: Color::srgb(0x0D8762),
            mint_soft: Color::srgba(0x0D876218),
            border: Color::srgb(0xE1E7F0),
            border_strong: Color::srgb(0xC8D2E1),
            shadow: Color::srgba(0x141C3012),
            lilac: pastels.0,
            peach: pastels.1,
            mint_fill: pastels.2,
            on_pastel: pastels.3,
        }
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
    text(value.as_ref()).font(DISPLAY).color(p.text).wrap().w_full()
}

pub fn title(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(TITLE).color(p.text).wrap().w_full()
}

pub fn heading(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(HEADING).color(p.text).wrap()
}

pub fn body(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(BODY).color(p.text).wrap().w_full()
}

pub fn caption(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(CAPTION).color(p.muted).wrap()
}

pub fn micro(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(MICRO).color(p.faint).wrap()
}

/// Uppercase tracked label for groups of controls.
pub fn eyebrow(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref().to_uppercase())
        .font(MICRO)
        .color(p.faint)
        .wrap()
}

/// A faint caption-sized row of type tokens for compact metadata.
pub fn metadata(value: impl AsRef<str>, p: &Palette) -> El {
    text(value.as_ref()).font(MICRO).color(p.faint)
}

// ---------------------------------------------------------------------------
// Surfaces
// ---------------------------------------------------------------------------

/// A full-width solid card.
pub fn card(key: &str, p: &Palette) -> El {
    rune::col()
        .key(key.to_string())
        .w_full()
        .padding(18.0)
        .radius(18.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .shadow(10.0, 28.0, p.shadow)
        .gap(10.0)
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

/// Five-step onboarding progress; `step` is 1-based.
pub fn step_progress(step: usize, p: &Palette) -> El {
    let mut row = rune::row().w_full().gap(6.0);
    for index in 1..=5 {
        let filled = index <= step;
        row = row.child(
            el().h(4.0)
                .grow(1.0)
                .radius(2.0)
                .fill(if filled { p.brand } else { p.border_strong }),
        );
    }
    row
}

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

/// The rounded-square app mark: a solid brand tile with a plain C.
pub fn brand_mark(size: f32, p: &Palette) -> El {
    el().w(size)
        .h(size)
        .center()
        .radius(size * 0.3)
        .fill(p.brand)
        .shadow(6.0, 14.0, p.shadow)
        .continuous_corners()
        .child(
            text("C")
                .font(
                    TextStyle::new(size * 0.46, 800.0)
                        .family(DISPLAY_FAMILY)
                        .variations("'opsz' 32")
                        .lh(size * 0.52),
                )
                .color(p.on_brand),
        )
}

pub fn brand_row(p: &Palette) -> El {
    rune::row()
        .gap(10.0)
        .center_y()
        .child(brand_mark(34.0, p))
        .child(text("ChummaTag").font(WORDMARK).color(p.text))
}

/// A solid colour tile with the first letter of a name. Colours are picked
/// from the name so people in a list stay visually distinct.
pub fn avatar(name: &str, size: f32, p: &Palette) -> El {
    let initial = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string());
    let choices = [
        (p.brand, p.on_brand),
        (p.butter, p.on_butter),
        (p.lilac, p.on_pastel),
        (p.peach, p.on_pastel),
        (p.mint_fill, p.on_pastel),
    ];
    let hash = name
        .bytes()
        .fold(0u32, |acc, byte| acc.wrapping_mul(31).wrapping_add(u32::from(byte)));
    let (fill, ink) = choices[(hash as usize) % choices.len()];
    el().w(size)
        .h(size)
        .center()
        .radius(size * 0.34)
        .fill(fill)
        .continuous_corners()
        .child(
            text(initial)
                .font(TextStyle::new(size * 0.4, 750.0).lh(size * 0.46))
                .color(ink),
        )
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

/// Full-width solid primary action.
pub fn primary_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    pressable(
        el().key(key.to_string())
            .h(54.0)
            .center()
            .radius(16.0)
            .fill(p.brand)
            .shadow(8.0, 20.0, p.shadow)
            .continuous_corners()
            .child(text(label.as_ref()).font(BUTTON).color(p.on_brand)),
    )
}

/// Outlined action on a card surface.
pub fn secondary_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    pressable(
        el().key(key.to_string())
            .h(48.0)
            .px(16.0)
            .center_y()
            .center()
            .radius(14.0)
            .fill(p.surface)
            .border(1.0, p.border_strong)
            .child(text(label.as_ref()).font(BUTTON_SM).color(p.text)),
    )
}

/// A compact action for headers and rows.
pub fn small_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    pressable(
        el().key(key.to_string())
            .h(42.0)
            .px(14.0)
            .center_y()
            .center()
            .radius(13.0)
            .fill(p.surface_alt)
            .border(1.0, p.border)
            .child(text(label.as_ref()).font(BUTTON_SM).color(p.text)),
    )
}

/// A tinted red action for destructive or safety-critical steps.
pub fn danger_button(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    pressable(
        el().key(key.to_string())
            .h(48.0)
            .px(16.0)
            .center_y()
            .center()
            .radius(14.0)
            .fill(p.coral_soft)
            .border(1.0, p.coral.alpha(0.42))
            .child(text(label.as_ref()).font(BUTTON_SM).color(p.coral)),
    )
}

pub fn small_danger(label: impl AsRef<str>, key: &str, p: &Palette) -> El {
    pressable(
        el().key(key.to_string())
            .h(42.0)
            .px(14.0)
            .center_y()
            .center()
            .radius(999.0)
            .fill(p.coral_soft)
            .border(1.0, p.coral.alpha(0.38))
            .child(text(label.as_ref()).font(BUTTON_SM).color(p.coral)),
    )
}

// ---------------------------------------------------------------------------
// Small parts
// ---------------------------------------------------------------------------

pub fn chip(label: impl AsRef<str>, selected: bool, p: &Palette) -> El {
    pressable(
        el().h(40.0)
            .px(14.0)
            .center_y()
            .center()
            .radius(12.0)
            .fill(if selected { p.brand } else { p.input })
            .border(
                1.0,
                if selected {
                    p.brand
                } else {
                    p.border_strong
                },
            )
            .child(text(label.as_ref()).font(CHIP).color(if selected {
                p.on_brand
            } else {
                p.text
            })),
    )
}

/// Butter capsule for counts and statuses.
pub fn pill(label: impl AsRef<str>, p: &Palette) -> El {
    el().h(26.0)
        .px(11.0)
        .center_y()
        .center()
        .radius(999.0)
        .fill(p.butter)
        .child(text(label.as_ref()).font(MICRO).color(p.on_butter))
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

pub fn dot(color: Color) -> El {
    el().w(7.0).h(7.0).radius(999.0).fill(color)
}

pub fn banner(message: &str, error: bool, p: &Palette) -> El {
    let (fill, border, ink) = if error {
        (p.coral_soft, p.coral.alpha(0.45), p.coral)
    } else {
        (p.mint_soft, p.mint.alpha(0.38), p.text)
    };
    fade_in(
        rune::row()
            .key("banner")
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .center_y()
            .radius(14.0)
            .fill(fill)
            .border(1.0, border)
            .child(text(message).font(CAPTION).color(ink).wrap().grow(1.0)),
    )
}

/// Styled text field. Chain `.on_edit` and `.on_submit` at the call site.
pub fn field(
    edit: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    p: &Palette,
) -> El {
    let field = text_input(edit, INPUT)
        .key(key.to_string())
        .placeholder(placeholder, p.faint)
        .color(p.text)
        .h(56.0)
        .padding(14.0)
        .radius(14.0)
        .fill(p.input)
        .border(1.0, p.border_strong);
    if label.is_empty() {
        field
    } else {
        field.label(label)
    }
}

/// A taller field for bios.
pub fn field_tall(
    edit: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    p: &Palette,
) -> El {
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
        .radius(14.0)
        .fill(p.input)
        .border(1.0, p.border_strong)
        .label(label)
}

/// A settings row with a real switch. The row carries `key`; the track carries
/// `key-value`. The knob slides between ends and the track colour springs.
pub fn switch_row(label: impl AsRef<str>, value: bool, key: &str, p: &Palette) -> El {
    let knob = el()
        .w(22.0)
        .h(22.0)
        .radius(999.0)
        .fill(if value { p.on_brand } else { p.surface })
        .shadow(2.0, 5.0, p.shadow)
        .offset(if value { 20.0 } else { 0.0 }, 0.0)
        .offset_motion(Spring::SNAPPY);
    let track = rune::row()
        .key(format!("{key}-value"))
        .w(48.0)
        .h(28.0)
        .padding(3.0)
        .radius(999.0)
        .fill(if value { p.brand } else { p.surface_alt })
        .border(1.0, if value { p.brand } else { p.border_strong })
        .motion(Spring::SNAPPY)
        .center_y()
        .justify_start();
    rune::row()
        .key(key.to_string())
        .w_full()
        .min_h(56.0)
        .py(4.0)
        .gap(14.0)
        .justify_between()
        .center_y()
        .child(text(label.as_ref()).font(BODY).color(p.text).grow(1.0))
        .child(track.child(knob))
}

/// Simple empty-state block.
pub fn empty_state(title: &str, hint: &str, p: &Palette) -> El {
    card("empty", p)
        .child(text(title.to_string()).font(SUBHEAD).color(p.text).wrap())
        .child(text(hint.to_string()).font(CAPTION).color(p.muted).wrap().w_full())
}

/// The same footprint as [`empty_state`] while a request is in flight, so a
/// slow server reads as "working", not "nothing here" (Doherty Threshold).
pub fn loading_state(title: &str, hint: &str, p: &Palette) -> El {
    card("loading", p)
        .child(text(title.to_string()).font(SUBHEAD).color(p.text).wrap())
        .child(text(hint.to_string()).font(CAPTION).color(p.muted).wrap().w_full())
}

// ---------------------------------------------------------------------------
// Icons (SVG bodies drawn in the element's colour)
// ---------------------------------------------------------------------------

pub static ICON_DISCOVER: Icon = Icon {
    name: "ct-discover",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.6" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M15.7 8.3L13.4 13.4L8.3 15.7L10.6 10.6Z" fill="currentColor"/>"#,
};

pub static ICON_MATCHES: Icon = Icon {
    name: "ct-matches",
    view: 24.0,
    body: r#"<path d="M12 20.1C8.3 17.5 4.2 14.2 4.2 10C4.2 7.3 6.2 5.3 8.6 5.3C10.1 5.3 11.3 6 12 7.1C12.7 6 13.9 5.3 15.4 5.3C17.8 5.3 19.8 7.3 19.8 10C19.8 14.2 15.7 17.5 12 20.1Z" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linejoin="round"/>"#,
};

pub static ICON_CHATS: Icon = Icon {
    name: "ct-chats",
    view: 24.0,
    body: r#"<path d="M4.6 6.6C4.6 5.4 5.5 4.5 6.7 4.5H17.3C18.5 4.5 19.4 5.4 19.4 6.6V14.3C19.4 15.5 18.5 16.4 17.3 16.4H9.6L5.7 19.8V16.3C5 16 4.6 15.3 4.6 14.5Z" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linejoin="round"/><circle cx="9" cy="10.4" r="1.05" fill="currentColor"/><circle cx="12.5" cy="10.4" r="1.05" fill="currentColor"/><circle cx="16" cy="10.4" r="1.05" fill="currentColor"/>"#,
};

pub static ICON_ARROW_RIGHT: Icon = Icon {
    name: "ct-arrow-right",
    view: 24.0,
    body: r#"<path d="M5 12H19M12 5L19 12L12 19" stroke="currentColor" stroke-width="1.9" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_PROFILE: Icon = Icon {
    name: "ct-profile",
    view: 24.0,
    body: r#"<circle cx="12" cy="8.3" r="3.6" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M4.9 19.4C5.7 16.3 8.5 14.3 12 14.3C15.5 14.3 18.3 16.3 19.1 19.4" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linecap="round"/>"#,
};

pub static ICON_SUN: Icon = Icon {
    name: "ct-sun",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.75" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M8 1.75V3M8 13V14.25M1.75 8H3M13 8H14.25M3.6 3.6L4.45 4.45M11.55 11.55L12.4 12.4M3.6 12.4L4.45 11.55M11.55 4.45L12.4 3.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static ICON_MOON: Icon = Icon {
    name: "ct-moon",
    view: 16.0,
    body: r#"<path d="M13.25 9.5A5.5 5.5 0 0 1 6.5 2.75A5.5 5.5 0 1 0 13.25 9.5Z" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linejoin="round"/>"#,
};

pub static ICON_SPARK: Icon = Icon {
    name: "ct-spark",
    view: 16.0,
    body: r#"<path d="M8 1.5C8.8 5 11 7.2 14.5 8C11 8.8 8.8 11 8 14.5C7.2 11 5 8.8 1.5 8C5 7.2 7.2 5 8 1.5Z" fill="currentColor"/>"#,
};
