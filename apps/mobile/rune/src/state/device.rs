use super::*;

impl State {
    pub fn load_device(&mut self) {
        let credentials = self.credentials.clone();
        self.persistence.request((), move |_| {
            PersistResult::Loaded(Box::new(storage::load(&credentials)))
        });
    }

    /// Persist the identity, sessions and peer keys in the background. Cheap
    /// to call often: pending saves are superseded by newer ones.
    pub fn save_device(&mut self) {
        let Some(stored) = self.stored_device() else {
            return;
        };
        let sequence = SAVE_LATEST.fetch_add(1, Ordering::SeqCst) + 1;
        let credentials = self.credentials.clone();
        self.persistence.request(sequence, move |sequence| {
            let _guard = SAVE_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if sequence < SAVE_LATEST.load(Ordering::SeqCst) {
                // A newer save is queued; writing this state would undo it.
                return PersistResult::Saved(Ok(()));
            }
            PersistResult::Saved(storage::save(&credentials, &stored))
        });
    }

    /// Snapshot of the in-memory identity as it is persisted, or None until a
    /// device id and pickle key exist.
    pub(crate) fn stored_device(&self) -> Option<StoredDevice> {
        let (Some(pickle_key), Some(device_id)) = (self.pickle_key, self.device_id) else {
            return None;
        };
        Some(StoredDevice {
            device_id,
            registered: self.device_registered,
            pickle_key,
            crypto: self.crypto.to_pickle(&pickle_key),
            device_identities: self
                .device_identities
                .iter()
                .map(|(device, identity)| (*device, identity.clone()))
                .collect(),
            peer_devices: self
                .peer_devices
                .iter()
                .map(|(peer, devices)| (*peer, devices.clone()))
                .collect(),
            approved_devices: self
                .approved_devices
                .iter()
                .map(|(peer, devices)| (*peer, devices.clone()))
                .collect(),
            user_id: self.my_id(),
            verified: self.verified.iter().cloned().collect(),
            one_time_keys_available: self.one_time_keys_available,
            plaintexts: self
                .plaintexts
                .iter()
                .map(|(message_id, text)| (*message_id, text.clone()))
                .collect(),
            transparency: self.transparency.clone(),
        })
    }

    /// True when `user_id` is a stored identity of a different signed-in
    /// account (or has no owner recorded), so it must never be reused here.
    fn belongs_to_other_account(&self, user_id: Option<Uuid>) -> bool {
        match (user_id, self.my_id()) {
            (Some(stored), Some(current)) => stored != current,
            // An identity with no recorded owner cannot be proven ours.
            (None, _) => true,
            // Not signed in yet: keep it for the sign-in that follows.
            (Some(_), None) => false,
        }
    }

    /// Adopt a stored identity: restore the Olm account, device id, peer-key
    /// maps and verification state. Refuses an identity that belongs to a
    /// different account, and never partially restores one it cannot decrypt.
    pub(crate) fn adopt_device(&mut self, stored: StoredDevice) -> Result<(), String> {
        if self.belongs_to_other_account(stored.user_id) {
            return Err("This encryption identity belongs to a different account.".to_string());
        }
        let crypto = DeviceCrypto::from_pickle(&stored.pickle_key, &stored.crypto)?;
        self.crypto = crypto;
        self.pickle_key = Some(stored.pickle_key);
        self.device_id = Some(stored.device_id);
        self.device_registered = stored.registered;
        self.persisted_user = stored.user_id;
        self.device_identities = stored.device_identities.into_iter().collect();
        self.peer_devices = stored.peer_devices.into_iter().collect();
        self.approved_devices = stored.approved_devices.into_iter().collect();
        self.one_time_keys_available = stored.one_time_keys_available;
        self.verified = stored.verified.into_iter().collect();
        self.transparency = stored.transparency;
        self.plaintexts = stored.plaintexts.into_iter().collect();
        self.keys_loaded = true;
        if self.session.is_some() {
            self.register_device();
        }
        Ok(())
    }

    /// Forget the current identity (used when a different account signs in on
    /// this device). The next registration overwrites the stored one.
    pub(super) fn reset_device_identity(&mut self) {
        self.crypto = DeviceCrypto::new();
        self.device_id = None;
        self.device_registered = false;
        self.pickle_key = Some(random_pickle_key());
        self.device_identities.clear();
        self.peer_devices.clear();
        self.approved_devices.clear();
        self.device_changes.clear();
        self.one_time_keys_available = None;
        self.keys_replenished = false;
        self.plaintexts.clear();
        self.attachment_images.clear();
        self.verified.clear();
        self.transparency.clear();
        self.show_safety = false;
        self.device_pending = false;
        self.my_devices.clear();
    }

    /// Encrypt `plaintext` once per active device of the conversation peer.
    ///
    /// Fails without touching any ratchet when a device has no session yet:
    /// encrypting for only some devices would leave the others unable to read
    /// the message, and consumed message keys cannot be reused.
    pub(crate) fn encrypt_for_conversation(
        &mut self,
        conversation_id: Uuid,
        plaintext: &str,
    ) -> Result<Vec<DeviceEnvelope>, String> {
        let not_ready = || "Secure session not ready. Try again in a moment.".to_string();
        let peer = self
            .conversations
            .iter()
            .find(|conversation| conversation.id == conversation_id)
            .map(|conversation| conversation.peer.user_id)
            .ok_or_else(not_ready)?;
        let devices = self.peer_devices.get(&peer).cloned().unwrap_or_default();
        if devices.is_empty() {
            return Err(not_ready());
        }
        // Never encrypt to a device set the user has not approved: a silent
        // new device would receive a decryptable copy of everything.
        if self.device_changes.contains_key(&peer) {
            return Err(
                "This contact added or removed a device. Review it under Verify before sending."
                    .to_string(),
            );
        }
        let mut identities = Vec::with_capacity(devices.len());
        for device in &devices {
            let identity = self
                .device_identities
                .get(device)
                .ok_or_else(not_ready)?
                .clone();
            if !self.crypto.has_session(&identity) {
                return Err(not_ready());
            }
            identities.push(identity);
        }
        let mut envelopes = Vec::with_capacity(devices.len());
        for (device, identity) in devices.into_iter().zip(identities) {
            let message = self.crypto.encrypt(&identity, plaintext)?;
            envelopes.push(DeviceEnvelope {
                recipient_device_id: device,
                ciphertext: message.ciphertext,
                message_type: message.message_type,
            });
        }
        Ok(envelopes)
    }
}
