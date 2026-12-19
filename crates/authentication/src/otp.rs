//! One-time codes: cryptographically random six-digit codes, hashed at rest
//! with a server-side pepper, compared in constant time.

use rand::Rng;
use sha2::{Digest, Sha256};

pub fn generate_otp() -> String {
    let mut rng = rand::thread_rng();
    // Uniform 0..=999999.
    let n: u32 = rng.gen_range(0..1_000_000);
    format!("{n:06}")
}

pub fn hash_otp(pepper: &str, otp: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(pepper.as_bytes());
    hasher.update(b":otp:");
    hasher.update(otp.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn verify_otp(pepper: &str, otp: &str, expected_hash: &str) -> bool {
    let actual = hash_otp(pepper, otp);
    constant_time_eq(actual.as_bytes(), expected_hash.as_bytes())
}

/// Constant-time byte comparison (no early exit on the first mismatch).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otp_round_trip() {
        let otp = generate_otp();
        assert_eq!(otp.len(), 6);
        let hash = hash_otp("pepper", &otp);
        assert!(verify_otp("pepper", &otp, &hash));
        assert!(!verify_otp("pepper", "000000", &hash) || otp == "000000");
        assert!(!verify_otp("other-pepper", &otp, &hash));
    }
}
