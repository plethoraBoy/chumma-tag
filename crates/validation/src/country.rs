//! Centralized international metadata: ISO 3166-1 countries, their dialling
//! codes, currencies and postal-code rules.
//!
//! One table is the single source of truth for every service and the mobile
//! client. A country is never hardcoded in a handler. Where this table is
//! deliberately permissive (a postal system marked [`PostalRule::Unused`], a
//! wide national-number range) it can only fail to reject, never wrongly
//! reject a legitimate international value.

/// How a country's postal codes are shaped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostalRule {
    /// No postal-code system (or one we deliberately do not constrain).
    Unused,
    /// Digits only, with the allowed lengths.
    Digits { lengths: &'static [u8] },
    /// Alternatives over `9` (digit), `A` (ASCII letter), `X` (alphanumeric)
    /// and literals. Whitespace in the input is ignored.
    Mask {
        alternatives: &'static [&'static str],
    },
    /// Lenient alphanumeric form for systems with many shapes.
    Alnum { min: u8, max: u8 },
}

impl PostalRule {
    pub fn matches(&self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        match self {
            Self::Unused => true,
            Self::Digits { lengths } => {
                trimmed.chars().all(|c| c.is_ascii_digit())
                    && lengths.contains(&(trimmed.len() as u8))
            }
            Self::Mask { alternatives } => {
                let value: String = trimmed
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .flat_map(char::to_uppercase)
                    .collect();
                alternatives
                    .iter()
                    .any(|pattern| mask_matches(pattern, &value))
            }
            Self::Alnum { min, max } => {
                let count = trimmed.chars().filter(|c| !c.is_whitespace()).count();
                (*min as usize..=*max as usize).contains(&count)
                    && trimmed
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
            }
        }
    }
}

fn mask_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    if pattern.len() != value.len() {
        return false;
    }
    pattern
        .iter()
        .zip(value.iter())
        .all(|(expected, actual)| match expected {
            '9' => actual.is_ascii_digit(),
            'A' => actual.is_ascii_uppercase(),
            'X' => actual.is_ascii_alphanumeric(),
            literal => literal == actual,
        })
}

/// One country's metadata. `national_number` is the plausible count of digits
/// after the dialling code (E.164 national significant number).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Country {
    pub iso2: &'static str,
    pub name: &'static str,
    pub dial_code: &'static str,
    pub currency: &'static str,
    pub postal: PostalRule,
    pub national_number: (u8, u8),
}

impl Country {
    /// Look up a country by ISO 3166-1 alpha-2 (case-insensitive).
    pub fn from_iso2(raw: &str) -> Option<&'static Country> {
        let wanted = raw.trim();
        COUNTRIES
            .iter()
            .find(|country| country.iso2.eq_ignore_ascii_case(wanted))
    }

    /// Every country sharing a dialling code, primary country first.
    pub fn from_dial_code(dial: &str) -> impl Iterator<Item = &'static Country> {
        let wanted: String = dial.chars().filter(char::is_ascii_digit).collect();
        COUNTRIES
            .iter()
            .filter(move |country| country.dial_code == wanted)
    }

    /// The longest dialling code that is a prefix of `digits`, if any.
    pub fn dial_prefix(digits: &str) -> Option<(&'static str, &'static Country)> {
        for len in (1..=3).rev() {
            if digits.len() < len {
                continue;
            }
            let prefix = &digits[..len];
            if let Some(country) = Self::from_dial_code(prefix).next() {
                return Some((country.dial_code, country));
            }
        }
        None
    }

    pub fn postal_matches(&self, raw: &str) -> bool {
        self.postal.matches(raw)
    }

    pub fn currency(&self) -> &'static str {
        self.currency
    }

    /// Whether `national` has a plausible length for this country.
    pub fn accepts_national_length(&self, national_len: usize) -> bool {
        let (min, max) = self.national_number;
        national_len >= min as usize && national_len <= max as usize
    }
}

/// Every country in the metadata table.
pub fn all() -> &'static [Country] {
    COUNTRIES
}

/// Look up a currency code, e.g. to reject `"$$$"` or an unsupported currency.
pub fn is_known_currency(code: &str) -> bool {
    let code = code.trim();
    !code.is_empty()
        && COUNTRIES
            .iter()
            .any(|country| country.currency.eq_ignore_ascii_case(code))
}

