//! Standardized validation codes and the typed issue every validator returns.

use std::fmt;

/// Stable, machine-readable validation codes.
///
/// These are part of the API contract: the error envelope's `code` is exactly
/// [`ValidationCode::as_str`], so clients can branch on them without parsing
/// prose. Codes are never renamed, only added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValidationCode {
    /// A required value was missing or blank.
    Required,
    TooShort,
    TooLong,
    /// The value is malformed (bad syntax, bad shape).
    InvalidFormat,
    /// The value is well-formed but is the wrong kind of content for the field
    /// (a phone number in a name field, a sentence in an OTP field, ...).
    WrongContentType,
    /// The value makes no sense (all one repeated digit, impossible date, ...).
    Nonsensical,
    /// The value carries active markup or an injection payload.
    MaliciousMarkup,
    /// Bidi overrides, embedded NULs or other unsafe Unicode controls.
    UnsafeUnicode,
    /// A business rule rejected the value (workflow state, quotas, ...).
    BusinessRule,
    /// Two or more fields disagree with each other.
    CrossField,
    /// The value is not one of the supported options.
    UnsupportedValue,
    /// The value is a reserved or protected name.
    ReservedValue,
    /// Bytes are not valid UTF-8 / base64 / the declared encoding.
    InvalidEncoding,
    /// Content looks like abuse or an attack but is not proven malicious;
    /// callers may rate-limit or queue it for review.
    SuspiciousContent,
    /// Content may be legitimate but requires out-of-band verification
    /// (mailbox ownership, human review, ...).
    NeedsVerification,
    /// The declared MIME type does not match the actual bytes.
    MimeMismatch,
    /// A payload was present but empty.
    EmptyPayload,
    /// A payload exceeds the configured size limit.
    PayloadTooLarge,
    /// The value duplicates something that must be unique.
    Duplicate,
}

impl ValidationCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Required => "validation.required",
            Self::TooShort => "validation.too_short",
            Self::TooLong => "validation.too_long",
            Self::InvalidFormat => "validation.invalid_format",
            Self::WrongContentType => "validation.wrong_content_type",
            Self::Nonsensical => "validation.nonsensical",
            Self::MaliciousMarkup => "validation.malicious_markup",
            Self::UnsafeUnicode => "validation.unsafe_unicode",
            Self::BusinessRule => "validation.business_rule",
            Self::CrossField => "validation.cross_field",
            Self::UnsupportedValue => "validation.unsupported_value",
            Self::ReservedValue => "validation.reserved_value",
            Self::InvalidEncoding => "validation.invalid_encoding",
            Self::SuspiciousContent => "validation.suspicious_content",
            Self::NeedsVerification => "validation.needs_verification",
            Self::MimeMismatch => "validation.mime_mismatch",
            Self::EmptyPayload => "validation.empty_payload",
            Self::PayloadTooLarge => "validation.payload_too_large",
            Self::Duplicate => "validation.duplicate",
        }
    }

    /// Coarse bucket used to choose an HTTP status and UI treatment.
    pub fn category(self) -> ValidationCategory {
        match self {
            Self::Required
            | Self::TooShort
            | Self::TooLong
            | Self::InvalidFormat
            | Self::InvalidEncoding
            | Self::EmptyPayload
            | Self::PayloadTooLarge => ValidationCategory::Malformed,
            Self::WrongContentType | Self::Nonsensical | Self::UnsupportedValue => {
                ValidationCategory::Semantic
            }
            Self::MaliciousMarkup
            | Self::UnsafeUnicode
            | Self::SuspiciousContent
            | Self::MimeMismatch => ValidationCategory::Security,
            Self::BusinessRule
            | Self::CrossField
            | Self::ReservedValue
            | Self::NeedsVerification
            | Self::Duplicate => ValidationCategory::Business,
        }
    }
}

impl fmt::Display for ValidationCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Coarse bucket of a [`ValidationCode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationCategory {
    /// The request itself is malformed (400).
    Malformed,
    /// Well-formed but semantically invalid (422).
    Semantic,
    /// Security-relevant rejection (422, logged distinctly).
    Security,
    /// A business/workflow rule or cross-field mismatch (422/409).
    Business,
}

/// One validation failure with its stable code, a human message and the field
/// it belongs to (when the caller knows it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub code: ValidationCode,
    pub message: String,
    pub field: Option<String>,
}

impl ValidationIssue {
    pub fn new(code: ValidationCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
        }
    }

    /// Attach the request field this issue belongs to, for form UIs.
    pub fn for_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn is_security(&self) -> bool {
        self.code.category() == ValidationCategory::Security
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(f, "{field}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ValidationIssue {}
