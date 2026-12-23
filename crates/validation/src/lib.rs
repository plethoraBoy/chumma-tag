//! The shared validation engine for every ChummaTag surface.
//!
//! One dependency-free crate so the Rust services and the Rune mobile client
//! enforce the same rules: field-purpose-aware text validation, international
//! country metadata, phone parsing, cross-field and business checks, content
//! classification, and upload sniffing.
//!
//! Design rules:
//! - Deterministic validators first. Nothing here calls a network or a model.
//! - Validation never silently changes the meaning of user content: values are
//!   either trimmed (outer whitespace only) or rejected with a typed issue.
//! - Every rejection carries a [`ValidationCode`] so the API envelope and the
//!   client can agree on stable, machine-readable error codes.
//! - Semantic or AI-assisted checks may *add* a signal or ask for review, but
//!   they can never replace these deterministic rules for security-sensitive
//!   decisions.

pub mod classify;
pub mod country;
pub mod cross;
pub mod error;
pub mod fields;
pub mod media;
pub mod phone;
pub mod text;

pub use classify::{classify, Classification, ContentClass, DetectedContent, Expectation, Signals};
pub use country::{all as all_countries, Country, PostalRule};
pub use error::{ValidationCategory, ValidationCode, ValidationIssue};
pub use fields::{
    validate_amount, validate_bio, validate_digit_code, validate_display_name, validate_email,
    validate_language_tag, validate_message, validate_otp_code, validate_person_name,
    validate_text, validate_username, FieldLimits, TextPurpose, ValidatedText,
};
pub use phone::{parse_phone, PhoneNumber};
pub use text::Script;
