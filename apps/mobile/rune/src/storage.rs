//! At-rest persistence for the E2EE device identity.
//!
//! The pickled Olm account, its sessions, the pickle key and the device id are
//! kept together in the platform credential store (`rune::credentials`), which
//! is backed by the Android Keystore on Android and by the OS keychain on
//! desktop. Nothing stored here ever leaves the device.
//!
//! A pickled account with its one-time keys is several kilobytes, which is
//! larger than some platform stores accept for one secret (Windows Credential
//! Manager caps a generic credential at 2,560 bytes). The serialized device is
//! therefore split into fixed-size chunks stored as separate accounts under
//! the same service, with a small metadata entry pointing at the active
//! generation. Saving writes a fresh generation and only then swaps the
//! metadata, so an interrupted save leaves the previous identity intact.

use rune::credentials::Credentials;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Service name in the platform credential store.
const SERVICE: &str = "com.chummatag.e2ee";
/// Account holding the metadata that names the active chunk generation.
const META_ACCOUNT: &str = "meta";
/// Version of the chunked layout.
const FORMAT_VERSION: u8 = 2;
/// Bytes per chunk, comfortably below Windows Credential Manager's 2,560-byte
/// per-credential limit.
const CHUNK_SIZE: usize = 2000;
/// Upper bound on chunks, so a corrupt metadata entry cannot ask for an
/// unbounded number of reads.
const MAX_CHUNKS: usize = 4096;

/// Everything needed to resume the same Olm identity after a restart.
///
/// `crypto` is [`crate::crypto::DeviceCrypto::to_pickle`] output, already
/// encrypted with `pickle_key`; the whole blob is encrypted again by the
/// platform credential store.
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredDevice {
    pub device_id: Uuid,
    pub registered: bool,
    pub pickle_key: [u8; 32],
    pub crypto: String,
    /// Device id -> identity key, so old messages stay attributable and
    /// sessions are still matchable after a restart.
    #[serde(default)]
    pub device_identities: Vec<(Uuid, String)>,
    /// Peer user id -> their active device ids.
    #[serde(default)]
    pub peer_devices: Vec<(Uuid, Vec<Uuid>)>,
    /// Peer user id -> the device ids the user already approved. A change
    /// against this snapshot blocks sending until it is reviewed.
    #[serde(default)]
    pub approved_devices: Vec<(Uuid, Vec<Uuid>)>,
    /// Account this identity was used with, when known.
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// Identity keys the user verified out of band.
    #[serde(default)]
    pub verified: Vec<String>,
    /// Last count of unclaimed one-time keys the server reported.
    #[serde(default)]
    pub one_time_keys_available: Option<i64>,
    /// Bounded cache of known plaintexts. Olm message keys are single-use, so
    /// a decrypted message can never be decrypted again after a restart.
    #[serde(default)]
    pub plaintexts: Vec<(Uuid, String)>,
    /// Peer user id -> the last verified key-transparency checkpoint
    /// (seq, head hash). A server that rewrites a peer's device history is
    /// detected by comparing against this pin.
    #[serde(default)]
    pub transparency: Vec<(Uuid, i64, String)>,
}

/// Never print key material or pickled state, even from a debug log.
impl std::fmt::Debug for StoredDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredDevice")
            .field("device_id", &self.device_id)
            .field("registered", &self.registered)
            .field("pickle_key", &"<redacted>")
            .field("crypto", &"<redacted>")
            .field("device_identities", &self.device_identities.len())
            .field("peer_devices", &self.peer_devices.len())
            .field("approved_devices", &self.approved_devices.len())
            .field("user_id", &self.user_id)
            .field("verified", &self.verified.len())
            .field("one_time_keys_available", &self.one_time_keys_available)
            .field("plaintexts", &self.plaintexts.len())
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct ChunkMeta {
    v: u8,
    generation: String,
    chunks: usize,
    len: usize,
}

fn chunk_account(generation: &str, index: usize) -> String {
    format!("chunk-{generation}-{index}")
}

fn unreadable() -> String {
    "stored encryption state is unreadable".to_string()
}

#[cfg(test)]
fn read_meta(credentials: &Credentials) -> Result<Option<ChunkMeta>, String> {
    read_meta_at(credentials, SERVICE)
}

fn read_meta_at(credentials: &Credentials, service: &str) -> Result<Option<ChunkMeta>, String> {
    let Some(entry) = credentials
        .read_account(service, META_ACCOUNT)
        .map_err(|err| err.to_string())?
    else {
        return Ok(None);
    };
    serde_json::from_slice::<ChunkMeta>(entry.secret())
        .map(Some)
        .map_err(|_| unreadable())
}

