use super::*;
use chummatag_validation::{FieldLimits, TextPurpose};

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
        let when = match chummatag_validation::validate_text(
            &self.plan_time.text,
            TextPurpose::Generic,
            FieldLimits::required(1, 120),
        ) {
            Ok(validated) => validated.value,
            Err(issue) => {
                self.flash = Some(format!("When: {}", issue.message));
                return;
            }
        };
        let place = match chummatag_validation::validate_text(
            &self.plan_place.text,
            TextPurpose::Generic,
            FieldLimits::required(1, 200),
        ) {
            Ok(validated) => validated.value,
            Err(issue) => {
                self.flash = Some(format!("Where: {}", issue.message));
                return;
            }
        };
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
        let name = match chummatag_validation::validate_person_name(&self.trusted_name.text, 80) {
            Ok(name) => name,
            Err(issue) => {
                self.flash = Some(format!("Name: {}", issue.message));
                return;
            }
        };
        let phone = match chummatag_validation::phone::parse_contact_phone(&self.trusted_phone.text)
        {
            Ok(phone) => phone,
            Err(issue) => {
                self.flash = Some(format!("Phone: {}", issue.message));
                return;
            }
        };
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
        let details = match chummatag_validation::validate_text(
            &self.report_details.text,
            TextPurpose::ReportDetails,
            FieldLimits::optional_multiline(2000),
        ) {
            Ok(validated) => validated.value,
            Err(issue) => {
                self.flash = Some(format!("Details: {}", issue.message));
                return;
            }
        };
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
        let body = match chummatag_validation::validate_message(&self.message.text) {
            Ok(body) => body,
            Err(issue) => {
                self.flash = Some(issue.message);
                return;
            }
        };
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
