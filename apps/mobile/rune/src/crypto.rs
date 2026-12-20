//! End-to-end encryption for private messages.
//!
//! Built on `vodozemac` (Olm): a triple-Diffie-Hellman handshake over
//! Curve25519 identity keys followed by a Double Ratchet. We never implement
//! cryptographic primitives ourselves. See docs/E2EE.md for exactly what this
//! provides (and what it does not: no post-quantum protection).
//!
//! Private keys and session state live only in this process's memory on the
//! device. Nothing in this module ever sends key material to a server.

use std::collections::HashMap;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vodozemac::olm::{Account, AccountPickle, OlmMessage, Session, SessionConfig, SessionPickle};
use vodozemac::Curve25519PublicKey;

/// One encrypted message as it travels to the server: an opaque payload and
/// its Olm message type (`pre_key` for session-establishing messages).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedMessage {
    pub message_type: String,
    pub ciphertext: String,
}

impl EncryptedMessage {
    pub fn is_pre_key(&self) -> bool {
        self.message_type == "pre_key"
    }
}

/// Attachment bytes encrypted with a fresh one-time key. The key and nonce
/// travel only inside the Olm-encrypted message, never beside the ciphertext.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedAttachment {
    pub ciphertext: Vec<u8>,
    pub key: [u8; 32],
    pub nonce: [u8; 12],
}

/// Encrypt attachment bytes with ChaCha20-Poly1305 under a fresh random key.
pub fn encrypt_attachment(plaintext: &[u8]) -> Result<EncryptedAttachment, String> {
    let key: [u8; 32] = os_random();
    let nonce_bytes: [u8; 12] = os_random();
    let cipher =
        ChaCha20Poly1305::new_from_slice(&key).map_err(|_| "invalid attachment key".to_string())?;
    let nonce =
        Nonce::try_from(&nonce_bytes[..]).map_err(|_| "invalid attachment nonce".to_string())?;
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|_| "could not encrypt the attachment".to_string())?;
    Ok(EncryptedAttachment {
        ciphertext,
        key,
        nonce: nonce_bytes,
    })
}

/// Decrypt attachment bytes. Authentication failure (wrong key or tampered
/// data) is an error; nothing partial is returned.
pub fn decrypt_attachment(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ciphertext: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher =
        ChaCha20Poly1305::new_from_slice(key).map_err(|_| "invalid attachment key".to_string())?;
    let nonce = Nonce::try_from(&nonce[..]).map_err(|_| "invalid attachment nonce".to_string())?;
    cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| "the attachment could not be decrypted".to_string())
}

/// A human-checkable fingerprint of two device identity keys. Both sides
/// compute the same value from the same pair, so comparing it in person or
/// over a trusted channel detects a substituted key. This is ChummaTag's own
/// construction (a SHA-256 based fingerprint), not Signal's safety number.
pub fn safety_number(our_identity_key: &str, peer_identity_key: &str) -> String {
    // Fingerprint the decoded key bytes, not the text encoding: the same key in
    // padded or unpadded base64 must produce the same number.
    let ours = decode_identity(our_identity_key);
    let theirs = decode_identity(peer_identity_key);
    let (low, high) = if ours <= theirs {
        (&ours, &theirs)
    } else {
        (&theirs, &ours)
    };
    let mut hasher = Sha256::new();
    hasher.update(b"ChummaTag safety number v1");
    hasher.update((low.len() as u32).to_be_bytes());
    hasher.update(low);
    hasher.update((high.len() as u32).to_be_bytes());
    hasher.update(high);
    let mut digest = hasher.finalize();

    let mut digits = String::with_capacity(60);
    while digits.len() < 60 {
        for chunk in digest.chunks_exact(4) {
            let value = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) % 100_000;
            digits.push_str(&format!("{value:05}"));
            if digits.len() == 60 {
                break;
            }
        }
        digest = Sha256::digest(digest);
    }
    // Twelve 5-digit groups, easy to read aloud.
    digits
        .as_bytes()
        .chunks(5)
        .map(|group| std::str::from_utf8(group).expect("ASCII digits"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Decode a base64 identity key for fingerprinting; fall back to the raw text
/// when it is not valid base64 (test fixtures, legacy values).
fn decode_identity(identity: &str) -> Vec<u8> {
    use base64::Engine;
    let normalized = identity.trim_end_matches('=');
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(normalized)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(normalized))
        .unwrap_or_else(|_| identity.as_bytes().to_vec())
}

/// `N` random bytes from the OS RNG.
pub(crate) fn os_random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    getrandom::getrandom(&mut out).expect("the OS RNG is available");
    out
}

