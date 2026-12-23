//! Country-aware phone parsing.
//!
//! The same function runs on the phone-login screen, in trusted-contact forms
//! and on every service, using the single country table. It rejects content
//! that is not a phone number at all (names, sentences, emails, URLs) before it
//! ever looks at digits, and validates the national length against the
//! selected country instead of one hardcoded region.

use crate::country::{primary_for_dial_code, Country};
use crate::error::{ValidationCode, ValidationIssue};

/// A parsed, canonical phone number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneNumber {
    /// `+<dial><national>`.
    pub e164: String,
    pub country_iso2: &'static str,
    pub dial_code: &'static str,
    pub national: String,
}

fn issue(code: ValidationCode, message: impl Into<String>) -> ValidationIssue {
    ValidationIssue::new(code, message)
}

/// Characters people legitimately type in a phone number.
fn is_phone_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '(' | ')' | '.' | '/')
}

/// Parse `raw` into E.164 using `default_country` (ISO 3166-1 alpha-2) when the
/// input has no explicit international prefix.
pub fn parse_phone(
    raw: &str,
    default_country: Option<&str>,
) -> Result<PhoneNumber, ValidationIssue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(issue(ValidationCode::Required, "enter a phone number"));
    }
    if trimmed.chars().count() > 40 {
        return Err(issue(
            ValidationCode::TooLong,
            "that is far too long to be a phone number",
        ));
    }
    for c in trimmed.chars() {
        if !(c.is_ascii_digit() || c == '+' || is_phone_separator(c)) {
            return Err(issue(
                ValidationCode::WrongContentType,
                "a phone number can only contain digits, spaces, +, -, ( and )",
            ));
        }
    }

    // International prefix: '+' or the old '00' convention.
    let mut rest = trimmed;
    let mut international = false;
    if let Some(stripped) = rest.strip_prefix('+') {
        international = true;
        rest = stripped;
    } else if let Some(stripped) = rest.strip_prefix("00") {
        international = true;
        rest = stripped;
    }
    let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Err(issue(ValidationCode::Required, "enter a phone number"));
    }

    let (country, national) = if international {
        let (dial, _) = Country::dial_prefix(&digits).ok_or_else(|| {
            issue(
                ValidationCode::InvalidFormat,
                "that country code is not recognized",
            )
        })?;
        let country = match default_country.and_then(Country::from_iso2) {
            Some(preferred) if preferred.dial_code == dial => preferred,
            _ => primary_for_dial_code(dial).ok_or_else(|| {
                issue(
                    ValidationCode::InvalidFormat,
                    "that country code is not recognized",
                )
            })?,
        };
        let mut national = digits[dial.len()..].to_string();
        // Some people keep the trunk '0' after the country code; drop it only
        // when the rest is still a plausible national number.
        if national.starts_with('0') && national.len() > country.national_number.0 as usize {
            national.remove(0);
        }
        (country, national)
    } else {
        let Some(iso2) = default_country else {
            return Err(issue(
                ValidationCode::InvalidFormat,
                "include the country code, like +1 or +91",
            ));
        };
        let country = Country::from_iso2(iso2).ok_or_else(|| {
            issue(
                ValidationCode::UnsupportedValue,
                "select a supported country",
            )
        })?;
        let mut national = digits;
        // National trunk prefix: '0' almost everywhere, '1' in North America.
        let has_trunk = national.starts_with('0')
            || (country.dial_code == "1" && national.len() == 11 && national.starts_with('1'));
        if has_trunk {
            national.remove(0);
        }
        (country, national)
    };

    if national.is_empty() {
        return Err(issue(
            ValidationCode::TooShort,
            "enter the rest of the number",
        ));
    }
    if !national.chars().all(|c| c.is_ascii_digit()) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "the number contains non-digit characters",
        ));
    }
    if !country.accepts_national_length(national.len()) {
        let (min, max) = country.national_number;
        let expected = if min == max {
            format!("{min} digits")
        } else {
            format!("{min} to {max} digits")
        };
        return Err(issue(
            ValidationCode::InvalidFormat,
            format!(
                "{} numbers need {expected} after +{}",
                country.name, country.dial_code
            ),
        ));
    }
    let total = country.dial_code.len() + national.len();
    if !(7..=15).contains(&total) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "that is not a valid international phone number",
        ));
    }
    if national.len() >= 6
        && national
            .chars()
            .all(|c| c == national.as_bytes()[0] as char)
    {
        return Err(issue(
            ValidationCode::Nonsensical,
            "that phone number is a repeated digit; check it",
        ));
    }

    Ok(PhoneNumber {
        e164: format!("+{}{}", country.dial_code, national),
        country_iso2: country.iso2,
        dial_code: country.dial_code,
        national,
    })
}

