//! Unicode-aware text inspection. Pure functions over `&str`: no assumptions
//! about one country's alphabet, no lossy transformations.

use std::collections::BTreeSet;

/// Writing systems we can tell apart cheaply. Used to signal suspicious
/// mixed-script content, never to reject a legitimate multilingual name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Script {
    Latin,
    Cyrillic,
    Greek,
    Armenian,
    Hebrew,
    Arabic,
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Thai,
    Lao,
    Myanmar,
    Georgian,
    Ethiopic,
    Hangul,
    Han,
    Hiragana,
    Katakana,
    Other,
}

impl Script {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Latin => "latin",
            Self::Cyrillic => "cyrillic",
            Self::Greek => "greek",
            Self::Armenian => "armenian",
            Self::Hebrew => "hebrew",
            Self::Arabic => "arabic",
            Self::Devanagari => "devanagari",
            Self::Bengali => "bengali",
            Self::Gurmukhi => "gurmukhi",
            Self::Gujarati => "gujarati",
            Self::Tamil => "tamil",
            Self::Telugu => "telugu",
            Self::Kannada => "kannada",
            Self::Malayalam => "malayalam",
            Self::Thai => "thai",
            Self::Lao => "lao",
            Self::Myanmar => "myanmar",
            Self::Georgian => "georgian",
            Self::Ethiopic => "ethiopic",
            Self::Hangul => "hangul",
            Self::Han => "han",
            Self::Hiragana => "hiragana",
            Self::Katakana => "katakana",
            Self::Other => "other",
        }
    }
}

pub fn script_of(c: char) -> Option<Script> {
    if !c.is_alphabetic() {
        return None;
    }
    let cp = c as u32;
    let script = match cp {
        0x0041..=0x005A
        | 0x0061..=0x007A
        | 0x00C0..=0x024F
        | 0x1E00..=0x1EFF
        | 0x2C60..=0x2C7F
        | 0xA720..=0xA7FF => Script::Latin,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => Script::Greek,
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Script::Cyrillic,
        0x0530..=0x058F => Script::Armenian,
        0x0590..=0x05FF => Script::Hebrew,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Script::Arabic
        }
        0x0900..=0x097F => Script::Devanagari,
        0x0980..=0x09FF => Script::Bengali,
        0x0A00..=0x0A7F => Script::Gurmukhi,
        0x0A80..=0x0AFF => Script::Gujarati,
        0x0B80..=0x0BFF => Script::Tamil,
        0x0C00..=0x0C7F => Script::Telugu,
        0x0C80..=0x0CFF => Script::Kannada,
        0x0D00..=0x0D7F => Script::Malayalam,
        0x0E00..=0x0E7F => Script::Thai,
        0x0E80..=0x0EFF => Script::Lao,
        0x1000..=0x109F => Script::Myanmar,
        0x10A0..=0x10FF => Script::Georgian,
        0x1200..=0x137F => Script::Ethiopic,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Script::Hangul,
        0x3040..=0x309F => Script::Hiragana,
        0x30A0..=0x30FF | 0x31F0..=0x31FF => Script::Katakana,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => Script::Han,
        _ => Script::Other,
    };
    Some(script)
}

/// Every script that has at least one letter in `value`.
pub fn scripts(value: &str) -> BTreeSet<Script> {
    value.chars().filter_map(script_of).collect()
}

pub fn char_count(value: &str) -> usize {
    value.chars().count()
}