/// A public one-time key to publish so peers can start a session with us.
#[derive(Clone, Debug)]
pub struct OneTimeKey {
    pub key_id: String,
    pub public_key: String,
}

/// Device-local cryptographic state: our account plus one or more Olm
/// sessions per peer identity key.
pub struct DeviceCrypto {
    account: Account,
    /// Several sessions per peer are kept: crossed pre-key messages and
    /// re-keys must not discard a working ratchet. The last one is the active
    /// sending session.
    sessions: HashMap<String, Vec<Session>>,
}

/// Oldest sessions are retired beyond this many per peer identity.
const MAX_SESSIONS_PER_PEER: usize = 5;

/// Serialized device state for at-rest persistence. The account and every
/// session are encrypted separately with the same pickle key.
#[derive(Serialize, Deserialize)]
struct StoredCrypto {
    account: String,
    sessions: Vec<StoredSession>,
}

#[derive(Serialize, Deserialize)]
struct StoredSession {
    identity_key: String,
    /// Older blobs stored a single pickle under `pickle`; newer ones store
    /// every session under `pickles`.
    #[serde(default, alias = "pickle")]
    pickles: StoredPickles,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredPickles {
    Many(Vec<String>),
    One(String),
}

impl Default for StoredPickles {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

impl StoredPickles {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::Many(pickles) => pickles,
            Self::One(pickle) => vec![pickle],
        }
    }
}

impl Default for DeviceCrypto {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceCrypto {
    pub fn new() -> Self {
        Self {
            account: Account::new(),
            sessions: HashMap::new(),
        }
    }

    /// Our public Curve25519 identity key (base64). Safe to upload.
    pub fn identity_key(&self) -> String {
        self.account.curve25519_key().to_base64()
    }

    /// Our public Ed25519 signing key (base64). Safe to upload: the server uses
    /// it to verify approvals of other devices.
    pub fn signing_key(&self) -> String {
        self.account.ed25519_key().to_base64()
    }

    /// Sign a canonical statement with this device's Ed25519 key (base64).
    pub fn sign(&self, message: &[u8]) -> String {
        self.account.sign(message).to_base64()
    }

    /// Generate one-time keys and return their public halves for upload.
    pub fn generate_one_time_keys(&mut self, count: usize) -> Vec<OneTimeKey> {
        self.account.generate_one_time_keys(count);
        self.account
            .one_time_keys()
            .iter()
            .map(|(key_id, key)| OneTimeKey {
                key_id: key_id.to_base64(),
                public_key: key.to_base64(),
            })
            .collect()
    }

    /// Call after the server acknowledged the upload, so keys are not
    /// re-published.
    pub fn mark_keys_published(&mut self) {
        self.account.mark_keys_as_published();
    }

    pub fn has_session(&self, peer_identity_key: &str) -> bool {
        self.sessions
            .get(peer_identity_key)
            .is_some_and(|sessions| !sessions.is_empty())
    }

    /// Start an outbound session from a peer's published bundle.
    pub fn establish_outbound(
        &mut self,
        peer_identity_key: &str,
        peer_one_time_key: &str,
    ) -> Result<(), String> {
        let identity = Curve25519PublicKey::from_base64(peer_identity_key)
            .map_err(|_| "invalid peer identity key".to_string())?;
        let one_time = Curve25519PublicKey::from_base64(peer_one_time_key)
            .map_err(|_| "invalid peer one-time key".to_string())?;
        let session = self
            .account
            .create_outbound_session(SessionConfig::version_1(), identity, one_time)
            .map_err(|err| format!("could not start session: {err}"))?;
        let sessions = self
            .sessions
            .entry(peer_identity_key.to_string())
            .or_default();
        sessions.push(session);
        if sessions.len() > MAX_SESSIONS_PER_PEER {
            sessions.remove(0);
        }
        Ok(())
    }

