//! Passphrase-protected backup of the E2EE device identity.
//!
//! The whole [`StoredDevice`] (Olm account, sessions, device id, peer keys and
//! verified identities) is serialized and encrypted with ChaCha20-Poly1305
//! under a key derived from the user's passphrase with Argon2id. The output is
//! a small versioned JSON envelope the user can keep somewhere safe.
//!
//! A backup restores the identity itself: anyone holding the file *and* the
//! passphrase can read that account's messages. Both must stay secret.

use argon2::Argon2;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use serde::{Deserialize, Serialize};

use crate::crypto::os_random;
use crate::storage::StoredDevice;

/// Envelope format version. Bump when the layout or the KDF changes.
const VERSION: u8 = 1;
/// Binds the ciphertext to this format, so it cannot be mistaken for another.
const AAD: &[u8] = b"ChummaTag backup v1";
const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 12;
/// Argon2 requires at least 8 bytes of salt.
const MIN_SALT_BYTES: usize = 8;

const NOT_A_BACKUP: &str = "This is not a ChummaTag backup file.";
const DAMAGED: &str = "This backup file is damaged.";
const WRONG_PASSPHRASE: &str = "Wrong passphrase or damaged backup file.";

/// The versioned JSON envelope written to the backup file.
#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u8,
    salt: String,
    nonce: String,
    ciphertext: String,
}

/// Stretch the passphrase into a 32-byte key with Argon2id (default
/// parameters: 19 MiB, 2 passes, one lane).
fn derive_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|_| DAMAGED.to_string())?;
    Ok(key)
}

fn cipher(key: &[u8; 32]) -> Result<ChaCha20Poly1305, String> {
    ChaCha20Poly1305::new_from_slice(key).map_err(|_| DAMAGED.to_string())
}

fn nonce(bytes: &[u8; NONCE_BYTES]) -> Result<Nonce, String> {
    Nonce::try_from(&bytes[..]).map_err(|_| DAMAGED.to_string())
}

/// Encrypt `device` under `passphrase` and return the JSON envelope bytes.
pub fn export(passphrase: &str, device: &StoredDevice) -> Result<Vec<u8>, String> {
    if passphrase.is_empty() {
        return Err("Choose a passphrase for the backup.".to_string());
    }
    let salt: [u8; SALT_BYTES] = os_random();
    let nonce_bytes: [u8; NONCE_BYTES] = os_random();
    let key = derive_key(passphrase, &salt)?;
    let plaintext = serde_json::to_vec(device)
        .map_err(|err| format!("Could not encode the device identity: {err}"))?;
    let ciphertext = cipher(&key)?
        .encrypt(
            &nonce(&nonce_bytes)?,
            Payload {
                msg: &plaintext,
                aad: AAD,
            },
        )
        .map_err(|_| "Could not encrypt the backup.".to_string())?;
    let envelope = Envelope {
        v: VERSION,
        salt: BASE64.encode(salt),
        nonce: BASE64.encode(nonce_bytes),
        ciphertext: BASE64.encode(ciphertext),
    };
    serde_json::to_vec(&envelope).map_err(|err| format!("Could not encode the backup: {err}"))
}