/// Collapse every run of Unicode whitespace into one space and trim. Used for
/// single-line fields (names, device labels); it never reorders or rewrites
/// non-whitespace characters.
pub fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Canonical line endings, keeping every other character untouched.
pub fn normalize_newlines(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn has_letter(value: &str) -> bool {
    value.chars().any(char::is_alphabetic)
}

pub fn is_digits_only(value: &str) -> bool {
    let mut any = false;
    for c in value.chars() {
        if c.is_ascii_digit() {
            any = true;
        } else if !c.is_whitespace() && !matches!(c, '+' | '-' | '(' | ')' | '.') {
            return false;
        }
    }
    any
}

/// C0/C1 controls (and NUL). Newlines and tabs are only allowed when the field
/// is multiline.
pub fn has_disallowed_control(value: &str, allow_newlines: bool) -> bool {
    value.chars().any(|c| {
        if c == '\n' || c == '\t' {
            !allow_newlines
        } else {
            c.is_control()
        }
    })
}

/// Bidi overrides/isolates and other formatting controls that can reorder how
/// text is displayed (the "Trojan Source" class of attack).
pub fn has_bidi_control(value: &str) -> bool {
    value.chars().any(|c| {
        matches!(c,
            '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}')
    })
}

pub fn zero_width_count(value: &str) -> usize {
    value
        .chars()
        .filter(|c| {
            matches!(
                c,
                '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}'
            )
        })
        .count()
}

/// The longest run of one repeated character.
pub fn max_char_run(value: &str) -> usize {
    let mut best = 0;
    let mut current = 0;
    let mut previous: Option<char> = None;
    for c in value.chars() {
        if Some(c) == previous {
            current += 1;
        } else {
            current = 1;
            previous = Some(c);
        }
        best = best.max(current);
    }
    best
}

pub fn is_emoji(c: char) -> bool {
    let cp = c as u32;
    matches!(cp,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF
        | 0x2190..=0x21FF | 0xFE0F | 0x20E3)
}

/// True when the text contains nothing but emoji, whitespace and variation
/// selectors.
pub fn is_emoji_only(value: &str) -> bool {
    let mut any = false;
    for c in value.chars() {
        if is_emoji(c) {
            any = true;
        } else if matches!(c, '\u{200D}' | '\u{FE0E}' | '\u{FE0F}') {
            // Joiners and variation selectors are part of emoji sequences.
            continue;
        } else if !c.is_whitespace() {
            return false;
        }
    }
    any
}

/// Tag-like markup: `<tag ...>` / `</tag>`.
pub fn contains_markup(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'<' {
            let rest = &value[index + 1..];
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            let mut chars = rest.chars();
            if let Some(first) = chars.next() {
                if first.is_ascii_alphabetic() {
                    let name_len = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
                        .count();
                    let after = &rest[name_len..];
                    // A single uppercase letter in angle brackets is a generic
                    // type (Vec<T>), not a tag.
                    let looks_generic = name_len == 1
                        && rest.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    if !looks_generic
                        && (after.trim_start().starts_with('>') || after.contains('>'))
                    {
                        return true;
                    }
                }
            }
        }
        index += 1;
    }
    false
}

/// Markup that is actively dangerous in a plain-text field: script-bearing
/// tags and inline event handlers. A literal `<3` or a code sample such as
/// `Vec<T>` is not flagged.
pub fn contains_dangerous_markup(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    const DANGEROUS: &[&str] = &[
        "<script",
        "</script",
        "<iframe",
        "<object",
        "<embed",
        "<svg",
        "<style",
        "<link",
        "<meta",
        "javascript:",
        "vbscript:",
        "data:text/html",
        "data:application/javascript",
        "onerror=",
        "onload=",
        "onclick=",
        "onmouseover=",
        "onfocus=",
    ];
    DANGEROUS.iter().any(|needle| lower.contains(needle))
}

/// A token that looks like a web address (scheme or a known-ish TLD).
pub fn contains_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("http://") || lower.contains("https://") || lower.contains("www.") {
        return true;
    }
    lower.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '"' | '\'' | ',' | ';'
            )
        });
        let Some((_, tld)) = token.rsplit_once('.') else {
            return false;
        };
        let tld = tld.split('/').next().unwrap_or(tld);
        if !(2..=6).contains(&tld.len()) || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
            return false;
        }
        // IP addresses and decimal versions are not URLs.
        if token
            .split('.')
            .all(|label| label.chars().all(|c| c.is_ascii_digit()))
        {
            return false;
        }
        const COMMON_TLDS: &[&str] = &[
            "com", "org", "net", "edu", "gov", "io", "dev", "app", "co", "xyz", "info", "biz",
            "me", "tv", "link", "site", "online", "store", "club", "live", "social", "gg", "ly",
            "to", "sh", "fm", "ai", "so", "in", "us", "uk", "ca", "au", "de", "fr", "es", "it",
            "nl", "br", "ru", "cn", "jp", "kr", "sg", "hk", "ph", "id", "my", "th", "vn", "pk",
            "bd", "ng", "ke", "za", "gh", "eg", "ma", "mx", "ar", "tr", "ae", "sa", "il", "ir",
            "ch", "se", "no", "dk", "fi", "pl", "pt", "be", "at", "cz", "gr", "hu", "ro", "ua",
        ];
        COMMON_TLDS.contains(&tld)
    })
}

