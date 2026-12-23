//! The ready-made themes.
//!
//! Each preset is a coordinated pair of palettes (light and dark), not a
//! single accent swap: grounds, surfaces, text, lines, navigation and status
//! colours are all chosen together. A seed describes the colours that give a
//! preset its character; the rest of the tokens are derived from them so the
//! palette always stays internally consistent.

use std::sync::OnceLock;

use crate::theme::color::{mix, readable_on, to_hex, READABLE};
use crate::theme::tokens::ThemeTokens;
use rune::Color;

/// A preset's identity and both appearances.
#[derive(Clone, Debug)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub tagline: &'static str,
    pub light: ThemeTokens,
    pub dark: ThemeTokens,
}

pub const CLASSIC: &str = "classic";

/// The colours that give a preset its character; everything else is derived.
struct Seed {
    dark: bool,
    bg: u32,
    surface: u32,
    text: u32,
    brand: u32,
    success: u32,
    warning: u32,
    danger: u32,
    info: u32,
    nav_bg: Option<u32>,
    icon: Option<u32>,
}

fn seed_color(value: u32) -> Color {
    Color::srgb(value)
}

fn build(seed: Seed) -> ThemeTokens {
    let bg = seed_color(seed.bg);
    let surface = seed_color(seed.surface);
    let text = seed_color(seed.text);
    let brand = seed_color(seed.brand);
    let surfaces = [bg, surface];

    let surface_alt = mix(surface, text, if seed.dark { 0.09 } else { 0.06 });
    let input = mix(surface, bg, 0.55);
    // Supporting copy keeps at least AA on both the ground and cards.
    let muted = readable_on(mix(text, bg, 0.32), &surfaces, READABLE);
    let faint = readable_on(mix(text, bg, 0.45), &surfaces, READABLE);
    let border = mix(surface, text, if seed.dark { 0.14 } else { 0.12 });
    let nav_bg = seed.nav_bg.map(seed_color).unwrap_or(surface);
    let nav_inactive = readable_on(mix(text, nav_bg, 0.28), &[nav_bg], READABLE);
    let icon = seed.icon.map(seed_color).unwrap_or(text);

    ThemeTokens {
        bg: to_hex(bg),
        surface: to_hex(surface),
        surface_alt: to_hex(surface_alt),
        input: to_hex(input),
        text: to_hex(text),
        muted: to_hex(muted),
        faint: to_hex(faint),
        border: to_hex(border),
        brand: to_hex(brand),
        icon: to_hex(icon),
        nav_bg: to_hex(nav_bg),
        nav_active: to_hex(brand),
        nav_inactive: to_hex(nav_inactive),
        success: to_hex(seed_color(seed.success)),
        warning: to_hex(seed_color(seed.warning)),
        danger: to_hex(seed_color(seed.danger)),
        info: to_hex(seed_color(seed.info)),
    }
}

fn pair(light: Seed, dark: Seed) -> (ThemeTokens, ThemeTokens) {
    (build(light), build(dark))
}

fn define(
    id: &'static str,
    name: &'static str,
    tagline: &'static str,
    (light, dark): (ThemeTokens, ThemeTokens),
) -> Preset {
    Preset {
        id,
        name,
        tagline,
        light,
        dark,
    }
}

