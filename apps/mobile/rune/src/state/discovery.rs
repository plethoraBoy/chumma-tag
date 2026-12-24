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
        self.onboarding_checked = true;
        self.otp_cooldown = 0.0;
        self.otp_digits = std::array::from_fn(|_| TextEdit::new(""));
        self.birthdate = TextEdit::new("");
        self.display_name = TextEdit::new("");
        self.bio = TextEdit::new("");
        self.selected_interests.clear();
        self.looking_for.clear();
        self.preferred_languages.clear();
        self.language_input = TextEdit::new("");
        self.discoverable = true;
        self.preferences_prefilled = false;
        self.avatar_url = None;
        self.avatar_preview = None;
        self.avatar_removed = false;
        self.cards.clear();
        self.matches.clear();
        self.new_match = None;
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

    /// Ask the profile service for the full onboarding flags. Identity only
    /// knows the birthdate step; profile, interests and preferences live in
    /// the profile service's schema.
    pub fn reconcile_onboarding(&mut self) {
        self.onboarding_checked = false;
        self.request(
            Action::ReconcileOnboarding,
            vec![PendingCall::get("/v1/profile/me")],
        );
    }

    /// Merge profile-service flags without ever clearing the birthdate step:
    /// only the identity service knows whether an 18+ birthdate was saved.
    pub fn merge_server_onboarding(&mut self, server: &Onboarding) {
        self.onboarding.needs_profile = server.needs_profile;
        self.onboarding.needs_interests = server.needs_interests;
        self.onboarding.needs_preferences = server.needs_preferences;
    }

    /// Adopt a `/v1/profile/me` response: flags, saved profile and preferences.
    pub fn adopt_profile(&mut self, profile: MyProfileResponse) {
        self.merge_server_onboarding(&profile.onboarding);
        if let Some(saved) = &profile.profile {
            if self.display_name.text.trim().is_empty() {
                self.display_name = TextEdit::new(saved.display_name.clone());
            }
            if self.bio.text.trim().is_empty() {
                self.bio = TextEdit::new(saved.bio.clone());
            }
            if self.selected_interests.is_empty() && !saved.interests.is_empty() {
                self.selected_interests = saved.interests.clone();
            }
            if !self.avatar_removed {
                self.avatar_url = saved.avatar_url.clone();
            }
        }
        if let Some(prefs) = &profile.preferences {
            if !self.preferences_prefilled {
                self.looking_for = prefs.looking_for.clone();
                self.preferred_languages = prefs.languages.clone();
                self.discoverable = prefs.discoverable;
                if let Some(min) = prefs.age_min {
                    self.age_min = TextEdit::new(min.to_string());
                }
                if let Some(max) = prefs.age_max {
                    self.age_max = TextEdit::new(max.to_string());
                }
                self.preferences_prefilled = true;
            }
        }
        self.profile = Some(profile);
    }

    /// True while the user is somewhere in the first-run flow.
    pub fn in_onboarding(&self) -> bool {
        matches!(
            self.screen,
            Screen::Checking
                | Screen::Birthdate
                | Screen::ProfileSetup
                | Screen::Interests
                | Screen::Preferences
        )
    }

    pub fn route_after_onboarding(&mut self) {
        // First-run order matches the backend's flags: the 18+ birthdate
        // check, then profile, interests and preferences. The discovery
        // privacy explanation ends the preferences step, before Main.
        if self.onboarding.needs_birthdate {
            self.screen = Screen::Birthdate;
        } else if !self.onboarding_checked {
            self.screen = Screen::Checking;
        } else if self.onboarding.needs_profile {
            self.screen = Screen::ProfileSetup;
        } else if self.onboarding.needs_interests {
            self.screen = Screen::Interests;
            // Load the catalog once; repeated visits reuse it.
            if self.interests_catalog.is_empty() {
                self.request(
                    Action::LoadInterests,
                    vec![PendingCall::get("/v1/profile/interests")],
                );
            }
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