/// A token shaped like an email address.
pub fn contains_email(value: &str) -> bool {
    value.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '"' | '\'' | ',' | ';' | ':'
            )
        });
        match token.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty()
                    && domain.contains('.')
                    && domain
                        .rsplit_once('.')
                        .map(|(_, tld)| {
                            tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
                        })
                        .unwrap_or(false)
            }
            None => false,
        }
    })
}

/// Digits arranged like a phone number: at least seven digits and mostly
/// digits/separators.
pub fn contains_phone_like(value: &str) -> bool {
    let trimmed = value.trim();
    let mut digits = 0usize;
    let mut other = 0usize;
    for c in trimmed.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if !matches!(c, '+' | '-' | '(' | ')' | '.' | ' ') {
            other += 1;
        }
    }
    if digits < 7 {
        return false;
    }
    // A sentence that happens to contain a year and a house number is not a
    // phone number: the digits must dominate.
    other * 2 <= digits + other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_scripts_without_rejecting_mixes() {
        assert!(scripts("Aria").contains(&Script::Latin));
        assert!(scripts("山田").contains(&Script::Han));
        assert!(scripts("মিতা").contains(&Script::Bengali));
        assert!(scripts("محمّد").contains(&Script::Arabic));
        assert!(scripts("Aria 山田").contains(&Script::Latin));
        assert!(scripts("Aria 山田").contains(&Script::Han));
        assert!(scripts("123").is_empty());
    }

    #[test]
    fn controls_bidi_and_zero_width() {
        assert!(has_disallowed_control("bad\u{0}name", false));
        assert!(!has_disallowed_control("two\nlines", true));
        assert!(has_disallowed_control("two\nlines", false));
        assert!(has_bidi_control("abc\u{202E}def"));
        assert!(!has_bidi_control("abc def"));
        assert_eq!(zero_width_count("a\u{200D}b\u{200D}c"), 2);
        assert_eq!(max_char_run("aaabbbbb"), 5);
    }

    #[test]
    fn markup_detection_is_conservative() {
        assert!(contains_markup("<b>bold</b>"));
        assert!(contains_markup("<script>alert(1)</script>"));
        assert!(!contains_markup("i <3 you"));
        assert!(!contains_markup("Vec<T>"));
        assert!(contains_dangerous_markup("<script>alert(1)</script>"));
        assert!(contains_dangerous_markup("javascript:alert(1)"));
        assert!(!contains_dangerous_markup("i <3 you"));
    }

    #[test]
    fn url_email_phone_heuristics() {
        assert!(contains_url("see https://example.com/x"));
        assert!(contains_url("go to example.com"));
        assert!(!contains_url("St. John"));
        assert!(!contains_url("version 3.5"));
        assert!(!contains_url("192.168.1.1"));
        assert!(contains_email("mail me at a@b.co"));
        assert!(!contains_email("a @ b"));
        assert!(contains_phone_like("+1 555 010 9999"));
        assert!(contains_phone_like("9876543210"));
        assert!(!contains_phone_like("I was born in 1990 in room 12"));
    }

    #[test]
    fn whitespace_helpers_keep_content() {
        assert_eq!(collapse_whitespace("  Aria   Lovelace "), "Aria Lovelace");
        assert_eq!(normalize_newlines("a\r\nb\rc"), "a\nb\nc");
        assert_eq!(char_count("héllo"), 5);
    }

    #[test]
    fn emoji_helpers() {
        assert!(is_emoji_only("👍🏽"));
        assert!(is_emoji_only("❤️"));
        assert!(!is_emoji_only("hi 👍"));
        assert!(!is_emoji_only(""));
    }
}