    /// Encrypt one message for a peer we already have a session with.
    pub fn encrypt(
        &mut self,
        peer_identity_key: &str,
        plaintext: &str,
    ) -> Result<EncryptedMessage, String> {
        let session = self
            .sessions
            .get_mut(peer_identity_key)
            .and_then(|sessions| sessions.last_mut())
            .ok_or("no encrypted session with this peer yet")?;
        let message = session
            .encrypt(plaintext.as_bytes())
            .map_err(|err| format!("encryption failed: {err}"))?;
        Ok(EncryptedMessage {
            message_type: if matches!(message, OlmMessage::PreKey(_)) {
                "pre_key".into()
            } else {
                "normal".into()
            },
            ciphertext: serde_json::to_string(&message)
                .map_err(|err| format!("could not encode message: {err}"))?,
        })
    }

    /// Decrypt a peer message, trying every known session. A pre-key message
    /// from an unknown peer creates an inbound session on first use.
    pub fn decrypt(&mut self, peer_identity_key: &str, ciphertext: &str) -> Result<String, String> {
        let message: OlmMessage = serde_json::from_str(ciphertext)
            .map_err(|_| "malformed encrypted message".to_string())?;

        // Newest first; the session that decrypts becomes the active sending
        // one. Retransmitted pre-key messages must decrypt through an existing
        // session before creating another inbound one, because the one-time
        // key they used is already consumed.
        if let Some(sessions) = self.sessions.get_mut(peer_identity_key) {
            for index in (0..sessions.len()).rev() {
                if let Ok(plaintext) = sessions[index].decrypt(&message) {
                    let session = sessions.remove(index);
                    sessions.push(session);
                    return String::from_utf8(plaintext)
                        .map_err(|_| "message is not valid UTF-8".to_string());
                }
            }
        }

        let OlmMessage::PreKey(pre_key) = &message else {
            return Err("no session with this peer".to_string());
        };
        let identity = Curve25519PublicKey::from_base64(peer_identity_key)
            .map_err(|_| "invalid peer identity key".to_string())?;
        let inbound = self
            .account
            .create_inbound_session(SessionConfig::version_1(), identity, pre_key)
            .map_err(|_| "could not establish a session from this message".to_string())?;
        let plaintext = String::from_utf8(inbound.plaintext)
            .map_err(|_| "message is not valid UTF-8".to_string())?;
        let sessions = self
            .sessions
            .entry(peer_identity_key.to_string())
            .or_default();
        sessions.push(inbound.session);
        if sessions.len() > MAX_SESSIONS_PER_PEER {
            sessions.remove(0);
        }
        Ok(plaintext)
    }

    /// Serialize the account and every session, encrypted with the given
    /// 32-byte pickle key. The result never contains plaintext key material.
    pub fn to_pickle(&self, pickle_key: &[u8; 32]) -> String {
        let stored = StoredCrypto {
            account: self.account.pickle().encrypt(pickle_key),
            sessions: self
                .sessions
                .iter()
                .map(|(identity_key, sessions)| StoredSession {
                    identity_key: identity_key.clone(),
                    pickles: StoredPickles::Many(
                        sessions
                            .iter()
                            .map(|session| session.pickle().encrypt(pickle_key))
                            .collect(),
                    ),
                })
                .collect(),
        };
        serde_json::to_string(&stored).expect("stored crypto state is serializable")
    }

