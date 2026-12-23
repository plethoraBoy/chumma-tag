//! Phone-number hygiene. Numbers are the primary login identifier, so they are
//! normalized to a canonical `+<digits>` form before they ever reach storage.
//!
//! The actual rules live in the shared validation engine: the country table
//! knows every dialling code and plausible national length, and the parser
//! rejects content that is not a phone number at all. Nothing here is specific
//! to one region.

use chummatag_validation::{parse_phone, PhoneNumber, ValidationIssue};

/// Normalize a user supplied international phone number to E.164.
///
/// Requires an explicit country code (leading `+` or `00`) so we never guess a
/// region from a bare national number. Kept as the string-based helper for
/// existing call sites; new code should prefer [`validate_phone`].
pub fn normalize_phone(raw: &str) -> Result<String, String> {
    validate_phone(raw, None)
        .map(|phone| phone.e164)
        .map_err(|issue| issue.to_string())
}

/// Typed phone validation with an optional default country (ISO 3166-1
/// alpha-2) for national-format input.
pub fn validate_phone(
    raw: &str,
    default_country: Option<&str>,
) -> Result<PhoneNumber, ValidationIssue> {
    parse_phone(raw, default_country)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_common_formats() {
        assert_eq!(
            normalize_phone("+1 (555) 010-9999").unwrap(),
            "+15550109999"
        );
        assert_eq!(normalize_phone("+91 98765 43210").unwrap(), "+919876543210");
        assert_eq!(
            normalize_phone("0044 20 7946 0000").unwrap(),
            "+442079460000"
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(normalize_phone("555-0100").is_err());
        assert!(normalize_phone("+12").is_err());
        assert!(normalize_phone("+1abc").is_err());
        assert!(normalize_phone("Aria").is_err());
        assert!(normalize_phone("a@b.com").is_err());
    }

    #[test]
    fn national_format_needs_a_country() {
        assert!(validate_phone("9876543210", Some("IN")).is_ok());
        assert!(validate_phone("9876543210", None).is_err());
    }
}