/// Read a chunked blob stored under `service`, if any. Blocking; call it off
/// the UI thread. Fails closed on corrupt or incomplete state.
pub fn load_blob(credentials: &Credentials, service: &str) -> Result<Option<Vec<u8>>, String> {
    let Some(meta) = read_meta_at(credentials, service)? else {
        return Ok(None);
    };
    if meta.v != FORMAT_VERSION
        || meta.chunks == 0
        || meta.chunks > MAX_CHUNKS
        || meta.len == 0
        || meta.generation.is_empty()
    {
        return Err(unreadable());
    }
    let mut bytes = Vec::with_capacity(meta.len.min(meta.chunks * CHUNK_SIZE));
    for index in 0..meta.chunks {
        let Some(chunk) = credentials
            .read_account(service, &chunk_account(&meta.generation, index))
            .map_err(|err| err.to_string())?
        else {
            return Err(unreadable());
        };
        bytes.extend_from_slice(chunk.secret());
        if bytes.len() > meta.len {
            return Err(unreadable());
        }
    }
    if bytes.len() != meta.len {
        return Err(unreadable());
    }
    Ok(Some(bytes))
}

/// Replace the chunked blob under `service`. Blocking; call it off the UI
/// thread. A fresh generation is written first and only then activated, so
/// an interrupted save leaves the previous blob intact.
pub fn save_blob(credentials: &Credentials, service: &str, bytes: &[u8]) -> Result<(), String> {
    let generation = Uuid::new_v4().simple().to_string();
    let chunk_count = bytes.len().div_ceil(CHUNK_SIZE).max(1);
    if chunk_count > MAX_CHUNKS {
        return Err("stored encryption state is too large".into());
    }
    let previous = read_meta_at(credentials, service).ok().flatten();

    for index in 0..chunk_count {
        let start = index * CHUNK_SIZE;
        let end = (start + CHUNK_SIZE).min(bytes.len());
        let result = credentials.write_account(
            service,
            &chunk_account(&generation, index),
            &bytes[start..end],
        );
        if let Err(err) = result {
            cleanup_chunks_at(credentials, service, &generation, chunk_count);
            return Err(err.to_string());
        }
    }

    let meta = ChunkMeta {
        v: FORMAT_VERSION,
        generation: generation.clone(),
        chunks: chunk_count,
        len: bytes.len(),
    };
    let meta_bytes = serde_json::to_vec(&meta).map_err(|err| err.to_string())?;
    if let Err(err) = credentials.write_account(service, META_ACCOUNT, &meta_bytes) {
        cleanup_chunks_at(credentials, service, &generation, chunk_count);
        return Err(err.to_string());
    }

    if let Some(old) = previous {
        if old.generation != generation {
            cleanup_chunks_at(credentials, service, &old.generation, old.chunks);
        }
    }
    Ok(())
}

/// Read the stored device, if any. Blocking; call it off the UI thread.
pub fn load(credentials: &Credentials) -> Result<Option<StoredDevice>, String> {
    if let Some(bytes) = load_blob(credentials, SERVICE)? {
        return serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| unreadable());
    }
    // Single-secret layout written by earlier builds.
    let Some(credential) = credentials.read(SERVICE).map_err(|err| err.to_string())? else {
        return Ok(None);
    };
    serde_json::from_slice(credential.secret())
        .map(Some)
        .map_err(|_| unreadable())
}

/// Replace the stored device. Blocking; call it off the UI thread.
pub fn save(credentials: &Credentials, device: &StoredDevice) -> Result<(), String> {
    let bytes = serde_json::to_vec(device).map_err(|err| err.to_string())?;
    save_blob(credentials, SERVICE, &bytes)
}