/// Primary country for a dialling code (the first listed for shared codes).
pub fn primary_for_dial_code(dial: &str) -> Option<&'static Country> {
    Country::from_dial_code(dial).next()
}

macro_rules! country {
    ($iso:literal, $name:literal, $dial:literal, $currency:literal) => {
        Country {
            iso2: $iso,
            name: $name,
            dial_code: $dial,
            currency: $currency,
            postal: PostalRule::Unused,
            national_number: (4, 12),
        }
    };
    ($iso:literal, $name:literal, $dial:literal, $currency:literal, postal: $postal:expr) => {
        Country {
            iso2: $iso,
            name: $name,
            dial_code: $dial,
            currency: $currency,
            postal: $postal,
            national_number: (4, 12),
        }
    };
    ($iso:literal, $name:literal, $dial:literal, $currency:literal, nsn: $nsn:expr) => {
        Country {
            iso2: $iso,
            name: $name,
            dial_code: $dial,
            currency: $currency,
            postal: PostalRule::Unused,
            national_number: $nsn,
        }
    };
    ($iso:literal, $name:literal, $dial:literal, $currency:literal, postal: $postal:expr, nsn: $nsn:expr) => {
        Country {
            iso2: $iso,
            name: $name,
            dial_code: $dial,
            currency: $currency,
            postal: $postal,
            national_number: $nsn,
        }
    };
}

