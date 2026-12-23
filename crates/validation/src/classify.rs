//! Content classification: what kind of thing did the user actually submit?
//!
//! Classification is descriptive, not a verdict. Callers decide whether a
//! class is fatal for their field (a phone number is wrong in a name field but
//! right in a phone field), and only deterministic evidence is used.

use crate::text;

/// Observable properties of a submitted string.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Signals {
    pub has_letters: bool,
    pub digits_only: bool,
    pub contains_url: bool,
    pub contains_email: bool,
    pub contains_phone: bool,
    pub contains_markup: bool,
    pub contains_dangerous_markup: bool,
    pub control_characters: bool,
    pub bidi_controls: bool,
    pub zero_width: usize,
    pub max_char_run: usize,
    pub emoji_only: bool,
    pub mixed_scripts: bool,
}

impl Signals {
    fn inspect(value: &str, multiline: bool) -> Self {
        let scripts = text::scripts(value);
        Self {
            has_letters: text::has_letter(value),
            digits_only: text::is_digits_only(value),
            contains_url: text::contains_url(value),
            contains_email: text::contains_email(value),
            contains_phone: text::contains_phone_like(value),
            contains_markup: text::contains_markup(value),
            contains_dangerous_markup: text::contains_dangerous_markup(value),
            control_characters: text::has_disallowed_control(value, multiline),
            bidi_controls: text::has_bidi_control(value),
            zero_width: text::zero_width_count(value),
            max_char_run: text::max_char_run(value),
            emoji_only: text::is_emoji_only(value),
            mixed_scripts: scripts.len() > 1,
        }
    }
}

/// What the content looks like, independent of the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedContent {
    PhoneNumber,
    EmailAddress,
    Url,
    NumericString,
    Markup,
    DangerousMarkup,
    EmojiOnly,
    RepeatedCharacters,
    ControlCharacters,
    BidiControls,
}

impl DetectedContent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PhoneNumber => "phone_number",
            Self::EmailAddress => "email_address",
            Self::Url => "url",
            Self::NumericString => "numeric_string",
            Self::Markup => "markup",
            Self::DangerousMarkup => "dangerous_markup",
            Self::EmojiOnly => "emoji_only",
            Self::RepeatedCharacters => "repeated_characters",
            Self::ControlCharacters => "control_characters",
            Self::BidiControls => "bidi_controls",
        }
    }
}

/// The classification vocabulary shared by backend and client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentClass {
    /// Matches what the field expects.
    Valid,
    /// The right syntax for something else (phone in a name, sentence in a code).
    WrongContent,
    /// Broken shape: bad syntax, bad encoding.
    Malformed,
    /// Empty or clearly unfinished.
    Incomplete,
    /// Nothing meaningful ("......", "aaaaaaa", all one digit).
    Nonsensical,
    /// Active markup or injection payload.
    PotentiallyMalicious,
    /// A workflow/business rule says no.
    BusinessRuleViolation,
    /// Looks like abuse but is not proven; rate-limit or queue for review.
    Suspicious,
    /// Plausible but needs out-of-band confirmation.
    NeedsVerification,
}

impl ContentClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::WrongContent => "wrong_content",
            Self::Malformed => "malformed",
            Self::Incomplete => "incomplete",
            Self::Nonsensical => "nonsensical",
            Self::PotentiallyMalicious => "potentially_malicious",
            Self::BusinessRuleViolation => "business_rule_violation",
            Self::Suspicious => "suspicious",
            Self::NeedsVerification => "needs_verification",
        }
    }
}

/// What a field is for, at the coarsest level classification needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
    /// A person's or place's name.
    Name,
    /// Free natural language (bio, message, report details, notes).
    FreeText,
    /// A way to reach someone (phone or email).
    Contact,
    /// Digits only (OTP, numeric amount, duration).
    Numeric,
    /// An opaque identifier/token.
    Token,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classification {
    pub class: ContentClass,
    pub detected: Option<DetectedContent>,
    pub signals: Signals,
}

impl Classification {
    fn new(class: ContentClass, detected: Option<DetectedContent>, signals: Signals) -> Self {
        Self {
            class,
            detected,
            signals,
        }
    }
}

