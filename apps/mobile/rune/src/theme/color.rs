//! Colour parsing, contrast and perceptual helpers for the theme engine.
//!
//! Theme tokens are authored as six-digit sRGB HEX strings. Rune's [`Color`]
//! stores linear sRGB, so everything here converts at the edge: parsing
//! decodes sRGB into linear light, formatting encodes it back.

use rune::theme::srgb_encode;
use rune::Color;

/// The shortest contrast the app allows for reading copy.
pub const READABLE: f32 = 4.5;
/// Body text aims higher than the minimum.
pub const COMFORTABLE: f32 = 7.0;
/// Large text, icons and meaningful graphics only need this.
pub const GRAPHIC: f32 = 3.0;

/// Parse a six-digit sRGB HEX colour, with or without a leading `#`.
///
/// Anything shorter, longer (including eight-digit alpha codes) or holding a
/// non-hex character is rejected: a theme token is always opaque.
pub fn parse_hex(input: &str) -> Option<Color> {
    let raw = input.trim();
    let digits = raw.strip_prefix('#').unwrap_or(raw);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(Color::srgb(value))
}

/// `input` as the canonical `#RRGGBB` form, or `None` when it is not a valid
/// six-digit HEX colour.
pub fn normalize_hex(input: &str) -> Option<String> {
    parse_hex(input).map(to_hex)
}

/// Format a colour as an opaque uppercase `#RRGGBB`.
pub fn to_hex(color: Color) -> String {
    // Color::hex prints #rrggbbaa; tokens are opaque, so drop the alpha pair.
    let full = Color { a: 1.0, ..color }.hex();
    full[..7].to_ascii_uppercase()
}