// Countries sharing a dialling code are ordered primary first (United States
// before Canada, United Kingdom before its crown dependencies, ...).
#[rustfmt::skip]
pub static COUNTRIES: &[Country] = &[
    // --- North America and the Caribbean -----------------------------------
    country!("US", "United States", "1", "USD", postal: PostalRule::Mask { alternatives: &["99999", "99999-9999"] }, nsn: (10, 10)),
    country!("CA", "Canada", "1", "CAD", postal: PostalRule::Mask { alternatives: &["A9A9A9"] }, nsn: (10, 10)),
    country!("PR", "Puerto Rico", "1", "USD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("DO", "Dominican Republic", "1", "DOP", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("JM", "Jamaica", "1", "JMD", nsn: (10, 10)),
    country!("TT", "Trinidad and Tobago", "1", "TTD", nsn: (10, 10)),
    country!("BS", "Bahamas", "1", "BSD", nsn: (10, 10)),
    country!("BB", "Barbados", "1", "BBD", nsn: (10, 10)),
    country!("GD", "Grenada", "1", "XCD", nsn: (10, 10)),
    country!("LC", "Saint Lucia", "1", "XCD", nsn: (10, 10)),
    country!("VC", "Saint Vincent and the Grenadines", "1", "XCD", nsn: (10, 10)),
    country!("AG", "Antigua and Barbuda", "1", "XCD", nsn: (10, 10)),
    country!("DM", "Dominica", "1", "XCD", nsn: (10, 10)),
    country!("KN", "Saint Kitts and Nevis", "1", "XCD", nsn: (10, 10)),
    country!("GU", "Guam", "1", "USD", nsn: (10, 10)),
    country!("MP", "Northern Mariana Islands", "1", "USD", nsn: (10, 10)),
    country!("VI", "U.S. Virgin Islands", "1", "USD", nsn: (10, 10)),
    country!("AS", "American Samoa", "1", "USD", nsn: (10, 10)),
    country!("MX", "Mexico", "52", "MXN", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("GT", "Guatemala", "502", "GTQ", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("BZ", "Belize", "501", "BZD", nsn: (7, 7)),
    country!("SV", "El Salvador", "503", "USD", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("HN", "Honduras", "504", "HNL", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("NI", "Nicaragua", "505", "NIO", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("CR", "Costa Rica", "506", "CRC", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("PA", "Panama", "507", "PAB", nsn: (7, 8)),
    country!("CU", "Cuba", "53", "CUP", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("HT", "Haiti", "509", "HTG", nsn: (8, 8)),
    country!("BM", "Bermuda", "1", "BMD", nsn: (10, 10)),
    country!("KY", "Cayman Islands", "1", "KYD", nsn: (10, 10)),
    country!("VG", "British Virgin Islands", "1", "USD", nsn: (10, 10)),
    country!("AI", "Anguilla", "1", "XCD", nsn: (10, 10)),
    country!("MS", "Montserrat", "1", "XCD", nsn: (10, 10)),
    country!("TC", "Turks and Caicos Islands", "1", "USD", nsn: (10, 10)),
    country!("AW", "Aruba", "297", "AWG", nsn: (7, 7)),
    country!("CW", "Curaçao", "599", "ANG", nsn: (8, 8)),
    country!("SX", "Sint Maarten", "1", "ANG", nsn: (10, 10)),
    country!("BQ", "Caribbean Netherlands", "599", "USD", nsn: (8, 8)),

    // --- South America ------------------------------------------------------
    country!("BR", "Brazil", "55", "BRL", postal: PostalRule::Mask { alternatives: &["99999-999", "99999999"] }, nsn: (10, 11)),
    country!("AR", "Argentina", "54", "ARS", postal: PostalRule::Alnum { min: 6, max: 8 }, nsn: (10, 10)),
    country!("CL", "Chile", "56", "CLP", postal: PostalRule::Digits { lengths: &[7] }, nsn: (9, 9)),
    country!("CO", "Colombia", "57", "COP", postal: PostalRule::Digits { lengths: &[6] }, nsn: (10, 10)),
    country!("PE", "Peru", "51", "PEN", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 9)),
    country!("VE", "Venezuela", "58", "VES", postal: PostalRule::Digits { lengths: &[4] }, nsn: (10, 10)),
    country!("EC", "Ecuador", "593", "USD", postal: PostalRule::Digits { lengths: &[6] }, nsn: (8, 9)),
    country!("BO", "Bolivia", "591", "BOB", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("PY", "Paraguay", "595", "PYG", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("UY", "Uruguay", "598", "UYU", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("GY", "Guyana", "592", "GYD", nsn: (7, 7)),
    country!("SR", "Suriname", "597", "SRD", nsn: (7, 7)),
    country!("GF", "French Guiana", "594", "EUR", nsn: (9, 9)),
    country!("FK", "Falkland Islands", "500", "FKP", nsn: (5, 5)),

    // --- Europe -------------------------------------------------------------
    country!("GB", "United Kingdom", "44", "GBP", postal: PostalRule::Mask { alternatives: &["A99AA", "A999AA", "A9A9AA", "AA99AA", "AA999AA", "AA9A9AA"] }, nsn: (9, 10)),
    country!("IE", "Ireland", "353", "EUR", postal: PostalRule::Alnum { min: 5, max: 8 }, nsn: (7, 9)),
    country!("FR", "France", "33", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("DE", "Germany", "49", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (5, 11)),
    country!("IT", "Italy", "39", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (6, 11)),
    country!("ES", "Spain", "34", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("PT", "Portugal", "351", "EUR", postal: PostalRule::Mask { alternatives: &["9999-999"] }, nsn: (9, 9)),
    country!("NL", "Netherlands", "31", "EUR", postal: PostalRule::Mask { alternatives: &["9999AA"] }, nsn: (9, 9)),
    country!("BE", "Belgium", "32", "EUR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 9)),
    country!("LU", "Luxembourg", "352", "EUR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (6, 9)),
    country!("CH", "Switzerland", "41", "CHF", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("AT", "Austria", "43", "EUR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (7, 13)),
    country!("PL", "Poland", "48", "PLN", postal: PostalRule::Mask { alternatives: &["99-999"] }, nsn: (9, 9)),
    country!("CZ", "Czechia", "420", "CZK", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("SK", "Slovakia", "421", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("HU", "Hungary", "36", "HUF", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 9)),
    country!("RO", "Romania", "40", "RON", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 9)),
    country!("BG", "Bulgaria", "359", "BGN", postal: PostalRule::Digits { lengths: &[4] }, nsn: (7, 9)),
    country!("GR", "Greece", "30", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("SE", "Sweden", "46", "SEK", postal: PostalRule::Mask { alternatives: &["999 99"] }, nsn: (7, 9)),
    country!("NO", "Norway", "47", "NOK", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("DK", "Denmark", "45", "DKK", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("FI", "Finland", "358", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (6, 10)),
    country!("AX", "Åland Islands", "358", "EUR", nsn: (6, 10)),
    country!("IS", "Iceland", "354", "ISK", postal: PostalRule::Digits { lengths: &[3] }, nsn: (7, 7)),
    country!("EE", "Estonia", "372", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (7, 8)),
    country!("LV", "Latvia", "371", "EUR", postal: PostalRule::Mask { alternatives: &["LV-9999"] }, nsn: (8, 8)),
    country!("LT", "Lithuania", "370", "EUR", postal: PostalRule::Mask { alternatives: &["LT-99999"] }, nsn: (8, 8)),
    country!("MD", "Moldova", "373", "MDL", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("UA", "Ukraine", "380", "UAH", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("BY", "Belarus", "375", "BYN", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 9)),
    country!("RU", "Russian Federation", "7", "RUB", postal: PostalRule::Digits { lengths: &[6] }, nsn: (10, 10)),
    country!("KZ", "Kazakhstan", "7", "KZT", postal: PostalRule::Digits { lengths: &[6] }, nsn: (10, 10)),
    country!("RS", "Serbia", "381", "RSD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 9)),
    country!("HR", "Croatia", "385", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 9)),
    country!("SI", "Slovenia", "386", "EUR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("BA", "Bosnia and Herzegovina", "387", "BAM", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("MK", "North Macedonia", "389", "MKD", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("ME", "Montenegro", "382", "EUR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("XK", "Kosovo", "383", "EUR", nsn: (8, 8)),
    country!("AL", "Albania", "355", "ALL", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 9)),
    country!("MT", "Malta", "356", "EUR", postal: PostalRule::Mask { alternatives: &["AAA9999"] }, nsn: (8, 8)),
    country!("CY", "Cyprus", "357", "EUR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("GI", "Gibraltar", "350", "GIP", nsn: (8, 8)),
    country!("AD", "Andorra", "376", "EUR", nsn: (6, 9)),
    country!("MC", "Monaco", "377", "EUR", nsn: (8, 9)),
    country!("SM", "San Marino", "378", "EUR", nsn: (6, 10)),
    country!("VA", "Vatican City", "39", "EUR", nsn: (6, 11)),
    country!("LI", "Liechtenstein", "423", "CHF", nsn: (7, 9)),
    country!("FO", "Faroe Islands", "298", "DKK", nsn: (6, 6)),
    country!("GL", "Greenland", "299", "DKK", nsn: (6, 6)),
    country!("GG", "Guernsey", "44", "GBP", nsn: (9, 10)),
    country!("IM", "Isle of Man", "44", "GBP", nsn: (9, 10)),
    country!("JE", "Jersey", "44", "GBP", nsn: (9, 10)),

    // --- Africa -------------------------------------------------------------
    country!("NG", "Nigeria", "234", "NGN", postal: PostalRule::Digits { lengths: &[6] }, nsn: (7, 10)),
    country!("GH", "Ghana", "233", "GHS", postal: PostalRule::Alnum { min: 5, max: 8 }, nsn: (9, 9)),
    country!("KE", "Kenya", "254", "KES", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("TZ", "Tanzania", "255", "TZS", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("UG", "Uganda", "256", "UGX", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("ZA", "South Africa", "27", "ZAR", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("EG", "Egypt", "20", "EGP", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 10)),
    country!("MA", "Morocco", "212", "MAD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("EH", "Western Sahara", "212", "MAD", nsn: (9, 9)),
    country!("DZ", "Algeria", "213", "DZD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("TN", "Tunisia", "216", "TND", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("LY", "Libya", "218", "LYD", nsn: (9, 9)),
    country!("ET", "Ethiopia", "251", "ETB", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("SO", "Somalia", "252", "SOS", nsn: (7, 9)),
    country!("SD", "Sudan", "249", "SDG", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("SS", "South Sudan", "211", "SSP", nsn: (9, 9)),
    country!("CM", "Cameroon", "237", "XAF", nsn: (9, 9)),
    country!("CI", "Côte d'Ivoire", "225", "XOF", nsn: (8, 10)),
    country!("SN", "Senegal", "221", "XOF", nsn: (9, 9)),
    country!("ML", "Mali", "223", "XOF", nsn: (8, 8)),
    country!("BF", "Burkina Faso", "226", "XOF", nsn: (8, 8)),
    country!("NE", "Niger", "227", "XOF", nsn: (8, 8)),
    country!("TG", "Togo", "228", "XOF", nsn: (8, 8)),
    country!("BJ", "Benin", "229", "XOF", nsn: (8, 8)),
    country!("GN", "Guinea", "224", "GNF", nsn: (8, 9)),
    country!("SL", "Sierra Leone", "232", "SLL", nsn: (8, 8)),
    country!("LR", "Liberia", "231", "LRD", nsn: (7, 8)),
    country!("GM", "Gambia", "220", "GMD", nsn: (7, 7)),
    country!("GW", "Guinea-Bissau", "245", "XOF", nsn: (7, 9)),
    country!("MR", "Mauritania", "222", "MRU", nsn: (8, 8)),
    country!("AO", "Angola", "244", "AOA", nsn: (9, 9)),
    country!("MZ", "Mozambique", "258", "MZN", nsn: (9, 9)),
    country!("ZM", "Zambia", "260", "ZMW", nsn: (9, 9)),
    country!("ZW", "Zimbabwe", "263", "ZWL", nsn: (9, 10)),
    country!("MW", "Malawi", "265", "MWK", nsn: (9, 9)),
    country!("BW", "Botswana", "267", "BWP", nsn: (8, 8)),
    country!("NA", "Namibia", "264", "NAD", nsn: (9, 9)),
    country!("LS", "Lesotho", "266", "LSL", nsn: (8, 8)),
    country!("SZ", "Eswatini", "268", "SZL", nsn: (8, 8)),
    country!("MG", "Madagascar", "261", "MGA", nsn: (9, 9)),
    country!("MU", "Mauritius", "230", "MUR", nsn: (7, 8)),
    country!("SC", "Seychelles", "248", "SCR", nsn: (7, 7)),
    country!("RW", "Rwanda", "250", "RWF", nsn: (9, 9)),
    country!("BI", "Burundi", "257", "BIF", nsn: (8, 8)),
    country!("CD", "DR Congo", "243", "CDF", nsn: (9, 9)),
    country!("CG", "Congo", "242", "XAF", nsn: (9, 9)),
    country!("GA", "Gabon", "241", "XAF", nsn: (8, 8)),
    country!("GQ", "Equatorial Guinea", "240", "XAF", nsn: (9, 9)),
    country!("TD", "Chad", "235", "XAF", nsn: (8, 8)),
    country!("CF", "Central African Republic", "236", "XAF", nsn: (8, 8)),
    country!("DJ", "Djibouti", "253", "DJF", nsn: (8, 8)),
    country!("ER", "Eritrea", "291", "ERN", nsn: (7, 7)),
    country!("CV", "Cabo Verde", "238", "CVE", nsn: (7, 7)),
    country!("ST", "São Tomé and Príncipe", "239", "STN", nsn: (7, 7)),
    country!("KM", "Comoros", "269", "KMF", nsn: (7, 7)),
    country!("RE", "Réunion", "262", "EUR", nsn: (9, 9)),
    country!("YT", "Mayotte", "262", "EUR", nsn: (9, 9)),

    // --- Middle East and Central Asia ---------------------------------------
    country!("AE", "United Arab Emirates", "971", "AED", nsn: (9, 9)),
    country!("SA", "Saudi Arabia", "966", "SAR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("QA", "Qatar", "974", "QAR", nsn: (8, 8)),
    country!("KW", "Kuwait", "965", "KWD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("BH", "Bahrain", "973", "BHD", postal: PostalRule::Digits { lengths: &[3, 4] }, nsn: (8, 8)),
    country!("OM", "Oman", "968", "OMR", postal: PostalRule::Digits { lengths: &[3] }, nsn: (8, 8)),
    country!("JO", "Jordan", "962", "JOD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("LB", "Lebanon", "961", "LBP", nsn: (7, 8)),
    country!("SY", "Syrian Arab Republic", "963", "SYP", nsn: (8, 9)),
    country!("IQ", "Iraq", "964", "IQD", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("IR", "Iran", "98", "IRR", postal: PostalRule::Digits { lengths: &[10] }, nsn: (10, 10)),
    country!("IL", "Israel", "972", "ILS", postal: PostalRule::Digits { lengths: &[7] }, nsn: (9, 9)),
    country!("PS", "Palestine", "970", "ILS", nsn: (8, 9)),
    country!("YE", "Yemen", "967", "YER", nsn: (8, 9)),
    country!("TR", "Türkiye", "90", "TRY", postal: PostalRule::Digits { lengths: &[5] }, nsn: (10, 10)),
    country!("GE", "Georgia", "995", "GEL", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("AM", "Armenia", "374", "AMD", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 8)),
    country!("AZ", "Azerbaijan", "994", "AZN", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("UZ", "Uzbekistan", "998", "UZS", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 9)),
    country!("KG", "Kyrgyzstan", "996", "KGS", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 9)),
    country!("TJ", "Tajikistan", "992", "TJS", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 9)),
    country!("TM", "Turkmenistan", "993", "TMT", postal: PostalRule::Digits { lengths: &[6] }, nsn: (8, 8)),

    // --- Asia ---------------------------------------------------------------
    country!("IN", "India", "91", "INR", postal: PostalRule::Digits { lengths: &[6] }, nsn: (10, 10)),
    country!("PK", "Pakistan", "92", "PKR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 10)),
    country!("BD", "Bangladesh", "880", "BDT", postal: PostalRule::Digits { lengths: &[4] }, nsn: (10, 10)),
    country!("LK", "Sri Lanka", "94", "LKR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("NP", "Nepal", "977", "NPR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (7, 10)),
    country!("BT", "Bhutan", "975", "BTN", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("MV", "Maldives", "960", "MVR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (7, 7)),
    country!("AF", "Afghanistan", "93", "AFN", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("CN", "China", "86", "CNY", postal: PostalRule::Digits { lengths: &[6] }, nsn: (11, 11)),
    country!("JP", "Japan", "81", "JPY", postal: PostalRule::Mask { alternatives: &["999-9999", "9999999"] }, nsn: (9, 10)),
    country!("KR", "Republic of Korea", "82", "KRW", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 10)),
    country!("KP", "North Korea", "850", "KPW", nsn: (8, 10)),
    country!("TW", "Taiwan", "886", "TWD", postal: PostalRule::Digits { lengths: &[3, 5] }, nsn: (9, 9)),
    country!("HK", "Hong Kong", "852", "HKD", nsn: (8, 8)),
    country!("MO", "Macao", "853", "MOP", nsn: (8, 8)),
    country!("SG", "Singapore", "65", "SGD", postal: PostalRule::Digits { lengths: &[6] }, nsn: (8, 8)),
    country!("MY", "Malaysia", "60", "MYR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 10)),
    country!("TH", "Thailand", "66", "THB", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 9)),
    country!("VN", "Viet Nam", "84", "VND", postal: PostalRule::Digits { lengths: &[6] }, nsn: (9, 10)),
    country!("ID", "Indonesia", "62", "IDR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (9, 12)),
    country!("PH", "Philippines", "63", "PHP", postal: PostalRule::Digits { lengths: &[4] }, nsn: (10, 10)),
    country!("KH", "Cambodia", "855", "KHR", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 9)),
    country!("LA", "Lao PDR", "856", "LAK", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 10)),
    country!("MM", "Myanmar", "95", "MMK", postal: PostalRule::Digits { lengths: &[5] }, nsn: (7, 10)),
    country!("MN", "Mongolia", "976", "MNT", postal: PostalRule::Digits { lengths: &[5] }, nsn: (8, 8)),
    country!("BN", "Brunei", "673", "BND", postal: PostalRule::Alnum { min: 6, max: 6 }, nsn: (7, 7)),
    country!("TL", "Timor-Leste", "670", "USD", nsn: (8, 8)),

    // --- Oceania ------------------------------------------------------------
    country!("AU", "Australia", "61", "AUD", postal: PostalRule::Digits { lengths: &[4] }, nsn: (9, 9)),
    country!("NZ", "New Zealand", "64", "NZD", postal: PostalRule::Digits { lengths: &[4] }, nsn: (8, 10)),
    country!("FJ", "Fiji", "679", "FJD", nsn: (7, 7)),
    country!("PG", "Papua New Guinea", "675", "PGK", nsn: (8, 8)),
    country!("SB", "Solomon Islands", "677", "SBD", nsn: (5, 7)),
    country!("VU", "Vanuatu", "678", "VUV", nsn: (5, 7)),
    country!("WS", "Samoa", "685", "WST", nsn: (5, 7)),
    country!("TO", "Tonga", "676", "TOP", nsn: (5, 7)),
    country!("KI", "Kiribati", "686", "AUD", nsn: (5, 8)),
    country!("FM", "Micronesia", "691", "USD", nsn: (7, 7)),
    country!("MH", "Marshall Islands", "692", "USD", nsn: (7, 7)),
    country!("PW", "Palau", "680", "USD", nsn: (7, 7)),
    country!("NR", "Nauru", "674", "AUD", nsn: (7, 7)),
    country!("TV", "Tuvalu", "688", "AUD", nsn: (5, 7)),
    country!("CK", "Cook Islands", "682", "NZD", nsn: (5, 5)),
    country!("NU", "Niue", "683", "NZD", nsn: (4, 7)),
    country!("PF", "French Polynesia", "689", "XPF", nsn: (8, 8)),
    country!("NC", "New Caledonia", "687", "XPF", nsn: (6, 6)),
    country!("WF", "Wallis and Futuna", "681", "XPF", nsn: (6, 6)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_well_formed_and_findable() {
        for country in COUNTRIES {
            assert_eq!(country.iso2.len(), 2, "{}", country.name);
            assert!(country.iso2.chars().all(|c| c.is_ascii_uppercase()));
            assert!(!country.dial_code.is_empty(), "{}", country.name);
            assert!(country.dial_code.len() <= 3, "{}", country.name);
            assert!(country.dial_code.chars().all(|c| c.is_ascii_digit()));
            assert_eq!(country.currency.len(), 3, "{}", country.name);
            assert!(country.national_number.0 <= country.national_number.1);
            assert!(Country::from_iso2(country.iso2).is_some());
        }
        let mut iso2: Vec<&str> = COUNTRIES.iter().map(|c| c.iso2).collect();
        iso2.sort_unstable();
        iso2.dedup();
        assert_eq!(iso2.len(), COUNTRIES.len(), "duplicate ISO codes");
    }

    #[test]
    fn iso_lookup_is_case_insensitive_and_rejects_unknown() {
        assert_eq!(Country::from_iso2("in").unwrap().iso2, "IN");
        assert_eq!(Country::from_iso2("US").unwrap().currency, "USD");
        assert!(Country::from_iso2("ZZ").is_none());
        assert!(Country::from_iso2("USA").is_none());
    }

    #[test]
    fn primary_country_leads_shared_dial_codes() {
        assert_eq!(primary_for_dial_code("1").unwrap().iso2, "US");
        assert_eq!(primary_for_dial_code("44").unwrap().iso2, "GB");
        assert_eq!(primary_for_dial_code("7").unwrap().iso2, "RU");
        assert_eq!(primary_for_dial_code("262").unwrap().iso2, "RE");
    }

    #[test]
    fn postal_masks_match_only_the_right_shapes() {
        let us = Country::from_iso2("US").unwrap();
        assert!(us.postal_matches("94103"));
        assert!(us.postal_matches("94103-1234"));
        assert!(!us.postal_matches("9410"));
        assert!(!us.postal_matches("123456"));
        let ca = Country::from_iso2("CA").unwrap();
        assert!(ca.postal_matches("K1A 0B1"));
        assert!(!ca.postal_matches("12345"));
        let gb = Country::from_iso2("GB").unwrap();
        assert!(gb.postal_matches("SW1A 1AA"));
        assert!(gb.postal_matches("E1 6AN"));
        assert!(!gb.postal_matches("ZZZ"));
        let de = Country::from_iso2("DE").unwrap();
        assert!(de.postal_matches("10115"));
        assert!(!de.postal_matches("1011"));
        let in_ = Country::from_iso2("IN").unwrap();
        assert!(in_.postal_matches("560001"));
        assert!(!in_.postal_matches("5600"));
    }

    #[test]
    fn unknown_postal_systems_do_not_reject() {
        let ae = Country::from_iso2("AE").unwrap();
        assert!(ae.postal_matches("anything goes"));
    }

    #[test]
    fn currency_lookup_uses_the_same_metadata() {
        assert!(is_known_currency("INR"));
        assert!(is_known_currency("usd"));
        assert!(!is_known_currency("$$$"));
        assert!(!is_known_currency(""));
    }
}