/// Classify `value` for the given expectation.
pub fn classify(value: &str, expectation: Expectation) -> Classification {
    let multiline = expectation == Expectation::FreeText;
    let signals = Signals::inspect(value, multiline);
    let trimmed = value.trim();

    if trimmed.is_empty() {
        return Classification::new(ContentClass::Incomplete, None, signals);
    }
    if signals.control_characters {
        return Classification::new(
            ContentClass::PotentiallyMalicious,
            Some(DetectedContent::ControlCharacters),
            signals,
        );
    }
    if signals.bidi_controls {
        return Classification::new(
            ContentClass::PotentiallyMalicious,
            Some(DetectedContent::BidiControls),
            signals,
        );
    }
    if signals.contains_dangerous_markup {
        return Classification::new(
            ContentClass::PotentiallyMalicious,
            Some(DetectedContent::DangerousMarkup),
            signals,
        );
    }
    if signals.max_char_run >= 8 && !signals.contains_phone {
        return Classification::new(
            ContentClass::Nonsensical,
            Some(DetectedContent::RepeatedCharacters),
            signals,
        );
    }

    match expectation {
        Expectation::Name => {
            if signals.contains_email {
                Classification::new(
                    ContentClass::WrongContent,
                    Some(DetectedContent::EmailAddress),
                    signals,
                )
            } else if signals.contains_url {
                Classification::new(
                    ContentClass::WrongContent,
                    Some(DetectedContent::Url),
                    signals,
                )
            } else if signals.contains_phone {
                Classification::new(
                    ContentClass::WrongContent,
                    Some(DetectedContent::PhoneNumber),
                    signals,
                )
            } else if signals.digits_only {
                Classification::new(
                    ContentClass::WrongContent,
                    Some(DetectedContent::NumericString),
                    signals,
                )
            } else if !signals.has_letters {
                Classification::new(ContentClass::Nonsensical, None, signals)
            } else if signals.contains_markup {
                Classification::new(
                    ContentClass::Suspicious,
                    Some(DetectedContent::Markup),
                    signals,
                )
            } else {
                Classification::new(ContentClass::Valid, None, signals)
            }
        }
        Expectation::Contact => {
            if signals.contains_email {
                Classification::new(
                    ContentClass::Valid,
                    Some(DetectedContent::EmailAddress),
                    signals,
                )
            } else if signals.contains_phone {
                Classification::new(
                    ContentClass::Valid,
                    Some(DetectedContent::PhoneNumber),
                    signals,
                )
            } else if signals.has_letters {
                Classification::new(ContentClass::WrongContent, None, signals)
            } else {
                Classification::new(ContentClass::Malformed, None, signals)
            }
        }
        Expectation::Numeric => {
            if signals.digits_only {
                Classification::new(
                    ContentClass::Valid,
                    Some(DetectedContent::NumericString),
                    signals,
                )
            } else {
                Classification::new(ContentClass::WrongContent, None, signals)
            }
        }
        Expectation::Token => {
            if signals.has_letters || signals.digits_only {
                Classification::new(ContentClass::Valid, None, signals)
            } else {
                Classification::new(ContentClass::Malformed, None, signals)
            }
        }
        Expectation::FreeText => {
            if signals.contains_markup {
                Classification::new(
                    ContentClass::Suspicious,
                    Some(DetectedContent::Markup),
                    signals,
                )
            } else if !signals.has_letters && !signals.emoji_only {
                Classification::new(ContentClass::Nonsensical, None, signals)
            } else {
                Classification::new(ContentClass::Valid, None, signals)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_reject_other_content_kinds() {
        assert_eq!(
            classify("Aria Okafor", Expectation::Name).class,
            ContentClass::Valid
        );
        assert_eq!(
            classify("山田 太郎", Expectation::Name).class,
            ContentClass::Valid
        );
        assert_eq!(
            classify("+1 555 010 9999", Expectation::Name).detected,
            Some(DetectedContent::PhoneNumber)
        );
        assert_eq!(
            classify("a@b.com", Expectation::Name).detected,
            Some(DetectedContent::EmailAddress)
        );
        assert_eq!(
            classify("example.com", Expectation::Name).detected,
            Some(DetectedContent::Url)
        );
        assert_eq!(
            classify("1234567890", Expectation::Name).class,
            ContentClass::WrongContent
        );
        assert_eq!(
            classify("12345", Expectation::Name).class,
            ContentClass::WrongContent
        );
        assert_eq!(
            classify("!!!!!", Expectation::Name).class,
            ContentClass::Nonsensical
        );
    }

    #[test]
    fn unsafe_unicode_is_flagged_everywhere() {
        assert_eq!(
            classify("Aria\u{202E}evil", Expectation::Name).class,
            ContentClass::PotentiallyMalicious
        );
        assert_eq!(
            classify("<script>alert(1)</script>", Expectation::FreeText).class,
            ContentClass::PotentiallyMalicious
        );
        assert_eq!(
            classify("bad\u{0}input", Expectation::FreeText).class,
            ContentClass::PotentiallyMalicious
        );
    }

    #[test]
    fn normal_conversation_is_not_flagged() {
        for message in [
            "Hi! How was your day? 🙂",
            "हैलो, कैसे हैं आप?",
            "Меня зовут Ария",
            "I <3 coffee",
            "Meet me at 5?",
            "😀😀😀",
        ] {
            let result = classify(message, Expectation::FreeText);
            assert_eq!(
                result.class,
                ContentClass::Valid,
                "{message:?} classified as {:?}",
                result.class
            );
        }
    }

    #[test]
    fn contact_accepts_phone_or_email_only() {
        assert_eq!(
            classify("+919876543210", Expectation::Contact).detected,
            Some(DetectedContent::PhoneNumber)
        );
        assert_eq!(
            classify("a@b.co", Expectation::Contact).detected,
            Some(DetectedContent::EmailAddress)
        );
        assert_eq!(
            classify("Aria", Expectation::Contact).class,
            ContentClass::WrongContent
        );
    }

    #[test]
    fn empty_and_repeated_content() {
        assert_eq!(
            classify("   ", Expectation::FreeText).class,
            ContentClass::Incomplete
        );
        assert_eq!(
            classify("aaaaaaaaaaa", Expectation::FreeText).detected,
            Some(DetectedContent::RepeatedCharacters)
        );
        assert_eq!(
            classify("....", Expectation::FreeText).class,
            ContentClass::Nonsensical
        );
    }
}