/// Validate a phone number whose country is unknown, such as an emergency
/// trusted contact. An international number is fully parsed; a national-format
/// number can only be checked for phone-shaped digits (7-15) because there is
/// no region to apply, so it is never rejected for the wrong country.
pub fn parse_contact_phone(raw: &str) -> Result<String, ValidationIssue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(issue(ValidationCode::Required, "enter a phone number"));
    }
    if trimmed.chars().count() > 40 {
        return Err(issue(
            ValidationCode::TooLong,
            "that is far too long to be a phone number",
        ));
    }
    for c in trimmed.chars() {
        if !(c.is_ascii_digit() || c == '+' || is_phone_separator(c)) {
            return Err(issue(
                ValidationCode::WrongContentType,
                "a phone number can only contain digits, spaces, +, -, ( and )",
            ));
        }
    }
    if trimmed.starts_with('+') || trimmed.starts_with("00") {
        return parse_phone(trimmed, None).map(|phone| phone.e164);
    }
    let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
    if !(7..=15).contains(&digits.len()) {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "enter a phone number with 7 to 15 digits",
        ));
    }
    if digits.chars().all(|c| c == digits.as_bytes()[0] as char) {
        return Err(issue(
            ValidationCode::Nonsensical,
            "that phone number is a repeated digit; check it",
        ));
    }
    Ok(digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_international_formats() {
        let us = parse_phone("+1 (555) 010-9999", None).unwrap();
        assert_eq!(us.e164, "+15550109999");
        assert_eq!(us.country_iso2, "US");
        let gb = parse_phone("0044 20 7946 0000", None).unwrap();
        assert_eq!(gb.e164, "+442079460000");
        assert_eq!(gb.country_iso2, "GB");
        let in_ = parse_phone("+91 98765 43210", None).unwrap();
        assert_eq!(in_.e164, "+919876543210");
        assert_eq!(in_.country_iso2, "IN");
        let br = parse_phone("+55 (11) 91234-5678", None).unwrap();
        assert_eq!(br.country_iso2, "BR");
    }

    #[test]
    fn uses_the_default_country_for_national_input() {
        assert_eq!(
            parse_phone("9876543210", Some("IN")).unwrap().e164,
            "+919876543210"
        );
        assert_eq!(
            parse_phone("07911 123456", Some("GB")).unwrap().e164,
            "+447911123456"
        );
        assert_eq!(
            parse_phone("(555) 010-9999", Some("US")).unwrap().e164,
            "+15550109999"
        );
        assert_eq!(
            parse_phone("1 555 010 9999", Some("US")).unwrap().e164,
            "+15550109999"
        );
    }

    #[test]
    fn a_shared_dial_code_prefers_the_selected_country() {
        assert_eq!(
            parse_phone("+1 555 010 9999", Some("CA"))
                .unwrap()
                .country_iso2,
            "CA"
        );
        assert_eq!(
            parse_phone("+44 20 7946 0000", Some("GB"))
                .unwrap()
                .country_iso2,
            "GB"
        );
    }

    #[test]
    fn rejects_wrong_content_not_just_bad_digits() {
        for raw in [
            "Aria",
            "call me maybe",
            "a@b.com",
            "https://example.com",
            "555-0100",
            "+1abc",
            "+12",
            "+999 555 0100",
            "12345678901234567890",
            "+1 111 111 1111",
            "",
        ] {
            assert!(parse_phone(raw, None).is_err(), "{raw:?} should not parse");
        }
        assert!(parse_phone("555-0100", Some("US")).is_err());
    }

    #[test]
    fn rejects_impossible_lengths_per_country() {
        // US national numbers are exactly ten digits.
        assert!(parse_phone("+1 555 010", None).is_err());
        assert!(parse_phone("+1 555 010 999 99", None).is_err());
        // India is ten.
        assert!(parse_phone("+91 98765", Some("IN")).is_err());
    }

    #[test]
    fn every_country_primary_dial_round_trips() {
        for country in crate::country::all() {
            let sample: String = (0..country.national_number.0 as usize)
                .map(|index| char::from(b'1' + (index % 9) as u8))
                .collect();
            let raw = format!("+{}{sample}", country.dial_code);
            let parsed = parse_phone(&raw, Some(country.iso2))
                .unwrap_or_else(|err| panic!("{}: {err}", country.name));
            assert_eq!(parsed.country_iso2, country.iso2);
            assert_eq!(parsed.national, sample);
        }
    }

    #[test]
    fn contact_phone_accepts_both_international_and_national() {
        assert_eq!(
            parse_contact_phone("+91 98765 43210").unwrap(),
            "+919876543210"
        );
        assert_eq!(parse_contact_phone("9876543210").unwrap(), "9876543210");
        assert_eq!(parse_contact_phone("(555) 010-9999").unwrap(), "5550109999");
        for bad in ["", "Mum", "mum@example.com", "123", "111111111"] {
            assert!(parse_contact_phone(bad).is_err(), "{bad:?}");
        }
    }
}