/// WCAG relative-luminance contrast between two opaque colours.
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Black or white, whichever reads better on `background`. One of the two
/// always reaches at least 4.58:1, so any accent gets an AA foreground.
pub fn best_ink(background: Color) -> Color {
    let black = contrast_ratio(Color::BLACK, background);
    let white = contrast_ratio(Color::WHITE, background);
    if black >= white {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// `foreground` adjusted toward black or white until it reaches `minimum`
/// against every background, or the best it can do when no colour can.
///
/// Colours that already pass are returned untouched.
pub fn readable_on(foreground: Color, backgrounds: &[Color], minimum: f32) -> Color {
    let worst = |c: Color| {
        backgrounds
            .iter()
            .map(|bg| contrast_ratio(c, *bg))
            .fold(f32::INFINITY, f32::min)
    };
    let current = worst(foreground);
    if current >= minimum || backgrounds.is_empty() {
        return foreground;
    }
    let mut best = foreground;
    let mut best_ratio = current;
    // Mixing in linear light is monotonic per channel, but with backgrounds on
    // both sides of the foreground the minimum is not, so sample the ramp.
    for target in [Color::BLACK, Color::WHITE] {
        for step in 0..=64 {
            let t = step as f32 / 64.0;
            let candidate = foreground.mix(target, t);
            let ratio = worst(candidate);
            if ratio >= minimum {
                return candidate;
            }
            if ratio > best_ratio {
                best_ratio = ratio;
                best = candidate;
            }
        }
    }
    best
}

/// `color` when it stays perceptually clear of every other colour, else
/// `fallback`. Used so a custom theme can never make success and danger read
/// as the same signal.
pub fn distinct_or(color: Color, others: &[Color], minimum: f32, fallback: Color) -> Color {
    let clear = others
        .iter()
        .all(|other| oklab_distance(color, *other) >= minimum);
    if clear {
        color
    } else {
        fallback
    }
}

/// Euclidean distance in OKLab, roughly 0..1 for sRGB. ~0.05 is a subtle
/// difference, ~0.15 is clearly distinct, ~0.3 is a different colour family.
pub fn oklab_distance(a: Color, b: Color) -> f32 {
    let [l1, a1, b1, _] = a.to_oklab();
    let [l2, a2, b2, _] = b.to_oklab();
    let (dl, da, db) = (l1 - l2, a1 - a2, b1 - b2);
    (dl * dl + da * da + db * db).sqrt()
}

/// Move `color` toward `target` by `t` in linear light.
pub fn mix(color: Color, target: Color, t: f32) -> Color {
    color.mix(target, t.clamp(0.0, 1.0))
}

/// The same colour at `alpha`.
pub fn with_alpha(color: Color, alpha: f32) -> Color {
    color.alpha(alpha.clamp(0.0, 1.0))
}

/// A hue/saturation/value colour for the visual picker. Hue is degrees
/// `0..360`, saturation and value are `0..1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

impl Hsv {
    pub fn from_color(color: Color) -> Hsv {
        let r = srgb_encode(color.r);
        let g = srgb_encode(color.g);
        let b = srgb_encode(color.b);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta <= f32::EPSILON {
            0.0
        } else if max == r {
            60.0 * (((g - b) / delta) % 6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        Hsv {
            h: if h < 0.0 { h + 360.0 } else { h },
            s: if max <= 0.0 { 0.0 } else { delta / max },
            v: max,
        }
    }

    pub fn to_color(self) -> Color {
        let h = self.h.rem_euclid(360.0);
        let s = self.s.clamp(0.0, 1.0);
        let v = self.v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let byte = |channel: f32| ((channel + m).clamp(0.0, 1.0) * 255.0).round() as u8;
        Color::srgb_u8(byte(r), byte(g), byte(b))
    }

    /// The fully saturated, fully bright version of this hue (the picker's
    /// square base).
    pub fn hue_color(self) -> Color {
        Hsv {
            h: self.h,
            s: 1.0,
            v: 1.0,
        }
        .to_color()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(value: &str) -> Color {
        parse_hex(value).expect("valid hex")
    }

    #[test]
    fn six_digit_hex_parses_with_or_without_a_hash() {
        assert_eq!(parse_hex("#3366FF"), parse_hex("3366ff"));
        assert_eq!(normalize_hex("  #0a0a0c ").as_deref(), Some("#0A0A0C"));
        assert_eq!(to_hex(hex("#3366FF")), "#3366FF");
    }

    #[test]
    fn malformed_hex_is_rejected() {
        for bad in [
            "",
            "#",
            "#12",
            "#1234",
            "#12345",
            "#1234567",
            "#12345678",
            "#GGGGGG",
            "red",
            "-12345",
            "#12 34 56",
        ] {
            assert!(parse_hex(bad).is_none(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn black_or_white_ink_is_chosen_by_contrast() {
        assert_eq!(best_ink(hex("#FFFFFF")), Color::BLACK);
        assert_eq!(best_ink(hex("#08080A")), Color::WHITE);
        // Any accent gets an AA foreground from one of the two.
        for accent in [
            "#FF2E97", "#F5B544", "#12A150", "#6E6E76", "#000000", "#FFFFFF",
        ] {
            let ink = best_ink(hex(accent));
            assert!(
                contrast_ratio(ink, hex(accent)) >= READABLE,
                "{accent} with {}",
                to_hex(ink)
            );
        }
    }

    #[test]
    fn low_contrast_text_is_lifted_to_the_floor() {
        let bg = hex("#FFFFFF");
        let grey = hex("#DDDDDD");
        assert!(contrast_ratio(grey, bg) < READABLE);
        let fixed = readable_on(grey, &[bg], READABLE);
        assert!(contrast_ratio(fixed, bg) >= READABLE);
        // Already-readable colours are untouched.
        let ink = hex("#111111");
        assert_eq!(readable_on(ink, &[bg], READABLE), ink);
    }

    #[test]
    fn readable_on_handles_backgrounds_on_both_sides() {
        let backgrounds = [hex("#000000"), hex("#FFFFFF")];
        let mid = hex("#777777");
        let fixed = readable_on(mid, &backgrounds, GRAPHIC);
        for bg in backgrounds {
            assert!(contrast_ratio(fixed, bg) >= GRAPHIC);
        }
    }

    #[test]
    fn hsv_round_trips_through_the_picker_representation() {
        for value in [
            "#FF0000", "#00FF00", "#0000FF", "#3366FF", "#808080", "#000000",
        ] {
            let original = hex(value);
            let round = Hsv::from_color(original).to_color();
            assert_eq!(to_hex(round), to_hex(original), "{value}");
        }
        let hsv = Hsv::from_color(hex("#3366FF"));
        assert!((hsv.h - 225.0).abs() < 1.0, "hue {}", hsv.h);
    }

    #[test]
    fn barely_different_colours_are_told_apart_for_safety() {
        let danger = hex("#EF4444");
        let success = hex("#22C55E");
        assert_eq!(distinct_or(danger, &[success], 0.15, success), danger);
        let twin = hex("#20C55C");
        assert_eq!(distinct_or(twin, &[success], 0.15, danger), danger);
    }
}