    /// Restore a device from [`DeviceCrypto::to_pickle`]. Fails with a wrong
    /// key or corrupted data; never partially restores.
    pub fn from_pickle(pickle_key: &[u8; 32], data: &str) -> Result<Self, String> {
        let stored: StoredCrypto =
            serde_json::from_str(data).map_err(|_| "malformed stored device state".to_string())?;
        let account_pickle = AccountPickle::from_encrypted(&stored.account, pickle_key)
            .map_err(|_| "could not decrypt the device identity".to_string())?;
        let mut sessions = HashMap::new();
        for session in stored.sessions {
            let mut restored = Vec::new();
            for pickle in session.pickles.into_vec() {
                let pickle = SessionPickle::from_encrypted(&pickle, pickle_key)
                    .map_err(|_| "could not decrypt a stored session".to_string())?;
                restored.push(Session::from_pickle(pickle));
            }
            if !restored.is_empty() {
                sessions.insert(session.identity_key, restored);
            }
        }
        Ok(Self {
            account: Account::from_pickle(account_pickle),
            sessions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Establish Alice -> Bob and Bob -> Alice sessions, returning
    /// (alice, bob, alice_identity, bob_identity).
    fn pair() -> (DeviceCrypto, DeviceCrypto, String, String) {
        let mut alice = DeviceCrypto::new();
        let mut bob = DeviceCrypto::new();
        let alice_identity = alice.identity_key();
        let bob_identity = bob.identity_key();

        let bob_keys = bob.generate_one_time_keys(1);
        bob.mark_keys_published();
        let one_time = bob_keys.first().expect("one-time key");

        alice
            .establish_outbound(&bob_identity, &one_time.public_key)
            .expect("outbound");
        let first = alice.encrypt(&bob_identity, "hello bob").expect("encrypt");
        assert!(
            first.is_pre_key(),
            "the first message establishes the session"
        );
        let plaintext = bob
            .decrypt(&alice_identity, &first.ciphertext)
            .expect("bob decrypts");
        assert_eq!(plaintext, "hello bob");

        let reply = bob
            .encrypt(&alice_identity, "hi alice")
            .expect("bob encrypts");
        assert!(!reply.is_pre_key(), "the reply uses the ratchet");
        assert_eq!(
            alice.decrypt(&bob_identity, &reply.ciphertext).unwrap(),
            "hi alice"
        );
        (alice, bob, alice_identity, bob_identity)
    }

    #[test]
    fn sessions_are_established_and_messages_round_trip() {
        let (mut alice, mut bob, _, bob_identity) = pair();
        // The ratchet keeps working in both directions afterwards.
        let second = alice.encrypt(&bob_identity, "one more").unwrap();
        assert_eq!(
            bob.decrypt(&alice.identity_key(), &second.ciphertext)
                .unwrap(),
            "one more"
        );
        let reply = bob.encrypt(&alice.identity_key(), "sure").unwrap();
        assert_eq!(
            alice.decrypt(&bob_identity, &reply.ciphertext).unwrap(),
            "sure"
        );
    }

    #[test]
    fn crossed_pre_key_sessions_do_not_discard_working_ratchets() {
        let mut alice = DeviceCrypto::new();
        let mut bob = DeviceCrypto::new();
        let alice_identity = alice.identity_key();
        let bob_identity = bob.identity_key();
        let alice_keys = alice.generate_one_time_keys(1);
        let bob_keys = bob.generate_one_time_keys(1);

        // Both open an outbound session before hearing from the other.
        alice
            .establish_outbound(&bob_identity, &bob_keys[0].public_key)
            .unwrap();
        bob.establish_outbound(&alice_identity, &alice_keys[0].public_key)
            .unwrap();
        let from_alice = alice.encrypt(&bob_identity, "hi bob").unwrap();
        let from_bob = bob.encrypt(&alice_identity, "hi alice").unwrap();

        // Each pre-key creates a second session instead of replacing the first.
        assert_eq!(
            bob.decrypt(&alice_identity, &from_alice.ciphertext)
                .unwrap(),
            "hi bob"
        );
        assert_eq!(
            alice.decrypt(&bob_identity, &from_bob.ciphertext).unwrap(),
            "hi alice"
        );

        // Both directions keep working afterwards.
        let reply = alice.encrypt(&bob_identity, "after cross 1").unwrap();
        assert_eq!(
            bob.decrypt(&alice_identity, &reply.ciphertext).unwrap(),
            "after cross 1"
        );
        let reply = bob.encrypt(&alice_identity, "after cross 2").unwrap();
        assert_eq!(
            alice.decrypt(&bob_identity, &reply.ciphertext).unwrap(),
            "after cross 2"
        );
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let (mut alice, mut bob, alice_identity, bob_identity) = pair();
        let message = alice.encrypt(&bob_identity, "do not touch").unwrap();
        // Flip one character inside the base64 body.
        let mut value: serde_json::Value = serde_json::from_str(&message.ciphertext).unwrap();
        let body = value["body"].as_str().unwrap().to_string();
        let mut chars: Vec<char> = body.chars().collect();
        let index = chars.len() / 2;
        chars[index] = if chars[index] == 'A' { 'B' } else { 'A' };
        value["body"] = serde_json::Value::String(chars.into_iter().collect());
        let tampered = serde_json::to_string(&value).unwrap();

        assert!(bob.decrypt(&alice_identity, &tampered).is_err());
    }

    #[test]
    fn replayed_message_is_rejected() {
        let (mut alice, mut bob, alice_identity, bob_identity) = pair();
        let message = alice.encrypt(&bob_identity, "only once").unwrap();
        assert_eq!(
            bob.decrypt(&alice_identity, &message.ciphertext).unwrap(),
            "only once"
        );
        // The ratchet consumed the message key: replaying the same bytes fails.
        assert!(bob.decrypt(&alice_identity, &message.ciphertext).is_err());
    }

    #[test]
    fn messages_without_a_session_fail_closed() {
        let mut alice = DeviceCrypto::new();
        let stranger = DeviceCrypto::new().identity_key();
        assert!(alice.encrypt(&stranger, "hi").is_err());
        assert!(alice
            .decrypt(&stranger, "{\"type\":1,\"body\":\"AAAA\"}")
            .is_err());
    }

    #[test]
    fn one_time_keys_are_distinct_and_publishable() {
        let mut device = DeviceCrypto::new();
        let keys = device.generate_one_time_keys(3);
        assert_eq!(keys.len(), 3);
        let mut seen = std::collections::HashSet::new();
        for key in &keys {
            assert!(seen.insert(key.public_key.clone()), "keys must be unique");
            assert!(Curve25519PublicKey::from_base64(&key.public_key).is_ok());
        }
        assert!(Curve25519PublicKey::from_base64(&device.identity_key()).is_ok());
    }

    #[test]
    fn pickled_state_restores_the_identity_and_sessions() {
        let (alice, mut bob, alice_identity, bob_identity) = pair();
        let key = [7u8; 32];
        let pickle = alice.to_pickle(&key);

        let mut restored = DeviceCrypto::from_pickle(&key, &pickle).expect("restores");
        assert_eq!(restored.identity_key(), alice_identity);
        // The restored ratchet still decrypts the peer's next message.
        let next = bob.encrypt(&alice_identity, "after restore").unwrap();
        assert_eq!(
            restored.decrypt(&bob_identity, &next.ciphertext).unwrap(),
            "after restore"
        );

        // A wrong key or corrupted data fails closed.
        assert!(DeviceCrypto::from_pickle(&[8u8; 32], &pickle).is_err());
        assert!(DeviceCrypto::from_pickle(&key, "not json").is_err());
    }

    #[test]
    fn attachment_bytes_round_trip_and_reject_tampering() {
        let plaintext = b"pretend this is a png".to_vec();
        let encrypted = encrypt_attachment(&plaintext).unwrap();
        assert_ne!(encrypted.ciphertext, plaintext);
        assert_eq!(
            decrypt_attachment(&encrypted.key, &encrypted.nonce, &encrypted.ciphertext).unwrap(),
            plaintext
        );
        // Wrong key and tampered ciphertext are rejected.
        assert!(decrypt_attachment(&[0u8; 32], &encrypted.nonce, &encrypted.ciphertext).is_err());
        let mut tampered = encrypted.ciphertext.clone();
        tampered[0] ^= 1;
        assert!(decrypt_attachment(&encrypted.key, &encrypted.nonce, &tampered).is_err());
    }

    #[test]
    fn safety_numbers_are_symmetric_stable_and_key_specific() {
        let (a, b, c) = ("AAAA", "BBBB", "CCCC");
        let ab = safety_number(a, b);
        assert_eq!(ab, safety_number(b, a), "both sides see the same number");
        assert_eq!(ab, safety_number(a, b), "stable");
        assert_ne!(ab, safety_number(a, c), "different keys, different number");
        assert_eq!(ab.split(' ').count(), 12, "twelve groups");
        assert_eq!(
            ab.split(' ').map(str::len).sum::<usize>(),
            60,
            "sixty digits"
        );
        // The same key in padded and unpadded base64 is the same fingerprint.
        use base64::Engine;
        let key = base64::engine::general_purpose::STANDARD.encode([3u8; 32]);
        let unpadded = key.trim_end_matches('=');
        assert_eq!(safety_number(a, &key), safety_number(a, unpadded));
    }
}