/// Decrypt a backup made by [`export`]. A wrong passphrase and a tampered file
/// are rejected with the same message on purpose.
pub fn import(passphrase: &str, bytes: &[u8]) -> Result<StoredDevice, String> {
    if passphrase.is_empty() {
        return Err("Enter the backup passphrase.".to_string());
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| NOT_A_BACKUP.to_string())?;
    if envelope.v != VERSION {
        return Err(format!("Unsupported backup version ({}).", envelope.v));
    }
    let salt = BASE64
        .decode(&envelope.salt)
        .map_err(|_| DAMAGED.to_string())?;
    if salt.len() < MIN_SALT_BYTES {
        return Err(DAMAGED.to_string());
    }
    let nonce_bytes: [u8; NONCE_BYTES] = BASE64
        .decode(&envelope.nonce)
        .map_err(|_| DAMAGED.to_string())?
        .try_into()
        .map_err(|_| DAMAGED.to_string())?;
    let ciphertext = BASE64
        .decode(&envelope.ciphertext)
        .map_err(|_| DAMAGED.to_string())?;
    let key = derive_key(passphrase, &salt)?;
    let plaintext = cipher(&key)?
        .decrypt(
            &nonce(&nonce_bytes)?,
            Payload {
                msg: &ciphertext,
                aad: AAD,
            },
        )
        .map_err(|_| WRONG_PASSPHRASE.to_string())?;
    serde_json::from_slice(&plaintext).map_err(|_| DAMAGED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::DeviceCrypto;
    use uuid::Uuid;

    const PASSPHRASE: &str = "correct horse battery staple";

    fn device() -> StoredDevice {
        let pickle_key = [3u8; 32];
        let crypto = DeviceCrypto::new();
        StoredDevice {
            device_id: Uuid::new_v4(),
            registered: true,
            transparency: Vec::new(),
            pickle_key,
            crypto: crypto.to_pickle(&pickle_key),
            device_identities: vec![(Uuid::new_v4(), crypto.identity_key())],
            peer_devices: vec![(Uuid::new_v4(), vec![Uuid::new_v4(), Uuid::new_v4()])],
            approved_devices: vec![],
            user_id: Some(Uuid::new_v4()),
            verified: vec![crypto.identity_key()],
            one_time_keys_available: None,
            plaintexts: vec![],
        }
    }

    #[test]
    fn backups_round_trip_with_the_right_passphrase() {
        let original = device();
        let bytes = export(PASSPHRASE, &original).expect("export");
        let restored = import(PASSPHRASE, &bytes).expect("import");
        assert_eq!(restored.device_id, original.device_id);
        assert_eq!(restored.registered, original.registered);
        assert_eq!(restored.pickle_key, original.pickle_key);
        assert_eq!(restored.crypto, original.crypto);
        assert_eq!(restored.device_identities, original.device_identities);
        assert_eq!(restored.peer_devices, original.peer_devices);
        assert_eq!(restored.user_id, original.user_id);
        assert_eq!(restored.verified, original.verified);
        // The restored pickle still opens the Olm identity.
        DeviceCrypto::from_pickle(&restored.pickle_key, &restored.crypto).expect("identity");
    }

    #[test]
    fn wrong_passphrase_is_rejected_without_leaking_it() {
        let bytes = export(PASSPHRASE, &device()).expect("export");
        let err = import("not the passphrase", &bytes).expect_err("must fail");
        assert!(
            !err.contains(PASSPHRASE),
            "the passphrase never appears: {err}"
        );
        assert!(!err.contains("horse"), "no fragment of it either: {err}");
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let bytes = export(PASSPHRASE, &device()).expect("export");
        let mut envelope: Envelope = serde_json::from_slice(&bytes).expect("envelope");
        let mut ciphertext = BASE64.decode(&envelope.ciphertext).expect("base64");
        ciphertext[0] ^= 1;
        envelope.ciphertext = BASE64.encode(ciphertext);
        let tampered = serde_json::to_vec(&envelope).expect("json");
        assert!(import(PASSPHRASE, &tampered).is_err());
    }

    #[test]
    fn malformed_and_unknown_version_inputs_are_rejected() {
        assert!(import(PASSPHRASE, b"not a backup").is_err());
        assert!(import(
            PASSPHRASE,
            b"{\"v\":1,\"salt\":\"!!\",\"nonce\":\"\",\"ciphertext\":\"\"}"
        )
        .is_err());
        let future = serde_json::json!({
            "v": 99,
            "salt": BASE64.encode([1u8; SALT_BYTES]),
            "nonce": BASE64.encode([2u8; NONCE_BYTES]),
            "ciphertext": BASE64.encode(b"whatever"),
        });
        let err = import(PASSPHRASE, future.to_string().as_bytes()).expect_err("version");
        assert!(err.contains("version"), "clear version error: {err}");
    }

    #[test]
    fn empty_passphrases_are_rejected() {
        assert!(export("", &device()).is_err());
        let bytes = export(PASSPHRASE, &device()).expect("export");
        assert!(import("", &bytes).is_err());
    }
}
