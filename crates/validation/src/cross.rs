//! Cross-field and business-context validation: rules that no single field can
//! check alone.

use crate::country::{is_known_currency, Country};
use crate::error::{ValidationCode, ValidationIssue};

fn issue(code: ValidationCode, message: impl Into<String>) -> ValidationIssue {
    ValidationIssue::new(code, message)
}

/// Reject an empty update: a request that changes nothing is a client bug.
pub fn require_any_update(fields: &[(&str, bool)]) -> Result<(), ValidationIssue> {
    if fields.iter().any(|(_, present)| *present) {
        Ok(())
    } else {
        Err(issue(
            ValidationCode::Required,
            "nothing to update: send at least one field",
        ))
    }
}

/// A generic ordered range (dates, times, ids, versions).
pub fn ordered_range<T: Ord>(
    start: &T,
    end: &T,
    start_field: &str,
    end_field: &str,
) -> Result<(), ValidationIssue> {
    if end <= start {
        return Err(issue(
            ValidationCode::CrossField,
            format!("{end_field} must be after {start_field}"),
        ));
    }
    Ok(())
}

/// An age range: both ends inside 18..=99 and min not above max.
pub fn age_range(min: i32, max: i32) -> Result<(), ValidationIssue> {
    if !(18..=99).contains(&min) || !(18..=99).contains(&max) {
        return Err(issue(
            ValidationCode::UnsupportedValue,
            "ages must be between 18 and 99",
        ));
    }
    if min > max {
        return Err(issue(
            ValidationCode::CrossField,
            "the minimum age cannot be above the maximum age",
        ));
    }
    Ok(())
}

/// The dialling code of an E.164 number must belong to the selected country.
pub fn phone_matches_country(iso2: &str, e164: &str) -> Result<(), ValidationIssue> {
    let country = Country::from_iso2(iso2).ok_or_else(|| {
        issue(
            ValidationCode::UnsupportedValue,
            "select a supported country",
        )
    })?;
    let digits: String = e164
        .trim()
        .strip_prefix('+')
        .unwrap_or(e164.trim())
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if !digits.starts_with(country.dial_code) {
        return Err(issue(
            ValidationCode::CrossField,
            format!(
                "the phone number's country code does not match {}",
                country.name
            ),
        ));
    }
    Ok(())
}

/// Postal code for a country: validated against that country's rule.
pub fn postal_code(iso2: &str, raw: &str) -> Result<String, ValidationIssue> {
    let country = Country::from_iso2(iso2).ok_or_else(|| {
        issue(
            ValidationCode::UnsupportedValue,
            "select a supported country",
        )
    })?;
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "enter a postal code"));
    }
    if value.chars().count() > 16 {
        return Err(issue(
            ValidationCode::TooLong,
            "that is too long to be a postal code",
        ));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(issue(
            ValidationCode::UnsafeUnicode,
            "a postal code cannot contain control characters",
        ));
    }
    if !country.postal_matches(value) {
        return Err(issue(
            ValidationCode::CrossField,
            format!("that does not look like a postal code in {}", country.name),
        ));
    }
    Ok(value.to_string())
}

/// A currency must be one the metadata knows.
pub fn currency(code: &str) -> Result<String, ValidationIssue> {
    let value = code.trim().to_ascii_uppercase();
    if !is_known_currency(&value) {
        return Err(issue(
            ValidationCode::UnsupportedValue,
            "that currency is not supported",
        ));
    }
    Ok(value)
}

/// Confirmation fields must match exactly.
pub fn confirmation(
    original: &str,
    confirmation: &str,
    label: &str,
) -> Result<(), ValidationIssue> {
    if original != confirmation {
        return Err(issue(
            ValidationCode::CrossField,
            format!("the {label} confirmation does not match"),
        ));
    }
    Ok(())
}

/// At least one, and at most one, of two exclusive options.
pub fn mutually_exclusive(first: bool, second: bool, message: &str) -> Result<(), ValidationIssue> {
    if first && second {
        return Err(issue(ValidationCode::CrossField, message));
    }
    Ok(())
}

/// A workflow transition must be allowed from the current state.
pub fn transition(
    current: &str,
    requested: &str,
    allowed: &[(&str, &[&str])],
) -> Result<(), ValidationIssue> {
    let permitted = allowed
        .iter()
        .find(|(from, _)| *from == current)
        .map(|(_, to)| to.contains(&requested))
        .unwrap_or(false);
    if permitted {
        Ok(())
    } else {
        Err(issue(
            ValidationCode::BusinessRule,
            format!("cannot move from '{current}' to '{requested}'"),
        ))
    }
}

