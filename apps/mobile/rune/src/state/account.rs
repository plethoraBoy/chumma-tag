use super::*;
use chummatag_validation as validation;

impl State {
    /// The server caps interests at ten.
    pub const MAX_INTERESTS: usize = 10;

    pub fn my_id(&self) -> Option<Uuid> {
        self.session.as_ref().map(|session| session.user.id)
    }
    pub fn me(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Toggle one interest chip, never going over the server's cap.
    pub fn toggle_interest(&mut self, id: &str) {
        if let Some(index) = self
            .selected_interests
            .iter()
            .position(|existing| existing == id)
        {
            self.selected_interests.remove(index);
            return;
        }
        if self.selected_interests.len() >= Self::MAX_INTERESTS {
            self.error = Some(format!(
                "You can pick up to {} interests.",
                Self::MAX_INTERESTS
            ));
            return;
        }
        self.selected_interests.push(id.to_string());
    }

    /// Toggle one "looking for" option.
    pub fn toggle_looking_for(&mut self, id: &str) {
        if let Some(index) = self.looking_for.iter().position(|existing| existing == id) {
            self.looking_for.remove(index);
        } else {
            self.looking_for.push(id.to_string());
        }
    }

    /// Count the OTP resend cooldown down; true when the display changed.
    pub fn tick_otp_cooldown(&mut self, dt: f64) -> bool {
        if self.otp_cooldown <= 0.0 {
            return false;
        }
        self.otp_cooldown = (self.otp_cooldown - dt).max(0.0);
        true
    }

    /// Add one validated language tag (max six, no duplicates).
    pub fn add_language(&mut self, raw: &str) {
        let tag = match validation::validate_language_tag(raw) {
            Ok(tag) => tag,
            Err(issue) => {
                self.error = Some(issue.message);
                return;
            }
        };
        if self.preferred_languages.len() >= 6 {
            self.error = Some("You can add up to 6 languages.".into());
            return;
        }
        if !self
            .preferred_languages
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&tag))
        {
            self.preferred_languages.push(tag);
        }
        self.language_input = TextEdit::new("");
    }

    pub fn remove_language(&mut self, tag: &str) {
        self.preferred_languages
            .retain(|existing| !existing.eq_ignore_ascii_case(tag));
    }

    /// Queue a batch of API calls; [`poll`] applies the responses.
    pub fn request(&mut self, action: Action, calls: Vec<PendingCall>) {
        if calls.is_empty() {
            return;
        }
        let base = self.base_url.text.trim();
        if !is_http_url(base) {
            self.error = Some("The API server must be an http:// or https:// URL.".into());
            return;
        }
        self.busy = true;
        self.error = None;
        let context = self.context(calls);
        self.latest.request(action.clone(), move |action| {
            (action, execute_batch(context))
        });
    }

    pub(super) fn context(&self, calls: Vec<PendingCall>) -> RequestContext {
        RequestContext {
            base_url: self.base_url.text.trim().to_string(),
            access_token: self.session.as_ref().map(|s| s.tokens.access_token.clone()),
            refresh_token: self
                .session
                .as_ref()
                .map(|s| s.tokens.refresh_token.clone()),
            calls,
        }
    }

    /// Publish this device's identity key and top up its one-time keys.
    ///
    /// Runs once per launch, and again whenever the server-reported supply is
    /// low, in its own background slot so a screen request never cancels it.
    pub fn register_device(&mut self) {
        if !self.keys_loaded || self.session.is_none() {
            return;
        }
        if self.keys_replenished
            && self
                .one_time_keys_available
                .is_some_and(|available| available >= ONE_TIME_KEYS_LOW_WATER)
        {
            return;
        }
        // No stored identity was adopted (first run, or it belonged to another
        // account): create the key now so registration can be persisted.
        if self.pickle_key.is_none() {
            self.pickle_key = Some(random_pickle_key());
        }
        let device_id = self.device_id.unwrap_or_else(Uuid::new_v4);
        self.device_id = Some(device_id);
        let identity_key = self.crypto.identity_key();
        let one_time_keys: Vec<Value> = self
            .crypto
            .generate_one_time_keys(ONE_TIME_KEYS_PER_UPLOAD)
            .into_iter()
            .map(|key| json!({ "key_id": key.key_id, "public_key": key.public_key }))
            .collect();
        let context = self.context(vec![PendingCall::post(
            "/v1/chat/devices",
            json!({
                "device_id": device_id,
                "identity_key": identity_key,
                "signing_key": self.crypto.signing_key(),
                "one_time_keys": one_time_keys,
            }),
        )]);
        self.registration
            .request((), move |_| execute_batch(context));
    }

    /// Approve another device of this account: sign its canonical statement
    /// with this device's key and ask the server to activate it. Only an
    /// approved device can do this; the server verifies the signature.
    pub fn approve_device(&mut self, device_id: Uuid) {
        let (Some(me), Some(my_device)) = (self.my_id(), self.device_id) else {
            return;
        };
        let Some(target) = self
            .my_devices
            .iter()
            .find(|device| device.device_id == device_id)
        else {
            return;
        };
        let message = device_approval_message(me, device_id, &target.identity_key);
        let signature = self.crypto.sign(message.as_bytes());
        self.request(
            Action::ApproveDevice { device_id },
            vec![
                PendingCall::post(
                    format!("/v1/chat/devices/{device_id}/approve"),
                    json!({
                        "approver_device_id": my_device,
                        "signature": signature,
                    }),
                ),
                PendingCall::get(format!("/v1/chat/users/{me}/devices")),
            ],
        );
    }

    /// Set or change the approval PIN. When a PIN already exists and this
    /// device is approved, the signature path is not needed.
    pub fn set_approval_pin(&mut self) {
        let pin = match validation::fields::validate_digit_code(&self.pin_new.text, 6, 12) {
            Ok(pin) => pin,
            Err(issue) => {
                self.error = Some(issue.message);
                return;
            }
        };
        let (Some(me), Some(device)) = (self.my_id(), self.device_id) else {
            return;
        };
        let message = approval_pin_message(me, device, &pin);
        let signature = self.crypto.sign(message.as_bytes());
        self.request(
            Action::SetApprovalPin,
            vec![PendingCall::put(
                "/v1/chat/approval-pin",
                json!({
                    "device_id": device,
                    "signature": signature,
                    "new_pin": pin,
                }),
            )],
        );
    }

    /// Approve this pending device with the account's approval PIN.
    pub fn approve_device_with_pin(&mut self, device_id: Uuid) {
        let pin = match validation::fields::validate_digit_code(&self.pin_approve.text, 6, 12) {
            Ok(pin) => pin,
            Err(issue) => {
                self.error = Some(issue.message);
                return;
            }
        };
        let Some(me) = self.my_id() else {
            return;
        };
        self.request(
            Action::ApproveWithPin { device_id },
            vec![
                PendingCall::post(
                    format!("/v1/chat/devices/{device_id}/approve-with-pin"),
                    json!({ "pin": pin }),
                ),
                PendingCall::get(format!("/v1/chat/users/{me}/devices")),
            ],
        );
    }

    pub fn lock_now(&mut self) {
        if self.passcode.is_some() {
            self.locked = true;
            self.passcode_input = TextEdit::new("");
            self.lock_error = None;
        }
    }

    pub fn begin_passcode_setup(&mut self) {
        self.setting_passcode = true;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
    }

    pub fn cancel_passcode_setup(&mut self) {
        self.setting_passcode = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
    }

    pub fn save_passcode(&mut self) {
        let a = match validation::fields::validate_digit_code(&self.passcode_input.text, 4, 12) {
            Ok(code) => code,
            Err(issue) => {
                self.lock_error = Some(issue.message);
                return;
            }
        };
        let b = self.passcode_confirm.text.trim();
        if let Err(issue) = validation::cross::confirmation(&a, b, "passcode") {
            self.lock_error = Some(issue.message);
            return;
        }
        self.passcode = Some(a);
        self.setting_passcode = false;
        self.locked = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
        self.flash = Some("Passcode set. Lock the app when you need privacy.".into());
    }

    pub fn remove_passcode(&mut self) {
        self.passcode = None;
        self.locked = false;
        self.setting_passcode = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
        self.flash = Some("Passcode removed.".into());
    }

    /// Open the Profile editor, prefilled with the loaded profile. The
    /// interest catalog is fetched once if onboarding never loaded it.
    pub fn begin_profile_edit(&mut self) {
        self.editing_profile = true;
        if let Some(profile) = self.profile.as_ref().and_then(|me| me.profile.as_ref()) {
            self.display_name = TextEdit::new(profile.display_name.clone());
            self.bio = TextEdit::new(profile.bio.clone());
            self.selected_interests = profile.interests.clone();
            self.preferred_languages = profile.languages.clone();
            self.avatar_url = profile.avatar_url.clone();
            self.avatar_preview = None;
            self.avatar_removed = false;
        }
        if self.interests_catalog.is_empty() {
            self.request(
                Action::LoadInterests,
                vec![PendingCall::get("/v1/profile/interests")],
            );
        }
    }

    pub fn cancel_profile_edit(&mut self) {
        self.editing_profile = false;
    }

    /// Persist name, bio and interests, then close the editor.
    pub fn save_profile_edit(&mut self) {
        let display_name = match validation::validate_display_name(&self.display_name.text) {
            Ok(name) => name,
            Err(issue) => {
                self.error = Some(format!("Display name: {}", issue.message));
                return;
            }
        };
        let bio = match validation::validate_bio(&self.bio.text) {
            Ok(bio) => bio,
            Err(issue) => {
                self.error = Some(format!("Bio: {}", issue.message));
                return;
            }
        };
        let interests = self.selected_interests.clone();
        let languages = self.preferred_languages.clone();
        let mut body = json!({
            "display_name": display_name,
            "bio": bio,
            "interests": interests,
            "languages": languages,
        });
        if let Some(url) = &self.avatar_url {
            body["avatar_url"] = json!(url);
        } else if self.avatar_removed {
            body["avatar_url"] = json!("");
        }
        self.request(
            Action::UpdateProfileDetails,
            vec![PendingCall::put("/v1/profile/me", body)],
        );
    }

    pub fn unlock_with_passcode(&mut self) {
        let entered = self.passcode_input.text.trim().to_string();
        if Some(entered.as_str()) == self.passcode.as_deref() {
            self.locked = false;
            self.passcode_input = TextEdit::new("");
            self.lock_error = None;
        } else {
            self.lock_error = Some("Wrong passcode. Try again.".into());
            self.passcode_input = TextEdit::new("");
        }
    }
}