fn cleanup_chunks_at(credentials: &Credentials, service: &str, generation: &str, chunks: usize) {
    if generation.is_empty() {
        return;
    }
    for index in 0..chunks.min(MAX_CHUNKS) {
        let _ = credentials.delete_account(service, &chunk_account(generation, index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::DeviceCrypto;

    fn sample(crypto: &DeviceCrypto, key: [u8; 32]) -> StoredDevice {
        StoredDevice {
            device_id: Uuid::new_v4(),
            registered: true,
            transparency: Vec::new(),
            pickle_key: key,
            crypto: crypto.to_pickle(&key),
            device_identities: vec![(Uuid::new_v4(), crypto.identity_key())],
            peer_devices: vec![(Uuid::new_v4(), vec![Uuid::new_v4(), Uuid::new_v4()])],
            approved_devices: vec![(Uuid::new_v4(), vec![Uuid::new_v4()])],
            user_id: Some(Uuid::new_v4()),
            verified: vec![crypto.identity_key()],
            one_time_keys_available: Some(7),
            plaintexts: vec![(Uuid::new_v4(), "hello".into())],
        }
    }

    #[test]
    fn stored_device_round_trips_through_the_credential_store() {
        let credentials = Credentials::memory();
        assert!(load(&credentials).unwrap().is_none());

        let key = [9u8; 32];
        let crypto = DeviceCrypto::new();
        let stored = sample(&crypto, key);
        save(&credentials, &stored).unwrap();

        let loaded = load(&credentials).unwrap().expect("stored device");
        assert_eq!(loaded.device_id, stored.device_id);
        assert!(loaded.registered);
        assert_eq!(loaded.device_identities, stored.device_identities);
        assert_eq!(loaded.peer_devices, stored.peer_devices);
        let restored = DeviceCrypto::from_pickle(&loaded.pickle_key, &loaded.crypto).unwrap();
        assert_eq!(restored.identity_key(), crypto.identity_key());
    }

    #[test]
    fn a_device_with_one_time_keys_survives_chunking() {
        // With one-time keys the serialized device is several kilobytes, over
        // any single-credential cap. It must round-trip across chunks.
        let credentials = Credentials::memory();
        let key = [3u8; 32];
        let mut crypto = DeviceCrypto::new();
        crypto.generate_one_time_keys(20);
        let stored = sample(&crypto, key);
        let serialized = serde_json::to_vec(&stored).unwrap();
        assert!(serialized.len() > CHUNK_SIZE * 2, "needs several chunks");

        save(&credentials, &stored).unwrap();
        let meta = read_meta(&credentials).unwrap().unwrap();
        assert_eq!(meta.v, FORMAT_VERSION);
        assert_eq!(meta.len, serialized.len());
        assert_eq!(meta.chunks, serialized.len().div_ceil(CHUNK_SIZE));
        for index in 0..meta.chunks {
            let chunk = credentials
                .read_account(SERVICE, &chunk_account(&meta.generation, index))
                .unwrap()
                .expect("chunk");
            assert!(chunk.secret().len() <= CHUNK_SIZE);
        }

        let loaded = load(&credentials).unwrap().expect("stored device");
        assert_eq!(loaded.crypto, stored.crypto);
        assert_eq!(loaded.device_id, stored.device_id);
        let restored = DeviceCrypto::from_pickle(&loaded.pickle_key, &loaded.crypto).unwrap();
        assert_eq!(restored.identity_key(), crypto.identity_key());
    }

    #[test]
    fn saving_again_replaces_the_previous_generation() {
        let credentials = Credentials::memory();
        let key = [5u8; 32];
        let mut crypto = DeviceCrypto::new();
        crypto.generate_one_time_keys(12);
        save(&credentials, &sample(&crypto, key)).unwrap();
        let first = read_meta(&credentials).unwrap().unwrap();

        save(&credentials, &sample(&crypto, key)).unwrap();
        let second = read_meta(&credentials).unwrap().unwrap();
        assert_ne!(first.generation, second.generation);
        // Once it shrinks to one chunk, the old extra chunks are gone too.
        crypto.generate_one_time_keys(0);
        let tiny = sample(&DeviceCrypto::new(), key);
        save(&credentials, &tiny).unwrap();
        let third = read_meta(&credentials).unwrap().unwrap();
        assert_eq!(third.chunks, 1);
        for index in 0..second.chunks {
            assert!(
                credentials
                    .read_account(SERVICE, &chunk_account(&second.generation, index))
                    .unwrap()
                    .is_none(),
                "old chunk {index} removed"
            );
        }
        let loaded = load(&credentials).unwrap().expect("stored device");
        assert_eq!(loaded.device_id, tiny.device_id);
    }

    #[test]
    fn legacy_single_secret_is_still_read() {
        let credentials = Credentials::memory();
        let key = [1u8; 32];
        let crypto = DeviceCrypto::new();
        let stored = sample(&crypto, key);
        let bytes = serde_json::to_vec(&stored).unwrap();
        credentials.write(SERVICE, "device", &bytes).unwrap();

        let loaded = load(&credentials).unwrap().expect("legacy device");
        assert_eq!(loaded.device_id, stored.device_id);
        assert_eq!(loaded.crypto, stored.crypto);
    }

    #[test]
    fn corrupt_or_incomplete_state_is_reported_not_ignored() {
        let credentials = Credentials::memory();
        let key = [2u8; 32];
        let crypto = DeviceCrypto::new();
        let stored = sample(&crypto, key);
        save(&credentials, &stored).unwrap();
        let meta = read_meta(&credentials).unwrap().unwrap();
        // Drop a chunk: the next load must fail closed rather than return a
        // partially decoded identity.
        credentials
            .delete_account(SERVICE, &chunk_account(&meta.generation, meta.chunks - 1))
            .unwrap();
        assert!(load(&credentials).is_err());
    }
}
