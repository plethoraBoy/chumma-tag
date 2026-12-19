//! Phone-number hygiene. Numbers are the primary login identifier, so they are
//! normalized to a canonical `+<digits>` form before they ever reach storage.

/// Normalize a user supplied phone number to E.164-ish canonical form.
///
/// Accepts spaces, dashes and parentheses; strips a leading `00`; requires an
/// explicit country code (leading `+`) so we never guess a region.
pub fn normalize_phone(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let mut digits = String::with_capacity(trimmed.len());
    let mut had_plus = false;
    for (i, ch) in trimmed.chars().enumerate() {
        match ch {
            '+' if i == 0 => had_plus = true,
            '0'..='9' => digits.push(ch),
            ' ' | '-' | '(' | ')' | '.' => {}
            other => return Err(format!("unexpected character '{other}' in phone number")),
        }
    }
    if digits.starts_with("00") {
        digits.drain(..2);
        had_plus = true;
    }
    if !had_plus {
        return Err("phone number must start with '+' and a country code".into());
    }
    if !(8..=15).contains(&digits.len()) {
        return Err("phone number must contain 8 to 15 digits".into());
    }
    Ok(format!("+{digits}"))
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
    }
}