fn all() -> Vec<Preset> {
    let mut list = vec![Preset {
        id: CLASSIC,
        name: "Classic",
        tagline: "The original ink and paper.",
        light: ThemeTokens::fallback(false),
        dark: ThemeTokens::fallback(true),
    }];

    list.push(define(
        "midnight",
        "Midnight",
        "Deep navy with a cool glow.",
        pair(
            Seed {
                dark: false,
                bg: 0xF2F5FC,
                surface: 0xFFFFFF,
                text: 0x0B1226,
                brand: 0x3355C8,
                success: 0x128A3E,
                warning: 0xB45309,
                danger: 0xD63A54,
                info: 0x1D6FD8,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x060A16,
                surface: 0x101A30,
                text: 0xE8EEFF,
                brand: 0x8FB3FF,
                success: 0x4ADE80,
                warning: 0xFBBF24,
                danger: 0xFB7185,
                info: 0x60A5FA,
                nav_bg: Some(0x0C1426),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "ocean",
        "Ocean",
        "Teal water and soft foam.",
        pair(
            Seed {
                dark: false,
                bg: 0xEFF8FA,
                surface: 0xFFFFFF,
                text: 0x062A33,
                brand: 0x0B7C77,
                success: 0x0E8A5F,
                warning: 0xB45309,
                danger: 0xD14343,
                info: 0x0B74B8,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x03121A,
                surface: 0x0B2230,
                text: 0xE6F7FF,
                brand: 0x3DD6D0,
                success: 0x34D399,
                warning: 0xFBBF24,
                danger: 0xFF7A7A,
                info: 0x38BDF8,
                nav_bg: Some(0x071A24),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "forest",
        "Forest",
        "Moss, leaf and bark.",
        pair(
            Seed {
                dark: false,
                bg: 0xF0F6F0,
                surface: 0xFFFFFF,
                text: 0x0C2212,
                brand: 0x226B33,
                success: 0x1B7A34,
                warning: 0x9A6B12,
                danger: 0xC23B45,
                info: 0x1B7C86,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x06120A,
                surface: 0x12261A,
                text: 0xECF7EE,
                brand: 0x7BD88F,
                success: 0x4ADE80,
                warning: 0xE5C07B,
                danger: 0xE06C75,
                info: 0x56B6C2,
                nav_bg: Some(0x0A1A10),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "sunset",
        "Sunset",
        "Warm ember before the night.",
        pair(
            Seed {
                dark: false,
                bg: 0xFBF1EB,
                surface: 0xFFFFFF,
                text: 0x2A1208,
                brand: 0xC2410C,
                success: 0x15803D,
                warning: 0xA16207,
                danger: 0xC81E45,
                info: 0x0369A1,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x180A0D,
                surface: 0x2A1216,
                text: 0xFFF1E8,
                brand: 0xFF8A5C,
                success: 0x4ADE80,
                warning: 0xFFC857,
                danger: 0xFF5C7A,
                info: 0x7DD3FC,
                nav_bg: Some(0x210D12),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "rose",
        "Rose",
        "Blush and berry.",
        pair(
            Seed {
                dark: false,
                bg: 0xFBF0F5,
                surface: 0xFFFFFF,
                text: 0x2A0A17,
                brand: 0xBE185D,
                success: 0x15803D,
                warning: 0xA16207,
                danger: 0xBE123C,
                info: 0x1D4ED8,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x160A10,
                surface: 0x251019,
                text: 0xFFEFF5,
                brand: 0xF472B6,
                success: 0x4ADE80,
                warning: 0xFBBF24,
                danger: 0xFB7185,
                info: 0x60A5FA,
                nav_bg: Some(0x1D0C14),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "violet",
        "Violet",
        "A quiet purple haze.",
        pair(
            Seed {
                dark: false,
                bg: 0xF5F1FB,
                surface: 0xFFFFFF,
                text: 0x1D1033,
                brand: 0x6D28D9,
                success: 0x15803D,
                warning: 0xA16207,
                danger: 0xBE123C,
                info: 0x0369A1,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x0E0817,
                surface: 0x1B1129,
                text: 0xF3EDFF,
                brand: 0xB794F6,
                success: 0x4ADE80,
                warning: 0xF6C177,
                danger: 0xFB7185,
                info: 0x7DD3FC,
                nav_bg: Some(0x140C1F),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "amber",
        "Amber",
        "Golden hour, all day.",
        pair(
            Seed {
                dark: false,
                bg: 0xFBF5EA,
                surface: 0xFFFFFF,
                text: 0x2A1D05,
                brand: 0xA16207,
                success: 0x15803D,
                warning: 0xB45309,
                danger: 0xC53030,
                info: 0x0369A1,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x150E04,
                surface: 0x261A08,
                text: 0xFFF6E5,
                brand: 0xF5B544,
                success: 0x4ADE80,
                warning: 0xFFD166,
                danger: 0xFF6B6B,
                info: 0x5BC0EB,
                nav_bg: Some(0x1D1306),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "nord",
        "Nord",
        "Cool arctic calm.",
        pair(
            Seed {
                dark: false,
                bg: 0xECEFF4,
                surface: 0xFFFFFF,
                text: 0x2E3440,
                brand: 0x5E81AC,
                success: 0x4C7A34,
                warning: 0x8A6D1D,
                danger: 0xA33844,
                info: 0x4C6A92,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x0B1015,
                surface: 0x1B222C,
                text: 0xECEFF4,
                brand: 0x88C0D0,
                success: 0xA3BE8C,
                warning: 0xEBCB8B,
                danger: 0xBF616A,
                info: 0x81A1C1,
                nav_bg: Some(0x121820),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "cyberpunk",
        "Cyberpunk",
        "Neon after midnight.",
        pair(
            Seed {
                dark: false,
                bg: 0xF4F0FA,
                surface: 0xFFFFFF,
                text: 0x170A26,
                brand: 0xC4006B,
                success: 0x007A5E,
                warning: 0x8A6D00,
                danger: 0xC40000,
                info: 0x007A8A,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x0A0014,
                surface: 0x170A26,
                text: 0xF8F0FF,
                brand: 0xFF2E97,
                success: 0x00FFC8,
                warning: 0xFFE600,
                danger: 0xFF3B30,
                info: 0x00E5FF,
                nav_bg: Some(0x12041F),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "minimal",
        "Minimal",
        "Nothing extra.",
        pair(
            Seed {
                dark: false,
                bg: 0xFAFAFA,
                surface: 0xFFFFFF,
                text: 0x111111,
                brand: 0x111111,
                success: 0x16A34A,
                warning: 0xCA8A04,
                danger: 0xDC2626,
                info: 0x2563EB,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x101011,
                surface: 0x1A1A1C,
                text: 0xFAFAFA,
                brand: 0xFAFAFA,
                success: 0x22C55E,
                warning: 0xEAB308,
                danger: 0xEF4444,
                info: 0x3B82F6,
                nav_bg: Some(0x161618),
                icon: None,
            },
        ),
    ));

    list.push(define(
        "amoled",
        "AMOLED Black",
        "True black, maximum contrast.",
        pair(
            Seed {
                dark: false,
                bg: 0xFFFFFF,
                surface: 0xF7F7F7,
                text: 0x000000,
                brand: 0x000000,
                success: 0x15803D,
                warning: 0xA16207,
                danger: 0xB91C1C,
                info: 0x1D4ED8,
                nav_bg: None,
                icon: None,
            },
            Seed {
                dark: true,
                bg: 0x000000,
                surface: 0x0A0A0A,
                text: 0xFFFFFF,
                brand: 0xFFFFFF,
                success: 0x22C55E,
                warning: 0xF59E0B,
                danger: 0xEF4444,
                info: 0x38BDF8,
                nav_bg: Some(0x000000),
                icon: None,
            },
        ),
    ));

    list
}

/// Every preset, in gallery order.
pub fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(all)
}

/// One preset by id.
pub fn preset(id: &str) -> Option<&'static Preset> {
    presets().iter().find(|preset| preset.id == id)
}

/// The theme a fresh install uses.
pub fn default_preset() -> &'static Preset {
    preset(CLASSIC).expect("classic preset")
}

/// Whether `id` names a built-in theme.
pub fn is_preset(id: &str) -> bool {
    preset(id).is_some()
}
