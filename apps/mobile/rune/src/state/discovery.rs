use super::*;

impl State {
    pub fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.open_conversation = None;
        match tab {
            Tab::Discover => self.refresh_discover(),
            Tab::Matches => self.request(
                Action::LoadMatches,
                vec![PendingCall::get("/v1/matching/matches")],
            ),
            Tab::Chats => self.request(
                Action::LoadConversations,
                vec![PendingCall::get("/v1/chat/conversations")],
            ),
            Tab::Profile => {
                let mut calls = vec![
                    PendingCall::get("/v1/profile/me"),
                    PendingCall::get("/v1/safety/settings"),
                    PendingCall::get("/v1/notifications/preferences"),
                    PendingCall::get("/v1/safety/blocks"),
                    PendingCall::get("/v1/safety/restrictions"),
                ];
                if let Some(me) = self.my_id() {
                    calls.push(PendingCall::get(format!("/v1/chat/users/{me}/devices")));
                }
                // The last two calls load the Security Centre's data.
                calls.push(PendingCall::get("/v1/safety/trusted-contacts"));
                calls.push(PendingCall::get("/v1/safety/checkins"));
                self.request(Action::LoadProfileTab, calls)
            }
        }
    }

    /// Reload nearby cards and the saved search preferences in one request,
    /// so the age range shown on Discover is the one stored on the server.
    pub fn refresh_discover(&mut self) {
        self.request(
            Action::LoadCards,
            vec![
                PendingCall::get("/v1/discovery/cards"),
                PendingCall::get("/v1/profile/me"),
            ],
        );
    }

    /// Skip the first card, but keep it undoable for a moment: the decision
    /// is only sent when the window closes or another decision needs the slot.
    pub fn skip_card(&mut self, pair_id: Uuid) {
        let Some(index) = self.cards.iter().position(|card| card.pair_id == pair_id) else {
            return;
        };
        let card = self.cards.remove(index);
        // Only one Skip stays undoable: the previous one goes out now.
        if self.pending_skip.is_some() {
            self.flush_pending_skip();
        }
        self.pending_skip = Some(PendingSkip {
            card,
            remaining: UNDO_WINDOW_SECONDS,
        });
        self.swipe_x = 0.0;
    }

    /// Put the skipped card back at the front of the deck. Nothing was sent,
    /// so this is a real undo, not a second decision.
    pub fn undo_skip(&mut self) {
        if let Some(pending) = self.pending_skip.take() {
            self.cards.insert(0, pending.card);
            self.swipe_x = 0.0;
            self.flash = Some("Card restored.".into());
        }
    }

    /// Send a Skip that was waiting for its undo window, if any.
    pub fn flush_pending_skip(&mut self) {
        let Some(pending) = self.pending_skip.take() else {
            return;
        };
        let pair_id = pending.card.pair_id;
        self.request(
            Action::Decide {
                pair_id,
                tag: false,
            },
            vec![PendingCall::post(
                format!("/v1/matching/pairs/{pair_id}/decision"),
                json!({ "decision": "skip" }),
            )],
        );
    }

    /// Open the age-range editor, prefilled from the last loaded preferences.
    pub fn begin_age_edit(&mut self) {
        self.editing_age = true;
    }

    /// Close the editor and put the fields back to the saved values.
    pub fn cancel_age_edit(&mut self) {
        self.editing_age = false;
        if let Some(prefs) = self
            .profile
            .as_ref()
            .and_then(|profile| profile.preferences.as_ref())
        {
            self.age_min = TextEdit::new(prefs.age_min.unwrap_or(18).to_string());
            self.age_max = TextEdit::new(prefs.age_max.unwrap_or(99).to_string());
        }
    }

    /// Persist the age range this person is looking for, then refresh cards.
    pub fn save_age_range(&mut self) {
        let parse_age = |text: &str, fallback: i32| -> Result<i32, String> {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(fallback);
            }
            trimmed
                .parse::<i32>()
                .map_err(|_| "Ages are whole numbers.".to_string())
        };
        let min = match parse_age(&self.age_min.text, 18) {
            Ok(value) => value,
            Err(message) => {
                self.error = Some(message);
                return;
            }
        };
        let max = match parse_age(&self.age_max.text, 99) {
            Ok(value) => value,
            Err(message) => {
                self.error = Some(message);
                return;
            }
        };
        // Never silently swap or clamp: show the mismatch instead.
        if let Err(issue) = chummatag_validation::cross::age_range(min, max) {
            self.error = Some(issue.message);
            return;
        }
        self.age_min = TextEdit::new(min.to_string());
        self.age_max = TextEdit::new(max.to_string());
        self.request(
            Action::UpdateAgeRange,
            vec![
                PendingCall::put(
                    "/v1/profile/me/preferences",
                    json!({ "age_min": min, "age_max": max }),
                ),
                PendingCall::get("/v1/discovery/cards"),
            ],
        );
    }

    pub fn sign_out_locally(&mut self) {
        self.session = None;
        self.screen = Screen::Phone;
        self.tab = Tab::Discover;
        self.onboarding = Onboarding::default();
        self.cards.clear();
        self.matches.clear();
        self.conversations.clear();
        self.messages.clear();
        self.open_conversation = None;
        self.profile = None;
        self.safety = None;
        self.notification_prefs = None;
        self.blocked.clear();
        self.restrictions.clear();
        self.discovering = false;
        // Keep the device identity and its plaintext cache: signing back in
        // reuses it, and a different account resets it at sign-in. Only
        // re-derivable content is dropped.
        self.attachment_images.clear();
        self.show_safety = false;
        self.backup_passphrase = TextEdit::new("");
        self.my_devices.clear();
        self.device_pending = false;
        self.pin_set = false;
        self.pin_new = TextEdit::new("");
        self.pin_approve = TextEdit::new("");
    }

    pub fn route_after_onboarding(&mut self) {
        // First-run order: name, then interests (and who you want to see),
        // then the 18+ birthdate check before the app opens.
        if self.onboarding.needs_profile {
            self.screen = Screen::ProfileSetup;
        } else if self.onboarding.needs_interests {
            self.screen = Screen::Interests;
            self.request(
                Action::LoadInterests,
                vec![PendingCall::get("/v1/profile/interests")],
            );
        } else if self.onboarding.needs_birthdate {
            self.screen = Screen::Birthdate;
        } else if self.onboarding.needs_preferences {
            self.screen = Screen::Preferences;
        } else {
            self.screen = Screen::Main;
            self.tab = Tab::Discover;
            self.flash = Some("Welcome to ChummaTag.".into());
            self.refresh_discover();
        }
    }
}
