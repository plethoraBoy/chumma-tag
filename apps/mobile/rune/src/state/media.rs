use super::*;

impl State {
    pub fn attach_file(&mut self, conversation_id: Uuid, name: &str, mime: &str, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT_BYTES {
            self.error = Some("Attachments must be between 1 byte and 5 MB.".into());
            return;
        }
        let encrypted = match crate::crypto::encrypt_attachment(&bytes) {
            Ok(encrypted) => encrypted,
            Err(err) => {
                self.error = Some(err);
                return;
            }
        };
        let data = base64::engine::general_purpose::STANDARD.encode(&encrypted.ciphertext);
        self.request(
            Action::UploadAttachment {
                conversation_id,
                key: encrypted.key,
                nonce: encrypted.nonce,
                mime: mime.to_string(),
                name: name.to_string(),
            },
            vec![PendingCall::post(
                format!("/v1/chat/conversations/{conversation_id}/attachments"),
                json!({ "mime": mime, "data_base64": data, "encrypted": true }),
            )],
        );
    }

    /// Fetch and decrypt attachments of image messages whose key we already
    /// decrypted. Runs in the media slot, so it cancels no screen request.
    pub fn queue_attachment_downloads(&mut self) {
        let mut items = Vec::new();
        for message in &self.messages {
            if self.attachment_images.contains_key(&message.id) {
                continue;
            }
            let (Some(url), Some(plaintext)) = (
                message.attachment_url.as_ref(),
                self.plaintexts.get(&message.id),
            ) else {
                continue;
            };
            let Ok(payload) = serde_json::from_str::<AttachmentPayload>(plaintext) else {
                continue;
            };
            items.push(DownloadItem {
                message_id: message.id,
                url: url.clone(),
                key: payload.key,
                nonce: payload.nonce,
            });
        }
        if items.is_empty() {
            return;
        }
        let calls = items
            .iter()
            .map(|item| PendingCall::bytes(item.url.clone()))
            .collect();
        let context = self.context(calls);
        self.media
            .request(items.clone(), move |items| (items, execute_batch(context)));
    }

    /// Decrypt downloaded attachment bytes and hand them to the image decoder.
    pub(super) fn apply_downloads(
        &mut self,
        items: Vec<DownloadItem>,
        results: Vec<Result<ApiResponse, String>>,
    ) {
        if self.image_cache.is_none() {
            let waker = self
                .image_waker
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|| {}));
            self.image_cache = Some(ImageCache::new(waker));
        }
        for (item, result) in items.into_iter().zip(results) {
            let Ok(response) = result else { continue };
            if !response.ok() {
                continue;
            }
            let Some(bytes) = response.bytes else {
                continue;
            };
            let Ok(plaintext) = crate::crypto::decrypt_attachment(&item.key, &item.nonce, &bytes)
            else {
                continue;
            };
            let cache = self.image_cache.as_ref().expect("image cache exists");
            let image = cache.load(plaintext);
            self.attachment_images.insert(item.message_id, image);
        }
    }

    /// Validate a picked avatar, show it immediately and upload it.
    pub fn pick_avatar(&mut self, mime: &str, bytes: Vec<u8>) {
        if let Err(issue) =
            chummatag_validation::media::validate_image(mime, &bytes, MAX_AVATAR_BYTES)
        {
            self.error = Some(issue.message);
            return;
        }
        if self.image_cache.is_none() {
            let waker = self
                .image_waker
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|| {}));
            self.image_cache = Some(ImageCache::new(waker));
        }
        if let Some(cache) = &self.image_cache {
            self.avatar_preview = Some(cache.load(bytes.clone()));
        }
        self.avatar_removed = false;
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        self.request(
            Action::UploadAvatar,
            vec![PendingCall::post(
                "/v1/profile/me/avatar",
                json!({ "mime": mime, "data_base64": data }),
            )],
        );
    }

    /// Drop the photo locally; the next profile save sends the clear.
    pub fn remove_avatar(&mut self) {
        self.avatar_url = None;
        self.avatar_preview = None;
        self.avatar_removed = true;
    }

    /// Remember a message plaintext, evicting the oldest entries beyond the
    /// bound. UUIDv7 message ids sort by time, so the smallest id is oldest.
    pub(super) fn cache_plaintext(&mut self, message_id: Uuid, text: String) {
        self.plaintexts.insert(message_id, text);
        while self.plaintexts.len() > MAX_CACHED_PLAINTEXTS {
            let Some(oldest) = self.plaintexts.keys().min().copied() else {
                break;
            };
            self.plaintexts.remove(&oldest);
        }
    }
}
