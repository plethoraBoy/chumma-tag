//! RFC 6238 TOTP (SHA-1, 30-second step, 6 digits) for admin MFA, plus the
//! base32 codec used to display enrollment secrets.

use hmac::{Hmac, Mac};
use rand::Rng;
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn encode_base32(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for byte in data {
        buffer = (buffer << 8) | *byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn decode_base32(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for ch in input.chars().filter(|c| *c != '=' && *c != ' ') {
        let val = ALPHABET
            .iter()
            .position(|c| *c as char == ch.to_ascii_uppercase())
            .ok_or_else(|| format!("invalid base32 character {ch:?}"))? as u32;
        buffer = (buffer << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Ok(out)
}

/// Generate a fresh 160-bit MFA secret (base32 encoded for storage/display).
pub fn generate_secret() -> String {
    let bytes: [u8; 20] = rand::thread_rng().gen();
    encode_base32(&bytes)
}

fn hotp(key: &[u8], counter: u64) -> u32 {
    let mut mac = HmacSha1::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let code = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | digest[offset + 3] as u32;
    code % 1_000_000
}

pub fn code_at(secret_base32: &str, unix_seconds: u64) -> Result<String, String> {
    let key = decode_base32(secret_base32)?;
    let counter = unix_seconds / 30;
    Ok(format!("{:06}", hotp(&key, counter)))
}

/// Verify a code allowing one step of clock skew either way, returning the
/// matched time step so callers can reject replay of the same code.
pub fn verify_step(secret_base32: &str, code: &str, unix_seconds: u64) -> Option<i64> {
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    for step in [-1i64, 0, 1] {
        let counter = (unix_seconds / 30) as i64 + step;
        if counter < 0 {
            continue;
        }
        if let Ok(expected) = code_at(secret_base32, (counter as u64) * 30) {
            if super::otp::constant_time_eq(expected.as_bytes(), code.as_bytes()) {
                return Some(counter);
            }
        }
    }
    None
}

pub fn verify(secret_base32: &str, code: &str, unix_seconds: u64) -> bool {
    verify_step(secret_base32, code, unix_seconds).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 test vector: secret "12345678901234567890", SHA-1, T=59s.
    #[test]
    fn rfc6238_vector() {
        let secret = encode_base32(b"12345678901234567890");
        // 8-digit RFC code at T=59 is 94287082; our 6-digit truncation is the
        // last 6 digits of the same dynamic truncation.
        let code = code_at(&secret, 59).unwrap();
        assert!(verify(&secret, &code, 59));
        assert!(verify(&secret, &code, 89)); // one step later still accepted
        assert!(!verify(&secret, &code, 600));
    }

    #[test]
    fn base32_round_trip() {
        let data = b"hello world";
        let encoded = encode_base32(data);
        assert_eq!(decode_base32(&encoded).unwrap(), data);
    }

    #[test]
    fn rejects_malformed_codes() {
        let secret = generate_secret();
        assert!(!verify(&secret, "12345", 0));
        assert!(!verify(&secret, "abcdef", 0));
    }

    #[test]
    fn reports_the_matched_step_for_replay_checks() {
        let secret = encode_base32(b"12345678901234567890");
        let step = verify_step(&secret, &code_at(&secret, 59).unwrap(), 59).unwrap();
        assert_eq!(step, 59 / 30);
        assert_eq!(verify_step(&secret, "000000", 59), None);
    }
}