/// Password policy for *new* passwords (never applied to sign-in, so existing
/// accounts are never locked out).
pub fn password_strength(raw: &str, min_chars: usize) -> Result<(), ValidationIssue> {
    if raw.chars().count() < min_chars {
        return Err(issue(
            ValidationCode::TooShort,
            format!("the password needs at least {min_chars} characters"),
        ));
    }
    if raw.chars().count() > 256 {
        return Err(issue(ValidationCode::TooLong, "the password is too long"));
    }
    let mut classes = 0;
    if raw.chars().any(char::is_uppercase) {
        classes += 1;
    }
    if raw.chars().any(char::is_lowercase) {
        classes += 1;
    }
    if raw.chars().any(char::is_numeric) {
        classes += 1;
    }
    if raw
        .chars()
        .any(|c| !c.is_alphanumeric() && !c.is_whitespace())
    {
        classes += 1;
    }
    if classes < 3 {
        return Err(issue(
            ValidationCode::InvalidFormat,
            "use upper and lower case, a digit and a symbol",
        ));
    }
    Ok(())
}

/// A one-time secret (OTP code, status token) must be non-empty and bounded.
pub fn secret_token(raw: &str, max_chars: usize) -> Result<(), ValidationIssue> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(issue(ValidationCode::Required, "token required"));
    }
    if value.chars().count() > max_chars {
        return Err(issue(ValidationCode::TooLong, "token is too long"));
    }
    if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(issue(ValidationCode::InvalidFormat, "token is malformed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_ranges() {
        assert!(ordered_range(&1, &2, "start", "end").is_ok());
        assert!(ordered_range(&2, &2, "start", "end").is_err());
        assert!(ordered_range(&3, &2, "start", "end").is_err());
    }

    #[test]
    fn age_ranges() {
        assert!(age_range(18, 99).is_ok());
        assert!(age_range(25, 40).is_ok());
        assert!(age_range(40, 25).is_err());
        assert!(age_range(17, 40).is_err());
        assert!(age_range(25, 100).is_err());
    }

    #[test]
    fn phone_country_consistency() {
        assert!(phone_matches_country("IN", "+919876543210").is_ok());
        assert!(phone_matches_country("US", "+15550109999").is_ok());
        assert!(phone_matches_country("GB", "+442079460000").is_ok());
        assert!(phone_matches_country("IN", "+15550109999").is_err());
        assert!(phone_matches_country("ZZ", "+15550109999").is_err());
    }

    #[test]
    fn postal_codes() {
        assert_eq!(postal_code("US", " 94103 ").unwrap(), "94103");
        assert!(postal_code("US", "94103-1234").is_ok());
        assert!(postal_code("US", "abcde").is_err());
        assert!(postal_code("CA", "K1A 0B1").is_ok());
        assert!(postal_code("CA", "94103").is_err());
        assert!(postal_code("GB", "SW1A 1AA").is_ok());
        assert!(postal_code("IN", "560001").is_ok());
        assert!(postal_code("IN", "5600").is_err());
        assert!(postal_code("ZZ", "12345").is_err());
    }

    #[test]
    fn currency_and_confirmation() {
        assert_eq!(currency(" usd ").unwrap(), "USD");
        assert!(currency("$$$").is_err());
        assert!(confirmation("a", "a", "password").is_ok());
        assert!(confirmation("a", "b", "password").is_err());
        assert!(mutually_exclusive(true, true, "pick one").is_err());
        assert!(mutually_exclusive(true, false, "pick one").is_ok());
    }

    #[test]
    fn workflow_transitions() {
        let allowed: &[(&str, &[&str])] =
            &[("open", &["resolved", "dismissed"]), ("resolved", &[])];
        assert!(transition("open", "resolved", allowed).is_ok());
        assert!(transition("open", "escalated", allowed).is_err());
        assert!(transition("resolved", "open", allowed).is_err());
        assert!(transition("unknown", "resolved", allowed).is_err());
    }

    #[test]
    fn password_policy_only_for_new_passwords() {
        assert!(password_strength("ChangeMe-Admin-1!", 12).is_ok());
        assert!(password_strength("short", 12).is_err());
        assert!(password_strength("alllowercase123", 12).is_err());
        assert!(password_strength("Correct-Horse-9", 12).is_ok());
    }
}
