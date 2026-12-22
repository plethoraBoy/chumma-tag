use super::*;

impl State {
    pub fn has_session_with(&self, peer: Uuid) -> bool {
        self.peer_devices.get(&peer).is_some_and(|devices| {
            !devices.is_empty()
                && devices.iter().all(|device| {
                    self.device_identities
                        .get(device)
                        .is_some_and(|identity| self.crypto.has_session(identity))
                })
        })
    }

    /// Identity key of the first active device of a peer: what the
    /// safety-number panel shows and verifies.
    pub fn peer_identity(&self, peer: Uuid) -> Option<&String> {
        let device = self.peer_devices.get(&peer)?.first()?;
        self.device_identities.get(device)
    }

    /// The fingerprint to compare with the peer of a conversation out of
    /// band, when we already know their device identity.
    pub fn safety_number_for(&self, peer: Uuid) -> Option<String> {
        let peer_identity = self.peer_identity(peer)?;
        Some(crate::crypto::safety_number(
            &self.crypto.identity_key(),
            peer_identity,
        ))
    }

    /// Mark (or unmark) one device identity as verified out of band.
    pub fn toggle_verified_device(&mut self, device: Uuid) {
        let Some(identity) = self.device_identities.get(&device).cloned() else {
            return;
        };
        if !self.verified.remove(&identity) {
            self.verified.insert(identity);
        }
        self.save_device();
    }

    /// One row per active peer device: device id, safety number, verified.
    pub fn peer_device_safety(&self, peer: Uuid) -> Vec<(Uuid, String, bool)> {
        let our_identity = self.crypto.identity_key();
        self.peer_devices
            .get(&peer)
            .into_iter()
            .flatten()
            .filter_map(|device| {
                let identity = self.device_identities.get(device)?;
                Some((
                    *device,
                    crate::crypto::safety_number(&our_identity, identity),
                    self.verified.contains(identity),
                ))
            })
            .collect()
    }

    /// Whether the peer's device set changed since the user approved it.
    pub fn has_device_change(&self, peer: Uuid) -> bool {
        self.device_changes.contains_key(&peer)
    }

    /// Accept the peer's current device set and resume sending.
    pub fn approve_peer_devices(&mut self, peer: Uuid) {
        if let Some(active) = self.peer_devices.get(&peer).cloned() {
            self.approved_devices.insert(peer, active);
            self.device_changes.remove(&peer);
            self.save_device();
        }
    }

    /// What to show for a message: known plaintext, the legacy body, or a
    /// placeholder when a ciphertext cannot be decrypted.
    pub fn message_text(&self, message: &Message) -> String {
        if let Some(text) = self.plaintexts.get(&message.id) {
            if let Ok(payload) = serde_json::from_str::<AttachmentPayload>(text) {
                return format!("📎 {}", payload.name);
            }
            return text.clone();
        }
        if message.ciphertext.is_some() {
            if Some(message.sender_id) == self.my_id() {
                "Encrypted message you sent".to_string()
            } else {
                "Unable to decrypt this message".to_string()
            }
        } else {
            message.body.clone()
        }
    }
}
