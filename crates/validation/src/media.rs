//! Upload validation: the declared MIME type must match the actual bytes, and
//! image headers must describe a sane, non-huge picture.
//!
//! The server stores bytes it may later serve back to other people, so trusting
//! a client-declared `image/png` is not enough: a polyglot or a mislabeled file
//! must be caught before it is written.

use crate::error::{ValidationCode, ValidationIssue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaType {
    Png,
    Jpeg,
    Webp,
    Gif,
    Pdf,
    PlainText,
}

impl MediaType {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
            Self::Pdf => "application/pdf",
            Self::PlainText => "text/plain",
        }
    }

    pub fn is_image(self) -> bool {
        matches!(self, Self::Png | Self::Jpeg | Self::Webp | Self::Gif)
    }
}

fn issue(code: ValidationCode, message: impl Into<String>) -> ValidationIssue {
    ValidationIssue::new(code, message)
}

/// Identify bytes by their magic numbers. Text is only reported when the bytes
/// are valid UTF-8 without NULs; otherwise `None`.
pub fn sniff(bytes: &[u8]) -> Option<MediaType> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(MediaType::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(MediaType::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(MediaType::Webp);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(MediaType::Gif);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(MediaType::Pdf);
    }
    if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        return Some(MediaType::PlainText);
    }
    None
}

/// Maximum decoded image dimension accepted from a client.
pub const MAX_IMAGE_DIMENSION: u32 = 8192;

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut index = 2; // skip SOI
    while index + 9 < bytes.len() {
        if bytes[index] != 0xFF {
            index += 1;
            continue;
        }
        let marker = bytes[index + 1];
        // Standalone markers carry no length.
        if matches!(marker, 0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7) {
            index += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
        if length < 2 {
            return None;
        }
        // Start-of-frame markers hold the dimensions.
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let height = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
            let width = u16::from_be_bytes([bytes[index + 7], bytes[index + 8]]) as u32;
            return Some((width, height));
        }
        index += 2 + length;
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => {
            let width = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
            let height = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
            Some((width, height))
        }
        b"VP8L" => {
            if bytes[20] != 0x2F {
                return None;
            }
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let width = (bits & 0x3FFF) + 1;
            let height = ((bits >> 14) & 0x3FFF) + 1;
            Some((width, height))
        }
        b"VP8 " => {
            if bytes.len() < 30 {
                return None;
            }
            let width = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3FFF;
            let height = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3FFF;
            Some((width, height))
        }
        _ => None,
    }
}

/// Dimensions from an image header, when the format exposes them.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    match sniff(bytes)? {
        MediaType::Png => png_dimensions(bytes),
        MediaType::Jpeg => jpeg_dimensions(bytes),
        MediaType::Webp => webp_dimensions(bytes),
        _ => None,
    }
}

fn check_dimensions(bytes: &[u8]) -> Result<(), ValidationIssue> {
    if let Some((width, height)) = image_dimensions(bytes) {
        if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION
        {
            return Err(issue(
                ValidationCode::BusinessRule,
                format!("image dimensions must be between 1 and {MAX_IMAGE_DIMENSION} pixels"),
            ));
        }
        // More than 40 megapixels of decoded RGBA would be ~160 MB in memory.
        if u64::from(width) * u64::from(height) > 40_000_000 {
            return Err(issue(
                ValidationCode::BusinessRule,
                "that image is too large once decoded",
            ));
        }
    }
    Ok(())
}

