//! The reusable validation test matrix.
//!
//! New fields should be added here as a small table of `(input, expectation)`
//! cases so every future module is tested the same way: valid content in
//! several languages, wrong content for the field, malformed shapes, nonsense,
//! boundary lengths, and hostile payloads.

use chummatag_validation as v;
use v::{
    classify, ContentClass, Expectation, FieldLimits, TextPurpose, ValidationCategory,
    ValidationCode,
};

fn text(
    value: &str,
    purpose: TextPurpose,
    limits: FieldLimits,
) -> Result<v::ValidatedText, v::ValidationIssue> {
    v::validate_text(value, purpose, limits)
}

fn code_of<T>(result: Result<T, v::ValidationIssue>) -> Option<ValidationCode> {
    result.err().map(|issue| issue.code)
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

#[test]
fn name_matrix() {
    let valid = [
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
        "Jose\u{301} Alvarez", // decomposed combining accent
    ];
    for name in valid {
        let result = v::validate_display_name(name);
        assert!(
            result.is_ok(),
            "{name:?} should be a valid name: {result:?}"
        );
    }

    let invalid = [
        ("", ValidationCode::Required),
        ("   ", ValidationCode::Required),
        ("+1 555 010 9999", ValidationCode::WrongContentType),
        ("5550109999", ValidationCode::WrongContentType),
        ("1234567890", ValidationCode::WrongContentType),
        ("a@b.com", ValidationCode::WrongContentType),
        ("https://example.com", ValidationCode::WrongContentType),
        ("www.example.com", ValidationCode::WrongContentType),
        ("<script>alert(1)</script>", ValidationCode::MaliciousMarkup),
        ("Aria\u{202E}evil", ValidationCode::UnsafeUnicode),
        ("Aria\u{0}Okafor", ValidationCode::UnsafeUnicode),
        ("!!!", ValidationCode::Nonsensical),
        ("Aria $$$", ValidationCode::InvalidFormat),
        ("Aria 😀", ValidationCode::InvalidFormat),
    ];
    for (name, expected) in invalid {
        assert_eq!(
            code_of(v::validate_display_name(name)),
            Some(expected),
            "{name:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Phones
// ---------------------------------------------------------------------------

#[test]
fn phone_matrix() {
    let valid = [
        ("+1 (555) 010-9999", Some("US"), "+15550109999", "US"),
        ("+44 20 7946 0000", None, "+442079460000", "GB"),
        ("+91 98765 43210", None, "+919876543210", "IN"),
        ("+55 11 91234 5678", None, "+5511912345678", "BR"),
        ("+81 90 1234 5678", None, "+819012345678", "JP"),
        ("+49 30 12345678", None, "+493012345678", "DE"),
        ("+234 803 123 4567", None, "+2348031234567", "NG"),
        ("+971 50 123 4567", None, "+971501234567", "AE"),
        ("+27 82 123 4567", None, "+27821234567", "ZA"),
        ("+61 412 345 678", None, "+61412345678", "AU"),
        ("9876543210", Some("IN"), "+919876543210", "IN"),
        ("07911 123456", Some("GB"), "+447911123456", "GB"),
    ];
    for (raw, country, expected, expected_country) in valid {
        let parsed = v::parse_phone(raw, country)
            .unwrap_or_else(|err| panic!("{raw:?} should parse: {err}"));
        assert_eq!(parsed.e164, expected, "{raw:?}");
        assert_eq!(parsed.country_iso2, expected_country, "{raw:?}");
    }

    let invalid = [
        "Aria",
        "call me maybe",
        "mum@example.com",
        "https://example.com",
        "555-0100",
        "+1abc",
        "+12",
        "+999 555 0100",
        "12345678901234567890",
        "+1 111 111 1111",
        "+1 555 010",
    ];
    for raw in invalid {
        assert!(
            v::parse_phone(raw, None).is_err(),
            "{raw:?} should not parse"
        );
    }
    assert!(v::parse_phone("9876543210", None).is_err());
    assert!(v::parse_phone("98765", Some("IN")).is_err());
}

#[test]
fn every_country_is_reachable_through_iso_and_dial_codes() {
    for country in v::all_countries() {
        assert!(v::Country::from_iso2(country.iso2).is_some());
        assert!(
            v::Country::from_dial_code(country.dial_code).any(|c| c.iso2 == country.iso2),
            "{} is missing from its dial code {}",
            country.iso2,
            country.dial_code
        );
    }
}

// ---------------------------------------------------------------------------
// Postal codes
// ---------------------------------------------------------------------------

#[test]
fn postal_matrix() {
    let valid = [
        ("US", "94103"),
        ("US", "94103-1234"),
        ("CA", "K1A 0B1"),
        ("GB", "SW1A 1AA"),
        ("GB", "E1 6AN"),
        ("IN", "560001"),
        ("DE", "10115"),
        ("FR", "75001"),
        ("BR", "01310-100"),
        ("JP", "100-0001"),
        ("NL", "1012 AB"),
        ("PL", "00-950"),
        ("AU", "2000"),
        ("NG", "101233"),
        ("ZA", "0001"),
    ];
    for (country, postal) in valid {
        assert!(
            v::cross::postal_code(country, postal).is_ok(),
            "{country} {postal:?} should be valid"
        );
    }
    let invalid = [
        ("US", "abcde"),
        ("US", "9410"),
        ("CA", "94103"),
        ("GB", "ZZZ"),
        ("IN", "5600"),
        ("DE", "1011"),
        ("ZZ", "12345"),
        ("US", ""),
    ];
    for (country, postal) in invalid {
        assert!(
            v::cross::postal_code(country, postal).is_err(),
            "{country} {postal:?} should be invalid"
        );
    }
    // Countries without a constrained system never reject a plausible value.
    assert!(v::cross::postal_code("AE", "12345").is_ok());
}

// ---------------------------------------------------------------------------
// Email, codes, language tags
// ---------------------------------------------------------------------------

#[test]
fn email_matrix() {
    let valid = [
        "a@b.co",
        "first.last@example.com",
        "user+tag@mail.example.org",
        "USER@EXAMPLE.COM",
    ];
    for email in valid {
        assert!(v::validate_email(email).is_ok(), "{email:?}");
    }
    let invalid = [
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
        "a@b.co\r\nInjected: header",
    ];
    for email in invalid {
        assert!(v::validate_email(email).is_err(), "{email:?}");
    }
    // Outer whitespace is trimmed, not treated as content.
    assert_eq!(v::validate_email(" a@b.co\n").unwrap(), "a@b.co");
    assert_eq!(v::validate_email("A@B.COM").unwrap(), "A@b.com");
}

#[test]
fn code_matrix() {
    assert!(v::validate_otp_code("123456").is_ok());
    assert!(v::validate_otp_code("000000").is_ok());
    for bad in [
        "", "12345", "1234567", "12345a", "hello!", "+12345", "12 34 56",
    ] {
        assert!(v::validate_otp_code(bad).is_err(), "{bad:?}");
    }
    assert!(v::validate_digit_code("1234", 4, 12).is_ok());
    assert!(v::validate_digit_code("123456789012", 6, 12).is_ok());
    assert!(v::validate_digit_code("123", 6, 12).is_err());
    assert!(v::validate_digit_code("12a456", 6, 12).is_err());
}

#[test]
fn language_matrix() {
    assert_eq!(v::validate_language_tag("EN").unwrap(), "en");
    assert_eq!(v::validate_language_tag("pt-br").unwrap(), "pt-BR");
    assert_eq!(
        v::validate_language_tag("zh-hant-tw").unwrap(),
        "zh-Hant-TW"
    );
    assert_eq!(v::validate_language_tag("hi").unwrap(), "hi");
    for bad in [
        "", "english", "e", "en_US", "en-", "-en", "en--us", "123", "en us",
    ] {
        assert!(v::validate_language_tag(bad).is_err(), "{bad:?}");
    }
}

// ---------------------------------------------------------------------------
// Free text
// ---------------------------------------------------------------------------

#[test]
fn message_matrix() {
    let valid = [
        "Hi! How was your day? 🙂",
        "हैलो, कैसे हैं आप?",
        "Меня зовут Ария",
        "مرحبا كيف حالك",
        "こんにちは",
        "I <3 coffee",
        "multi\nline\nmessage",
        "😀😀😀",
        "",
        "Meet at 5? I'll bring the tickets.",
    ];
    for message in valid {
        assert!(v::validate_message(message).is_ok(), "{message:?}");
    }
    let invalid = [
        "bad\u{202E}text",
        "bad\u{0}text",
        "bad\u{0007}bell",
        &"x".repeat(4001),
    ];
    for message in invalid {
        assert!(v::validate_message(message).is_err(), "{message:?}");
    }
}

#[test]
fn bio_and_report_matrix() {
    assert!(v::validate_bio("Coffee, live music, long walks. ☕️🎶").is_ok());
    assert!(v::validate_bio("इंटरनेट और दोस्ती").is_ok());
    assert!(v::validate_bio("line one\nline two").is_ok());
    assert!(v::validate_bio("bad\u{202E}text").is_err());
    assert!(v::validate_bio(&"x".repeat(501)).is_err());

    let report = |value: &str| {
        text(
            value,
            TextPurpose::ReportDetails,
            FieldLimits::optional_multiline(2000),
        )
    };
    assert!(report("They threatened me after I blocked them.").is_ok());
    assert!(report("यह उपयोगकर्ता परेशान कर रहा है").is_ok());
    assert!(report("").is_ok());
    assert!(report("   ").is_ok());
    assert!(report("bad\u{202E}text").is_err());
    assert!(report(&"x".repeat(2001)).is_err());
}

// ---------------------------------------------------------------------------
// Cross-field and business rules
// ---------------------------------------------------------------------------

#[test]
fn cross_field_matrix() {
    assert!(v::cross::age_range(18, 99).is_ok());
    assert!(v::cross::age_range(25, 40).is_ok());
    assert!(v::cross::age_range(40, 25).is_err());
    assert!(v::cross::age_range(17, 40).is_err());
    assert!(v::cross::age_range(25, 100).is_err());

    assert!(v::cross::phone_matches_country("IN", "+919876543210").is_ok());
    assert!(v::cross::phone_matches_country("US", "+15550109999").is_ok());
    assert!(v::cross::phone_matches_country("IN", "+15550109999").is_err());

    assert!(v::cross::confirmation("abc", "abc", "password").is_ok());
    assert!(v::cross::confirmation("abc", "abd", "password").is_err());
    assert!(v::cross::mutually_exclusive(true, true, "pick one").is_err());

    assert!(v::cross::ordered_range(&1, &2, "start", "end").is_ok());
    assert!(v::cross::ordered_range(&2, &2, "start", "end").is_err());

    let transitions: &[(&str, &[&str])] = &[
        ("active", &["paused", "stopped"]),
        ("paused", &["active", "stopped"]),
        ("stopped", &[]),
    ];
    assert!(v::cross::transition("active", "paused", transitions).is_ok());
    assert!(v::cross::transition("stopped", "active", transitions).is_err());
    assert!(v::cross::transition("active", "expired", transitions).is_err());
}

#[test]
fn amount_matrix() {
    assert!(v::validate_amount(1999, "USD", 1_000_000).is_ok());
    assert!(v::validate_amount(0, "INR", 0).is_ok());
    assert!(v::validate_amount(-1, "USD", 100).is_err());
    assert!(v::validate_amount(101, "USD", 100).is_err());
    assert!(v::validate_amount(1, "$$$", 100).is_err());
    assert!(v::cross::currency("inr").is_ok());
    assert!(v::cross::currency("xyz").is_err());
}

// ---------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------

const PNG_1PX: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
];
const JPEG_HEAD: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x20, 0x03, 0x01, 0x22, 0x00, 0x02,
    0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
];

#[test]
fn media_matrix() {
    assert_eq!(v::media::sniff(PNG_1PX), Some(v::media::MediaType::Png));
    assert_eq!(v::media::sniff(JPEG_HEAD), Some(v::media::MediaType::Jpeg));
    assert_eq!(
        v::media::sniff("hello".as_bytes()),
        Some(v::media::MediaType::PlainText)
    );
    assert!(v::media::validate_image("image/png", PNG_1PX, 1024).is_ok());
    assert!(v::media::validate_image("image/png", JPEG_HEAD, 1024).is_err());
    assert!(v::media::validate_image("image/gif", PNG_1PX, 1024).is_err());
    assert!(v::media::validate_image("image/png", b"<html>", 1024).is_err());
    assert!(v::media::validate_image("image/png", PNG_1PX, 4).is_err());
    assert!(v::media::validate_evidence("text/plain", "hello".as_bytes(), 1024).is_ok());
    assert!(v::media::validate_evidence("text/plain", &[0xFF, 0x00], 1024).is_err());
}

// ---------------------------------------------------------------------------
// Content classification
// ---------------------------------------------------------------------------

#[test]
fn classification_matrix() {
    let cases = [
        ("Aria Okafor", Expectation::Name, ContentClass::Valid),
        ("山田 太郎", Expectation::Name, ContentClass::Valid),
        (
            "+1 555 010 9999",
            Expectation::Name,
            ContentClass::WrongContent,
        ),
        ("a@b.com", Expectation::Name, ContentClass::WrongContent),
        ("example.com", Expectation::Name, ContentClass::WrongContent),
        ("12345", Expectation::Name, ContentClass::WrongContent),
        ("!!!!!", Expectation::Name, ContentClass::Nonsensical),
        ("", Expectation::Name, ContentClass::Incomplete),
        (
            "<script>alert(1)</script>",
            Expectation::FreeText,
            ContentClass::PotentiallyMalicious,
        ),
        (
            "bad\u{202E}input",
            Expectation::FreeText,
            ContentClass::PotentiallyMalicious,
        ),
        (
            "bad\u{0}input",
            Expectation::FreeText,
            ContentClass::PotentiallyMalicious,
        ),
        (
            "aaaaaaaaaaa",
            Expectation::FreeText,
            ContentClass::Nonsensical,
        ),
        ("Hi there 🙂", Expectation::FreeText, ContentClass::Valid),
        ("+919876543210", Expectation::Contact, ContentClass::Valid),
        ("a@b.co", Expectation::Contact, ContentClass::Valid),
        ("Aria", Expectation::Contact, ContentClass::WrongContent),
        ("123456", Expectation::Numeric, ContentClass::Valid),
        ("12a456", Expectation::Numeric, ContentClass::WrongContent),
    ];
    for (value, expectation, expected) in cases {
        let result = classify(value, expectation);
        assert_eq!(result.class, expected, "{value:?} -> {result:?}");
    }
}

// ---------------------------------------------------------------------------
// Error codes and Unicode edges
// ---------------------------------------------------------------------------

#[test]
fn every_code_has_a_stable_string_and_category() {
    let codes = [
        ValidationCode::Required,
        ValidationCode::TooShort,
        ValidationCode::TooLong,
        ValidationCode::InvalidFormat,
        ValidationCode::WrongContentType,
        ValidationCode::Nonsensical,
        ValidationCode::MaliciousMarkup,
        ValidationCode::UnsafeUnicode,
        ValidationCode::BusinessRule,
        ValidationCode::CrossField,
        ValidationCode::UnsupportedValue,
        ValidationCode::ReservedValue,
        ValidationCode::InvalidEncoding,
        ValidationCode::SuspiciousContent,
        ValidationCode::NeedsVerification,
        ValidationCode::MimeMismatch,
        ValidationCode::EmptyPayload,
        ValidationCode::PayloadTooLarge,
        ValidationCode::Duplicate,
    ];
    for code in codes {
        assert!(code.as_str().starts_with("validation."));
        let _: ValidationCategory = code.category();
    }
    // The code string reaches the API envelope unchanged.
    let issue =
        v::ValidationIssue::new(ValidationCode::WrongContentType, "nope").for_field("display_name");
    assert_eq!(issue.code.as_str(), "validation.wrong_content_type");
    assert_eq!(issue.to_string(), "display_name: nope");
}

#[test]
fn unicode_edge_cases() {
    // A family emoji uses zero-width joiners and must survive as a message.
    assert!(v::validate_message("👨‍👩‍👧‍👦").is_ok());
    // A flag is a pair of regional indicators.
    assert!(v::validate_message("🇮🇳").is_ok());
    // Skin-tone modifiers.
    assert!(v::validate_message("👍🏽").is_ok());
    // RTL text is fine; an RTL override is not.
    assert!(v::validate_message("مرحبا بالعالم").is_ok());
    assert!(v::validate_message("abc\u{202E}def").is_err());
    // A zero-width flood is concealment.
    let hidden = format!("a{}b", "\u{200B}".repeat(20));
    assert!(v::validate_message(&hidden).is_err());
    // Combining marks in a name.
    assert!(v::validate_display_name("Jose\u{301}").is_ok());
    // NUL and C1 controls.
    assert!(v::validate_message("a\u{0}b").is_err());
    assert!(v::validate_message("a\u{0085}b").is_err());
}

#[test]
fn no_validator_panics_on_hostile_input() {
    let long = "a".repeat(10_000);
    let hostile = [
        "",
        "\u{0}",
        "<script>",
        "\u{202E}",
        long.as_str(),
        "😀\u{200D}😀",
        "+",
        "000000000000000000000000",
        "a@",
        "@b",
        "99999-9999",
    ];
    for value in hostile {
        let _ = v::validate_display_name(value);
        let _ = v::validate_bio(value);
        let _ = v::validate_message(value);
        let _ = v::validate_email(value);
        let _ = v::validate_otp_code(value);
        let _ = v::validate_language_tag(value);
        let _ = v::parse_phone(value, None);
        let _ = v::parse_phone(value, Some("US"));
        let _ = v::phone::parse_contact_phone(value);
        let _ = v::cross::postal_code("US", value);
        let _ = v::media::validate_image("image/png", value.as_bytes(), 1024);
        let _ = classify(value, Expectation::FreeText);
    }
}
