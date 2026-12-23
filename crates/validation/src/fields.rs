//! Field-purpose-aware validation.
//!
//! Each field purpose knows what kind of information it expects and what shape
//! legitimate content has: a name accepts international letters but not a
//! phone number, a message accepts emoji and markup-like text but not bidi
//! overrides, a language tag is BCP-47, money is integer minor units in a
//! currency the country metadata knows.

use crate::classify::{classify, ContentClass, DetectedContent, Expectation, Signals};
use crate::country::is_known_currency;
use crate::error::{ValidationCode, ValidationIssue};
use crate::text;

/// Length and presence rules for one field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldLimits {
    pub min_chars: usize,
    pub max_chars: usize,
    pub required: bool,
    pub multiline: bool,
}

impl FieldLimits {
    pub const fn required(min_chars: usize, max_chars: usize) -> Self {
        Self {
            min_chars,
            max_chars,
            required: true,
            multiline: false,
        }
    }

    pub const fn optional(max_chars: usize) -> Self {
        Self {
            min_chars: 0,
            max_chars,
            required: false,
            multiline: false,
        }
    }

    pub const fn multiline(min_chars: usize, max_chars: usize) -> Self {
        Self {
            min_chars,
            max_chars,
            required: true,
            multiline: true,
        }
    }

    pub const fn optional_multiline(max_chars: usize) -> Self {
        Self {
            min_chars: 0,
            max_chars,
            required: false,
            multiline: true,
        }
    }
}

/// What a text field is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPurpose {
    /// A person's name (trusted contact, legal-style name).
    PersonName,
    /// The public profile name.
    DisplayName,
    /// Long-form profile text.
    Bio,
    /// A chat message body.
    Message,
    /// Abuse-report details.
    ReportDetails,
    /// An appeal explanation.
    AppealExplanation,
    /// An administrator's note or restriction reason.
    AdminNote,
    /// A short device/session label.
    DeviceName,
    /// Admin-console search box.
    Search,
    /// A street/address line.
    AddressLine,
    /// Anything else that is still plain text.
    Generic,
}

impl TextPurpose {
    fn expectation(self) -> Expectation {
        match self {
            Self::PersonName | Self::DisplayName => Expectation::Name,
            Self::DeviceName => Expectation::Name,
            _ => Expectation::FreeText,
        }
    }

    fn is_name(self) -> bool {
        matches!(self, Self::PersonName | Self::DisplayName)
    }

    /// Purposes where markup is inert data: it is stored and rendered as
    /// escaped text (a conversation quoting `<script>`, an appeal explaining
    /// what someone sent, a moderator's note). It is still classified and
    /// signalled, never trusted.
    fn allows_inert_markup(self) -> bool {
        matches!(
            self,
            Self::Message
                | Self::ReportDetails
                | Self::AppealExplanation
                | Self::AdminNote
                | Self::Search
                | Self::Generic
        )
    }
}

/// A value that passed validation, with the non-fatal signals found on the way
/// (a report that contains a URL is still a valid report).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedText {
    pub value: String,
    pub signals: Signals,
}

fn issue(code: ValidationCode, message: impl Into<String>) -> ValidationIssue {
    ValidationIssue::new(code, message)
}

