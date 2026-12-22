use super::*;

impl State {
    pub fn open_plan(&mut self) {
        self.composing_plan = true;
        self.plan_time = TextEdit::new("");
        self.plan_place = TextEdit::new("");
        self.show_chat_options = false;
    }

    pub fn cancel_plan(&mut self) {
        self.composing_plan = false;
    }

    pub fn send_plan(&mut self, conversation_id: Uuid) {
        let when = self.plan_time.text.trim().to_string();
        let place = self.plan_place.text.trim().to_string();
        if when.is_empty() || place.is_empty() {
            self.flash = Some("Pick a time and a place.".into());
            return;
        }
        let body = format!("Plan: {when} · {place} (proposed)");
        self.message = TextEdit::new(body);
        self.composing_plan = false;
        self.send_current_message(conversation_id);
    }

    pub fn set_checkin(&mut self, conversation_id: Uuid) {
        // Simple local check-in: 30 minutes from now label (static for now).
        self.checkins.insert(conversation_id, "30 minutes".into());
        self.show_chat_options = false;
        let trust = self
            .safety
            .as_ref()
            .map(|s| s.require_mutual_interests)
            .unwrap_or(false);
        let _ = trust; // trust setting is unrelated; keep message clear.
        self.flash = Some("Safety check-in set. Confirm you're safe when you're done.".into());
    }

    pub fn clear_checkin(&mut self, conversation_id: Uuid) {
        self.checkins.remove(&conversation_id);
        self.flash = Some("Check-in cleared. You're marked safe.".into());
    }

    /// Send the current message text (used by normal send and plan).
    pub fn send_current_message(&mut self, conversation_id: Uuid) {
        let body = self.message.text.trim().to_string();
        if body.is_empty() {
            return;
        }
        if self.device_pending {
            self.flash = Some("This device is waiting for approval before it can send.".into());
            return;
        }
        if !self.device_registered {
            self.flash = Some("Setting up secure messaging. Try again in a moment.".into());
            return;
        }
        let envelopes = match self.encrypt_for_conversation(conversation_id, &body) {
            Ok(envelopes) => envelopes,
            Err(err) => {
                self.flash = Some(err);
                return;
            }
        };
        self.message = TextEdit::new("");
        self.request(
            Action::SendMessage {
                conversation_id,
                plaintext: body,
            },
            vec![PendingCall::post(
                format!("/v1/chat/conversations/{conversation_id}/messages"),
                json!({
                    "kind": "text",
                    "device_id": self.device_id,
                    "envelopes": envelopes,
                }),
            )],
        );
    }
}
