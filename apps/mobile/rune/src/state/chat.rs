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

    pub fn start_checkin(&mut self, conversation_id: Uuid) {
        self.show_chat_options = false;
        self.request(
            Action::StartCheckIn { conversation_id },
            vec![PendingCall::post(
                "/v1/safety/checkins",
                json!({ "conversation_id": conversation_id, "duration_minutes": 30 }),
            )],
        );
    }

    pub fn resolve_checkin(&mut self, id: Uuid, safe: bool) {
        self.request(
            Action::ResolveCheckIn { id },
            vec![PendingCall::post(
                format!("/v1/safety/checkins/{id}/resolve"),
                json!({ "status": if safe { "safe" } else { "cancelled" } }),
            )],
        );
    }

    pub fn add_trusted_contact(&mut self) {
        let name = self.trusted_name.text.trim().to_string();
        let phone = self.trusted_phone.text.trim().to_string();
        if name.is_empty() || phone.is_empty() {
            self.flash = Some("Enter a name and phone number for your trusted contact.".into());
            return;
        }
        self.request(
            Action::AddTrustedContact,
            vec![PendingCall::post(
                "/v1/safety/trusted-contacts",
                json!({ "name": name, "phone": phone }),
            )],
        );
    }

    pub fn remove_trusted_contact(&mut self, id: Uuid) {
        self.request(
            Action::RemoveTrustedContact { id },
            vec![PendingCall::delete(format!(
                "/v1/safety/trusted-contacts/{id}"
            ))],
        );
    }

    /// The running check-in for a chat, if any.
    pub fn checkin_for(&self, conversation_id: Uuid) -> Option<&SafetyCheckIn> {
        self.check_ins
            .iter()
            .find(|checkin| checkin.conversation_id == conversation_id)
    }

    /// File a report about the peer of the open conversation. The conversation
    /// id gives moderators context; the server verifies that both people are
    /// participants before storing it.
    pub fn submit_report(&mut self, peer_id: Uuid, conversation_id: Uuid) {
        let details = self.report_details.text.trim().to_string();
        let mut body = json!({
            "target_user_id": peer_id,
            "category": self.report_category,
            "conversation_id": conversation_id,
        });
        if !details.is_empty() {
            body["details"] = json!(details);
        }
        self.request(
            Action::ReportUser {
                peer_id,
                conversation_id,
            },
            vec![PendingCall::post("/v1/safety/reports", body)],
        );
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