/// Validate plain text for a purpose. The returned value differs from the
/// input only by outer whitespace, collapsed whitespace in single-line fields,
/// and canonical line endings: never by removed or reordered content.
pub fn validate_text(
    raw: &str,
    purpose: TextPurpose,
    limits: FieldLimits,
) -> Result<ValidatedText, ValidationIssue> {
    let value = if limits.multiline {
        text::normalize_newlines(raw).trim().to_string()
    } else {
        text::collapse_whitespace(raw)
    };
    let count = text::char_count(&value);

    if value.is_empty() {
        return if limits.required {
            Err(issue(ValidationCode::Required, "this field is required"))
        } else {
            Ok(ValidatedText {
                value,
                signals: Signals::default(),
            })
        };
    }
    if count < limits.min_chars {
        return Err(issue(
            ValidationCode::TooShort,
            format!("use at least {} characters", limits.min_chars),
        ));
    }
    if count > limits.max_chars {
        return Err(issue(
            ValidationCode::TooLong,
            format!("use at most {} characters", limits.max_chars),
        ));
    }

    let classification = classify(&value, purpose.expectation());
    let signals = classification.signals;
    match classification.class {
        ContentClass::Valid => {}
        ContentClass::PotentiallyMalicious => {
            let (code, message) = match classification.detected {
                Some(DetectedContent::BidiControls) => (
                    ValidationCode::UnsafeUnicode,
                    "this text contains hidden direction controls",
                ),
                Some(DetectedContent::ControlCharacters) => (
                    ValidationCode::UnsafeUnicode,
                    "this text contains control characters",
                ),
                _ => (
                    ValidationCode::MaliciousMarkup,
                    "this text contains markup that is not allowed here",
                ),
            };
            // Active markup is inert where the value is only ever rendered as
            // escaped text; controls and bidi overrides are never inert.
            let inert = matches!(
                classification.detected,
                Some(DetectedContent::DangerousMarkup)
            ) && purpose.allows_inert_markup();
            if !inert {
                return Err(issue(code, message));
            }
        }
        ContentClass::WrongContent => {
            let what = match classification.detected {
                Some(DetectedContent::PhoneNumber) => "a phone number",
                Some(DetectedContent::EmailAddress) => "an email address",
                Some(DetectedContent::Url) => "a web address",
                Some(DetectedContent::NumericString) => "a number",
                _ => "the wrong kind of content",
            };
            return Err(issue(
                ValidationCode::WrongContentType,
                format!(
                    "this field expects a {}; it looks like {what}",
                    purpose_label(purpose)
                ),
            ));
        }
        ContentClass::Nonsensical => {
            return Err(issue(
                ValidationCode::Nonsensical,
                "this does not look like meaningful text",
            ));
        }
        ContentClass::Incomplete => {
            return Err(issue(ValidationCode::Required, "this field is required"));
        }
        ContentClass::Malformed => {
            return Err(issue(ValidationCode::InvalidFormat, "invalid text"));
        }
        ContentClass::Suspicious => {
            // Markup in a name is not a name; in free text it is just text and
            // stays accepted (it is escaped on output).
            if purpose.is_name() {
                return Err(issue(
                    ValidationCode::MaliciousMarkup,
                    "this field cannot contain markup",
                ));
            }
        }
        ContentClass::BusinessRuleViolation | ContentClass::NeedsVerification => {}
    }

    if purpose.is_name() {
        validate_name_characters(&value)?;
        if text::contains_dangerous_markup(&value) {
            return Err(issue(
                ValidationCode::MaliciousMarkup,
                "this field cannot contain markup",
            ));
        }
    }

    // Zero-width characters are legitimate inside emoji sequences and some
    // scripts, but a pile of them is a concealment trick.
    if signals.zero_width > 4 && signals.zero_width * 4 > count {
        return Err(issue(
            ValidationCode::SuspiciousContent,
            "this text is mostly hidden characters",
        ));
    }

    Ok(ValidatedText { value, signals })
}

fn purpose_label(purpose: TextPurpose) -> &'static str {
    match purpose {
        TextPurpose::PersonName | TextPurpose::DisplayName => "name",
        TextPurpose::Bio => "bio",
        TextPurpose::Message => "message",
        TextPurpose::ReportDetails => "report description",
        TextPurpose::AppealExplanation => "explanation",
        TextPurpose::AdminNote => "note",
        TextPurpose::DeviceName => "device name",
        TextPurpose::Search => "search term",
        TextPurpose::AddressLine => "address",
        TextPurpose::Generic => "value",
    }
}