/// Validate an avatar or chat image: non-empty, within `max_bytes`, declared as
/// png/jpeg/webp, and the bytes must actually be that format.
pub fn validate_image(
    declared_mime: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<MediaType, ValidationIssue> {
    if bytes.is_empty() {
        return Err(issue(ValidationCode::EmptyPayload, "the file is empty"));
    }
    if bytes.len() > max_bytes {
        return Err(issue(
            ValidationCode::PayloadTooLarge,
            "the file is too large",
        ));
    }
    let actual = sniff(bytes).ok_or_else(|| {
        issue(
            ValidationCode::InvalidFormat,
            "the file is not a supported image",
        )
    })?;
    let declared = declared_mime.trim().to_ascii_lowercase();
    let expected = match declared.as_str() {
        "image/png" => MediaType::Png,
        "image/jpeg" | "image/jpg" => MediaType::Jpeg,
        "image/webp" => MediaType::Webp,
        _ => {
            return Err(issue(
                ValidationCode::UnsupportedValue,
                "images must be png, jpeg or webp",
            ))
        }
    };
    if actual != expected {
        return Err(issue(
            ValidationCode::MimeMismatch,
            format!(
                "the file says {declared} but its contents are {}",
                actual.mime()
            ),
        ));
    }
    check_dimensions(bytes)?;
    Ok(actual)
}

/// Validate moderation evidence: png/jpeg/webp images or plain UTF-8 text.
pub fn validate_evidence(
    declared_mime: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<MediaType, ValidationIssue> {
    if bytes.is_empty() {
        return Err(issue(ValidationCode::EmptyPayload, "the evidence is empty"));
    }
    if bytes.len() > max_bytes {
        return Err(issue(
            ValidationCode::PayloadTooLarge,
            "the evidence is too large",
        ));
    }
    let declared = declared_mime.trim().to_ascii_lowercase();
    if declared == "text/plain" {
        let text = std::str::from_utf8(bytes).map_err(|_| {
            issue(
                ValidationCode::InvalidEncoding,
                "the text evidence is not valid UTF-8",
            )
        })?;
        if text.contains('\0') {
            return Err(issue(
                ValidationCode::InvalidEncoding,
                "the text evidence contains binary data",
            ));
        }
        // Allow ordinary text controls (newline, tab, carriage return) only.
        let printable = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
            .count();
        if text.chars().count() > 0 && printable * 10 < text.chars().count() * 9 {
            return Err(issue(
                ValidationCode::InvalidEncoding,
                "the text evidence is mostly binary",
            ));
        }
        return Ok(MediaType::PlainText);
    }
    validate_image(&declared, bytes, max_bytes)
}

/// A decoded attachment payload must be a supported image when it is not
/// end-to-end encrypted. Encrypted payloads are opaque by design and are only
/// size-checked by the caller.
pub fn validate_plain_attachment(
    declared_mime: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<MediaType, ValidationIssue> {
    validate_image(declared_mime, bytes, max_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_1PX: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
    ];
    const JPEG_HEAD: &[u8] = &[
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x20, 0x03, 0x01, 0x22, 0x00,
        0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
    ];

    #[test]
    fn sniffs_real_formats() {
        assert_eq!(sniff(PNG_1PX), Some(MediaType::Png));
        assert_eq!(sniff(JPEG_HEAD), Some(MediaType::Jpeg));
        assert_eq!(sniff(b"hello world"), Some(MediaType::PlainText));
        assert_eq!(sniff(&[0xFF, 0x00, 0x01]), None);
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.extend_from_slice(&[0; 20]);
        assert_eq!(sniff(&webp), Some(MediaType::Webp));
    }

    #[test]
    fn declared_mime_must_match_bytes() {
        assert_eq!(
            validate_image("image/png", PNG_1PX, 1024).unwrap(),
            MediaType::Png
        );
        assert!(validate_image("image/png", JPEG_HEAD, 1024).is_err());
        assert!(validate_image("image/gif", PNG_1PX, 1024).is_err());
        assert!(validate_image("image/png", b"not an image", 1024).is_err());
        assert!(validate_image("image/png", &[], 1024).is_err());
        assert!(validate_image("image/png", PNG_1PX, 4).is_err());
    }

    #[test]
    fn dimensions_are_read_and_bounded() {
        assert_eq!(image_dimensions(PNG_1PX), Some((1, 1)));
        assert_eq!(image_dimensions(JPEG_HEAD), Some((32, 16)));
        let mut huge = PNG_1PX.to_vec();
        let megs = 20_000u32.to_be_bytes();
        huge[16..20].copy_from_slice(&megs);
        huge[20..24].copy_from_slice(&megs);
        assert!(validate_image("image/png", &huge, 1024).is_err());
    }

    #[test]
    fn evidence_accepts_text_but_not_binary() {
        assert_eq!(
            validate_evidence("text/plain", "hello\nworld".as_bytes(), 1024).unwrap(),
            MediaType::PlainText
        );
        assert!(validate_evidence("text/plain", &[0xFF, 0xFE, 0x00], 1024).is_err());
        assert!(validate_evidence("image/png", PNG_1PX, 1024).is_ok());
        assert!(validate_evidence("image/png", b"plain text", 1024).is_err());
    }
}