/// Names may use any script's letters, combining marks, spaces and the few
/// punctuation marks real names contain. Digits are allowed only sparingly
/// ("3rd", "John Smith II" has none, but "3rd" is plausible).
fn validate_name_characters(value: &str) -> Result<(), ValidationIssue> {
    let mut digits = 0;
    for c in value.chars() {
        if c.is_alphabetic() || c.is_whitespace() || is_name_punctuation(c) {
            continue;
        }
        // Combining marks arrive as separate scalar values in decomposed input.
        if is_combining_mark(c) {
            continue;
        }
        if c.is_ascii_digit() {
            digits += 1;
            continue;
        }
        return Err(issue(
            ValidationCode::InvalidFormat,
            format!("the character {c:?} is not allowed in a name"),
        ));
    }
    if digits > 3 {
        return Err(issue(
            ValidationCode::WrongContentType,
            "this field expects a name, not a number",
        ));
    }
    Ok(())
}

fn is_name_punctuation(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2019}' | '\u{02BC}' | '-' | '\u{2010}' | '\u{2011}' | '.' | '\u{00B7}' | ','
    )
}

/// Common combining-mark ranges (Latin, Arabic, Hebrew, Indic, Thai, ...).
fn is_combining_mark(c: char) -> bool {
    let cp = c as u32;
    matches!(cp,
        0x0300..=0x036F
        | 0x0483..=0x0489
        | 0x0591..=0x05BD
        | 0x0610..=0x061A
        | 0x064B..=0x065F
        | 0x0900..=0x0903
        | 0x093A..=0x094F
        | 0x0981..=0x0983
        | 0x09BC..=0x09CD
        | 0x0A01..=0x0A03
        | 0x0B01..=0x0B03
        | 0x0C00..=0x0C04
        | 0x0D00..=0x0D03
        | 0x0E31..=0x0E3A
        | 0x0E47..=0x0E4E
        | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF
        | 0xFE20..=0xFE2F)
}

// ---------------------------------------------------------------------------
// Purpose-specific entry points
// ---------------------------------------------------------------------------

/// The public display name: 1-40 characters, a real name, not a number or a
/// link.
pub fn validate_display_name(raw: &str) -> Result<String, ValidationIssue> {
    validate_text(raw, TextPurpose::DisplayName, FieldLimits::required(1, 40))
        .map(|validated| validated.value)
}

/// A person's name with an explicit maximum length.
pub fn validate_person_name(raw: &str, max_chars: usize) -> Result<String, ValidationIssue> {
    validate_text(
        raw,
        TextPurpose::PersonName,
        FieldLimits::required(1, max_chars),
    )
    .map(|validated| validated.value)
}

/// Profile bio: optional, at most 500 characters, natural language in any
/// language and any emoji.
pub fn validate_bio(raw: &str) -> Result<String, ValidationIssue> {
    validate_text(raw, TextPurpose::Bio, FieldLimits::optional_multiline(500))
        .map(|validated| validated.value)
}

/// A chat message body: optional (encrypted messages carry no plaintext), at
/// most 4000 characters.
pub fn validate_message(raw: &str) -> Result<String, ValidationIssue> {
    validate_text(
        raw,
        TextPurpose::Message,
        FieldLimits::optional_multiline(4000),
    )
    .map(|validated| validated.value)
}

/// ASCII email address with a strict local part and domain label rules.
pub fn validate_email(raw: &str) -> Result<String, ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "enter an email address"));
    }
    if value.chars().count() > 254 {
        return Err(issue(ValidationCode::TooLong, "that email is too long"));
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(issue(
            ValidationCode::WrongContentType,
            "an email address cannot contain spaces",
        ));
    }
    let Some((local, domain)) = value.split_once('@') else {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "email addresses look like name@example.com",
        ));
    };
    if domain.contains('@') {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "an email address has exactly one @",
        ));
    }
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c))
    {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "the part before @ is not a valid mailbox name",
        ));
    }
    if !domain.is_ascii() {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "use an ASCII domain (international domains in punycode form)",
        ));
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "the domain needs a dot, like example.com",
        ));
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(issue(
                ValidationCode::InvalidFormat,
                "the email domain is not valid",
            ));
        }
    }
    let tld = labels.last().copied().unwrap_or_default();
    if tld.len() < 2 || !(tld.chars().all(|c| c.is_ascii_alphabetic()) || tld.starts_with("xn--")) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "the email domain ending is not valid",
        ));
    }
    let domain = domain.to_ascii_lowercase();
    Ok(format!("{local}@{domain}"))
}

/// Exactly six ASCII digits.
pub fn validate_otp_code(raw: &str) -> Result<String, ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "enter the code"));
    }
    let classification = classify(value, Expectation::Numeric);
    if value.len() != 6 || !value.chars().all(|c| c.is_ascii_digit()) {
        let _ = classification;
        return Err(issue(
            ValidationCode::WrongContentType,
            "the code is six digits",
        ));
    }
    Ok(value.to_string())
}

/// A BCP-47-shaped language tag, normalized for case only.
pub fn validate_language_tag(raw: &str) -> Result<String, ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "pick a language"));
    }
    if value.chars().count() > 12 {
        return Err(issue(
            ValidationCode::TooLong,
            "that language tag is too long",
        ));
    }
    let subtags: Vec<&str> = value.split('-').collect();
    let primary = subtags.first().copied().unwrap_or_default();
    if !(primary.len() == 2 || primary.len() == 3)
        || !primary.chars().all(|c| c.is_ascii_alphabetic())
    {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "use a language code like en, fr, hi or pt-BR",
        ));
    }
    for subtag in &subtags[1..] {
        if subtag.is_empty()
            || subtag.len() > 8
            || !subtag.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(issue(
                ValidationCode::InvalidFormat,
                "that language tag is not valid",
            ));
        }
    }
    let mut normalized = primary.to_ascii_lowercase();
    for subtag in &subtags[1..] {
        normalized.push('-');
        if subtag.len() == 2 && subtag.chars().all(|c| c.is_ascii_alphabetic()) {
            normalized.push_str(&subtag.to_ascii_uppercase());
        } else if subtag.len() == 4 && subtag.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut chars = subtag.chars();
            if let Some(first) = chars.next() {
                normalized.push(first.to_ascii_uppercase());
                normalized.push_str(&chars.as_str().to_ascii_lowercase());
            }
        } else if subtag.len() == 3 && subtag.chars().all(|c| c.is_ascii_digit()) {
            normalized.push_str(subtag);
        } else {
            normalized.push_str(&subtag.to_ascii_lowercase());
        }
    }
    Ok(normalized)
}

/// Reserved handles that could impersonate the platform or staff.
const RESERVED_USERNAMES: &[&str] = &[
    "admin",
    "administrator",
    "root",
    "system",
    "support",
    "help",
    "moderator",
    "mod",
    "staff",
    "official",
    "chummatag",
    "chumma",
    "security",
    "safety",
    "billing",
    "team",
    "api",
    "www",
    "me",
    "null",
    "undefined",
];

/// A handle: 3-30 lowercase ASCII letters, digits, dot, underscore or hyphen;
/// no leading/trailing/consecutive separators; not reserved or impersonating.
pub fn validate_username(raw: &str) -> Result<String, ValidationIssue> {
    let value = raw.trim().to_ascii_lowercase();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "pick a username"));
    }
    if !(3..=30).contains(&value.chars().count()) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "usernames are 3 to 30 characters",
        ));
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
    {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "usernames use letters, digits, dots, underscores and hyphens",
        ));
    }
    let first = value.chars().next().unwrap_or('a');
    let last = value.chars().last().unwrap_or('a');
    if !first.is_ascii_alphanumeric()
        || !last.is_ascii_alphanumeric()
        || value.contains("..")
        || value.contains("__")
        || value.contains("--")
        || value.contains("._")
        || value.contains("_.")
        || value.contains(".-")
        || value.contains("-.")
        || value.contains("-_")
        || value.contains("_-")
    {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "a username starts and ends with a letter or digit, with single separators",
        ));
    }
    if RESERVED_USERNAMES.contains(&value.as_str()) {
        return Err(issue(
            ValidationCode::ReservedValue,
            "that username is reserved",
        ));
    }
    // Impersonation: a reserved word as a whole segment, possibly decorated
    // with separators or trailing digits ("admin-support", "chummatag_2").
    // A word that merely starts with a reserved prefix ("melody") is fine.
    let impersonates = value.split(['.', '_', '-']).any(|segment| {
        let base = segment.trim_end_matches(|c: char| c.is_ascii_digit());
        RESERVED_USERNAMES.contains(&base)
    });
    if impersonates {
        return Err(issue(
            ValidationCode::ReservedValue,
            "that username could impersonate the platform or its staff",
        ));
    }
    Ok(value)
}

/// A numeric code (approval PIN, local passcode, one-time secret): digits only,
/// within bounds.
pub fn validate_digit_code(
    raw: &str,
    min_digits: usize,
    max_digits: usize,
) -> Result<String, ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "enter a code"));
    }
    if !value.chars().all(|c| c.is_ascii_digit()) {
        return Err(issue(
            ValidationCode::WrongContentType,
            "codes are digits only",
        ));
    }
    let count = value.chars().count();
    if !(min_digits..=max_digits).contains(&count) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            format!("use {min_digits} to {max_digits} digits"),
        ));
    }
    Ok(value.to_string())
}

/// Integer minor units in a currency the metadata knows, within bounds.
pub fn validate_amount(minor: i64, currency: &str, max_minor: i64) -> Result<i64, ValidationIssue> {
    if !is_known_currency(currency) {
        return Err(issue(
            ValidationCode::UnsupportedValue,
            "that currency is not supported",
        ));
    }
    if minor < 0 {
        return Err(issue(
            ValidationCode::BusinessRule,
            "amounts cannot be negative",
        ));
    }
    if max_minor > 0 && minor > max_minor {
        return Err(issue(
            ValidationCode::BusinessRule,
            "that amount exceeds the allowed maximum",
        ));
    }
    Ok(minor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_legitimate_international_names() {
        for name in [
            "Aria",
            "Aria Okafor",
            "José Álvarez",
            "Müller-Lüdenscheidt",
            "O'Brien",
            "D'Angelo",
            "Zoë van der Berg",
            "Nguyễn Thị Hương",
            "محمد عبد الرحمن",
            "山田 太郎",
            "ইমিতা রহমান",
            "Ελένη Παπαδοπούλου",
            "Łukasz Żółć",
            "Søren Kierkegaard",
            "Ana-María",
            "John Smith, Jr.",
        ] {
            assert!(
                validate_display_name(name).is_ok(),
                "{name:?} should be accepted"
            );
        }
    }

    #[test]
    fn rejects_wrong_content_in_name_fields() {
        for name in [
            "",
            "   ",
            "+1 555 010 9999",
            "5550109999",
            "1234567890",
            "a@b.com",
            "https://example.com",
            "www.example.com",
            "<script>alert(1)</script>",
            "Aria\u{202E}evil",
            "Aria\u{0}Okafor",
            "!!!",
            "Aria $$$",
            "Aria 😀",
        ] {
            assert!(
                validate_display_name(name).is_err(),
                "{name:?} should be rejected"
            );
        }
    }

    #[test]
    fn display_name_bounds() {
        assert!(validate_display_name(&"aA".repeat(20)).is_ok());
        assert!(validate_display_name(&format!("{}b", "aA".repeat(20))).is_err());
        assert!(validate_display_name("ab").is_ok());
    }

    #[test]
    fn bio_is_optional_multilingual_and_bounded() {
        assert_eq!(validate_bio("   ").unwrap(), "");
        assert!(validate_bio("Coffee, live music, long walks. ☕️🎶").is_ok());
        assert!(validate_bio("इंटरनेट और दोस्ती").is_ok());
        assert!(validate_bio("line one\nline two").is_ok());
        assert!(validate_bio(&"x".repeat(501)).is_err());
        assert!(validate_bio("bad\u{202E}text").is_err());
    }

    #[test]
    fn messages_allow_conversation_but_not_controls() {
        assert!(validate_message("Hi 🙂 how are you?").is_ok());
        assert!(validate_message("😀😀😀").is_ok());
        assert!(validate_message("I <3 coffee").is_ok());
        assert!(validate_message("multi\nline").is_ok());
        assert!(validate_message("").is_ok());
        assert!(validate_message(&"x".repeat(4001)).is_err());
        assert!(validate_message("bad\u{202E}text").is_err());
        assert!(validate_message("bad\u{0}text").is_err());
        // Markup is inert in a message (rendered escaped) and stays accepted;
        // it is fatal in a name or bio.
        assert!(validate_message("<script>alert(1)</script>").is_ok());
        assert!(validate_bio("<script>alert(1)</script>").is_err());
    }

    #[test]
    fn email_syntax() {
        for good in [
            "a@b.co",
            "first.last@example.com",
            "user+tag@mail.example.org",
            "USER@EXAMPLE.COM",
        ] {
            assert!(validate_email(good).is_ok(), "{good:?}");
        }
        for bad in [
            "",
            "plainaddress",
            "a@b",
            "a@@b.com",
            ".a@b.com",
            "a.@b.com",
            "a..b@c.com",
            "a b@c.com",
            "a@-b.com",
            "a@b..com",
            "a@b.c",
            "José <jose@example.com>",
        ] {
            assert!(validate_email(bad).is_err(), "{bad:?}");
        }
        assert_eq!(validate_email("A@B.COM").unwrap(), "A@b.com");
    }

    #[test]
    fn otp_is_exactly_six_digits() {
        assert_eq!(validate_otp_code(" 123456 ").unwrap(), "123456");
        for bad in ["", "12345", "1234567", "12345a", "hello!", "+12345"] {
            assert!(validate_otp_code(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn language_tags() {
        assert_eq!(validate_language_tag("EN").unwrap(), "en");
        assert_eq!(validate_language_tag("pt-br").unwrap(), "pt-BR");
        assert_eq!(validate_language_tag("zh-hant-tw").unwrap(), "zh-Hant-TW");
        for bad in ["", "english", "e", "en_US", "en-", "-en", "en--us", "123"] {
            assert!(validate_language_tag(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn usernames() {
        assert_eq!(validate_username("Aria.Dev").unwrap(), "aria.dev");
        for good in ["melody", "modest", "teamwork", "aria.dev", "aria_2"] {
            assert!(
                validate_username(good).is_ok(),
                "{good:?} should be allowed"
            );
        }
        let long = "a".repeat(31);
        for bad in [
            "ab",
            "admin",
            "chummatag",
            "admin-support",
            "support-official",
            "chummatag_2",
            "mod-1",
            ".aria",
            "aria.",
            "aria..dev",
            "aria dev",
            "aría",
            long.as_str(),
        ] {
            assert!(validate_username(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn amounts_need_a_known_currency_and_bounds() {
        assert_eq!(validate_amount(1999, "USD", 1_000_000).unwrap(), 1999);
        assert_eq!(validate_amount(0, "INR", 0).unwrap(), 0);
        assert!(validate_amount(-1, "USD", 100).is_err());
        assert!(validate_amount(101, "USD", 100).is_err());
        assert!(validate_amount(1, "$$$", 100).is_err());
    }

    #[test]
    fn address_lines_do_not_reject_real_addresses() {
        for address in [
            "12 Baker Street",
            "Flat 4, 221B MG Road",
            "Calle 45 #12-34",
            "Hauptstraße 5",
            "Plot 7, Sector 21",
        ] {
            let result = validate_text(
                address,
                TextPurpose::AddressLine,
                FieldLimits::required(1, 200),
            );
            assert!(result.is_ok(), "{address:?} was rejected: {result:?}");
        }
    }
}
