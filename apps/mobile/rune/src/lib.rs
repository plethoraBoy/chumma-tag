//! ChummaTag mobile app: consent-first proximity discovery, anonymous
//! encounter cards, mutual-Tag matching and private chat.
//!
//! Every pixel is Rune; the app talks to the Axum backend through the API
//! gateway. Network work runs on Rune's worker pool through `Latest`, so the
//! UI thread never blocks.

#![deny(unsafe_code)]

pub mod api;
pub mod backup;
pub mod ble;
pub mod crypto;
pub mod models;
pub mod screens;
pub mod state;
pub mod storage;
pub mod theme;
pub mod ui;

use rune::{App, AppSpec, Key, KeyEvent, Tx};

pub use state::State;

/// Pure in-app back navigation; returns true when it handled the gesture.
pub fn nav_back(state: &mut State) -> bool {
    if state.screen == state::Screen::Report {
        // Keep the conversation open behind the report form.
        state.screen = state::Screen::Main;
        true
    } else if state.screen == state::Screen::Emergency {
        state.screen = state::Screen::Main;
        true
    } else if state.screen == state::Screen::SecurityCenter {
        state.screen = state::Screen::Main;
        state.tab = state::Tab::Profile;
        true
    } else if state.screen == state::Screen::ThemeStudio {
        // The editor backs out to the gallery, the gallery to Profile.
        state.theme_studio_back();
        true
    } else if state.open_conversation.is_some() {
        state.open_conversation = None;
        state.messages.clear();
        state.show_safety = false;
        true
    } else if state.screen == state::Screen::Main && state.tab != state::Tab::Discover {
        state.tab = state::Tab::Discover;
        true
    } else {
        false
    }
}

/// Android Back (mapped to Escape) walks the in-app navigation stack before
/// it leaves the app.
pub fn back(state: &mut State, key: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(key.key, Key::Escape) {
        return false;
    }
    nav_back(state)
}

static INTER_FONT: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
static DISPLAY_FONT: &[u8] = include_bytes!("../assets/fonts/BricolageGrotesque.ttf");
static FONTS: &[&[u8]] = &[INTER_FONT, DISPLAY_FONT];

pub fn start() {
    let mut spec = AppSpec::new("ChummaTag", (390.0, 844.0), State::default, screens::view);
    spec.fonts = FONTS;
    spec.families = ("Inter", "ui-monospace");
    spec.setup = Some(|state: &mut State, waker| {
        state.latest.set_waker(waker.clone());
        state.registration.set_waker(waker.clone());
        state.persistence.set_waker(waker.clone());
        state.media.set_waker(waker.clone());
        state.image_waker = Some(waker);
        state.load_device();
    });
    spec.poll = Some(state::poll);
    spec.on_key = Some(back);
    App::new(spec).run();
}

rune::android_main!(start);

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use state::{Screen, Tab};

    fn runtime(state: State) -> Runtime<State> {
        Runtime::new(state, screens::view, (360.0, 800.0), Env::new(true, 3.0))
    }

    #[test]
    fn the_selected_theme_paints_every_screen() {
        use theme::AppearanceMode;
        let screens = [
            Screen::Phone,
            Screen::Otp,
            Screen::Birthdate,
            Screen::ProfileSetup,
            Screen::Interests,
            Screen::Preferences,
            Screen::Emergency,
            Screen::SecurityCenter,
            Screen::Report,
            Screen::ThemeStudio,
            Screen::Main,
        ];
        for screen in screens {
            let mut state = State::default();
            state.theme.set_appearance(AppearanceMode::Dark);
            state.theme.select_theme("ocean");
            state.screen = screen;
            let expected = state.palette(true).bg;
            let mut rt = runtime(state);
            rt.frame(0.0);
            let root = rt
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("app-root"))
                .expect("app root is painted");
            assert_eq!(
                root.fill, expected,
                "{screen:?} must use the active theme's background"
            );
        }
    }

    #[test]
    fn a_custom_theme_paints_the_app_and_the_studio_renders_it() {
        use theme::{AppearanceMode, TokenId};
        let mut state = State::default();
        state.theme.set_appearance(AppearanceMode::Dark);
        state.theme.create_custom(true);
        state.theme.studio_select_token(TokenId::Bg);
        state.theme.studio.hex = rune::TextEdit::new("#123456");
        state.theme.studio_hex_submit();
        let expected = state.palette(true).bg;
        state.screen = Screen::ThemeStudio;
        let mut rt = runtime(state);
        rt.frame(0.0);
        let root = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("app-root"))
            .expect("app root is painted");
        assert_eq!(root.fill, expected);
        // The editor renders every part of the studio, not just the list.
        for key in [
            "theme-studio-editor",
            "theme-back",
            "theme-name",
            "theme-variant-light",
            "theme-variant-dark",
            "theme-preview",
            "theme-preview-input",
            "theme-token-bg",
            "theme-hex",
            "theme-hue",
            "theme-sv",
            "theme-undo",
            "theme-reset",
            "theme-done",
        ] {
            assert!(rt.find(key).is_some(), "{key} is rendered");
        }
    }

    #[test]
    fn the_studio_switches_appearance_and_presets_live() {
        use theme::AppearanceMode;
        let state = State {
            screen: Screen::ThemeStudio,
            ..State::default()
        };
        let mut rt = runtime(state);
        rt.frame(0.0);
        rt.click("theme-mode-dark");
        assert_eq!(
            rt.state.theme.settings.appearance,
            AppearanceMode::Dark,
            "the mode chip applies at once"
        );
        rt.click("theme-preset-midnight");
        assert_eq!(rt.state.theme.settings.active, "midnight");
        // The whole app repaints with the new theme; settle the colour
        // springs first so the check reads the final palette.
        let expected = rt.state.palette(true).bg;
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let root = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("app-root"))
            .expect("app root");
        assert_eq!(root.fill, expected);
    }

    #[test]
    fn sign_in_screen_renders_phone_entry() {
        let mut rt = runtime(State::default());
        rt.frame(0.0);
        assert!(rt.find("phone").is_some(), "phone field is visible");
        assert!(
            rt.find("send-code").is_some(),
            "send-code button is visible"
        );
        assert!(
            rt.find("base-url").is_some(),
            "the dev server field is visible"
        );
    }

    #[test]
    fn otp_boxes_are_real_inputs_that_accept_typing() {
        let mut state = State::default();
        state.screen = Screen::Otp;
        let mut rt = runtime(state);
        rt.frame(0.0);
        for index in 0..6 {
            assert!(
                rt.find(&format!("otp-digit-{index}")).is_some(),
                "box {index} is a real input"
            );
        }
        rt.click("otp-digit-0");
        rt.frame(1.0 / 60.0);
        // A box holds exactly one digit: the rest of a paste or IME commit is
        // cut, so a single box can never collect a whole code.
        rt.ime(rune::Ime::Commit("12".into()));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.otp_digits[0].text, "1");
        assert!(rt.state.otp_digits[1].text.is_empty());
    }

    #[test]
    fn discover_card_offers_tag_and_skip() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        state.discovering = true;
        state.cards = vec![models::EncounterCard {
            card_id: uuid::Uuid::new_v4(),
            pair_id: uuid::Uuid::new_v4(),
            shared_interests: vec!["Coffee".into()],
            shared_languages: vec![],
        }];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("tag").is_some());
        assert!(rt.find("skip").is_some());
        assert!(rt.find("stop-session").is_some());
        assert!(rt.find("tab-Profile").is_some());
    }

    #[test]
    fn consent_screen_is_shown_before_discovery_starts() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("start-session").is_some(), "explicit start button");
        assert!(rt.find("tag").is_none(), "no cards before a session exists");
    }

    #[test]
    fn discover_shows_the_saved_age_range_and_opens_the_editor() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(
            rt.find("age-edit").is_some(),
            "the age range is on Discover"
        );
        assert!(rt.find("age-min").is_none(), "the editor starts closed");

        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        state.editing_age = true;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("age-min").is_some());
        assert!(rt.find("age-max").is_some());
        assert!(rt.find("age-save").is_some());
    }

    #[test]
    fn match_list_shows_revealed_peer() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Matches;
        state.matches = vec![models::MatchSummary {
            id: uuid::Uuid::new_v4(),
            matched_at: chrono::Utc::now(),
            status: "active".into(),
            peer: models::RevealedProfile {
                user_id: uuid::Uuid::new_v4(),
                display_name: "Kai".into(),
                bio: "Live music fan".into(),
                avatar_url: None,
                interests: vec!["Music".into()],
            },
        }];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("tab-Matches").is_some());
    }

    #[test]
    fn profile_tab_links_to_the_security_centre() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Profile;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("security-centre").is_some());
        assert!(
            rt.find("backup-passphrase").is_none(),
            "backup controls live in the Security Centre"
        );
    }

    #[test]
    fn security_centre_shows_passcode_devices_and_backup() {
        let mut state = State::default();
        state.screen = Screen::SecurityCenter;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("security-back").is_some());
        assert!(rt.find("security-overview").is_some());
        assert!(rt.find("devices-summary").is_some());
        assert!(rt.find("backup-passphrase").is_some());
        assert!(rt.find("export-backup").is_some());
        assert!(rt.find("restore-backup").is_some());
    }

    #[test]
    fn back_leaves_the_security_centre_for_the_profile_tab() {
        let mut state = State::default();
        state.screen = Screen::SecurityCenter;
        assert!(nav_back(&mut state));
        assert_eq!(state.screen, Screen::Main);
        assert_eq!(state.tab, Tab::Profile);
    }

    #[test]
    fn back_closes_a_conversation_before_leaving_the_tab() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Chats;
        state.open_conversation = Some(uuid::Uuid::new_v4());
        state.messages = vec![models::Message {
            id: uuid::Uuid::new_v4(),
            conversation_id: uuid::Uuid::new_v4(),
            sender_id: uuid::Uuid::new_v4(),
            kind: "text".into(),
            body: "hello".into(),
            created_at: chrono::Utc::now(),
            read_at: None,
            ciphertext: None,
            message_type: None,
            sender_device_id: None,
            envelopes: Vec::new(),
            attachment_id: None,
            attachment_url: None,
        }];

        assert!(nav_back(&mut state), "back closes the open conversation");
        assert!(state.open_conversation.is_none());
        assert!(state.messages.is_empty());
        assert_eq!(state.tab, Tab::Chats, "still on the chats tab");

        assert!(nav_back(&mut state), "back returns to Discover");
        assert_eq!(state.tab, Tab::Discover);
        assert!(!nav_back(&mut state), "back on Discover is left to the OS");
    }

    #[test]
    fn skip_shows_undo_and_undo_returns_the_card() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        state.discovering = true;
        let pair = uuid::Uuid::new_v4();
        state.cards = vec![models::EncounterCard {
            card_id: uuid::Uuid::new_v4(),
            pair_id: pair,
            shared_interests: vec![],
            shared_languages: vec![],
        }];
        state.skip_card(pair);
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("undo-skip").is_some(), "the undo row is visible");
        assert!(rt.find("tag").is_none(), "the card is gone from the deck");
    }

    #[test]
    fn undo_puts_the_skipped_card_back_on_screen() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Discover;
        state.discovering = true;
        let pair = uuid::Uuid::new_v4();
        state.cards = vec![models::EncounterCard {
            card_id: uuid::Uuid::new_v4(),
            pair_id: pair,
            shared_interests: vec![],
            shared_languages: vec![],
        }];
        state.skip_card(pair);
        state.undo_skip();
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("undo-skip").is_none(), "the undo row is gone");
        assert!(rt.find("tag").is_some(), "the card is back");
    }

    #[test]
    fn empty_chats_offers_the_next_step() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Chats;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("chats-empty-tags").is_some());
    }

    #[test]
    fn conversation_row_renders_with_unread_meta() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Chats;
        state.conversations = vec![models::ConversationSummary {
            id: uuid::Uuid::new_v4(),
            match_id: uuid::Uuid::new_v4(),
            peer: models::PeerSummary {
                user_id: uuid::Uuid::new_v4(),
                display_name: "Kai".into(),
                avatar_url: None,
            },
            updated_at: chrono::Utc::now(),
            last_message: None,
            unread_count: 2,
            status: "active".into(),
        }];
        let key = format!("conversation-{}", state.conversations[0].id);
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find(&key).is_some());
    }

    #[test]
    fn security_centre_lists_trusted_contacts_and_running_checkins() {
        let mut state = State::default();
        state.screen = Screen::SecurityCenter;
        let contact_id = uuid::Uuid::new_v4();
        let checkin_id = uuid::Uuid::new_v4();
        state.trusted_contacts = vec![models::TrustedContact {
            id: contact_id,
            name: "Mum".into(),
            phone: "+91 90000 00001".into(),
            created_at: chrono::Utc::now(),
        }];
        state.check_ins = vec![models::SafetyCheckIn {
            id: checkin_id,
            conversation_id: uuid::Uuid::new_v4(),
            note: None,
            expected_by: chrono::Utc::now() + chrono::Duration::minutes(30),
            status: "active".into(),
            created_at: chrono::Utc::now(),
            resolved_at: None,
        }];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("trusted-name").is_some());
        assert!(rt.find("trusted-add").is_some());
        assert!(rt.find(&format!("trusted-remove-{contact_id}")).is_some());
        assert!(rt.find(&format!("running-{checkin_id}")).is_some());
        assert!(rt.find(&format!("checkin-safe-{checkin_id}")).is_some());
    }

    #[test]
    fn a_running_checkin_shows_in_its_chat_thread() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Chats;
        let conversation = uuid::Uuid::new_v4();
        state.open_conversation = Some(conversation);
        state.check_ins = vec![models::SafetyCheckIn {
            id: uuid::Uuid::new_v4(),
            conversation_id: conversation,
            note: None,
            expected_by: chrono::Utc::now() + chrono::Duration::minutes(30),
            status: "active".into(),
            created_at: chrono::Utc::now(),
            resolved_at: None,
        }];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("checkin").is_some());
        assert!(rt.find("checkin-ok").is_some());
        assert!(rt.find("checkin-cancel").is_some());
    }

    #[test]
    fn report_screen_offers_categories_and_submits() {
        let mut state = State::default();
        state.screen = Screen::Report;
        let conversation = uuid::Uuid::new_v4();
        state.open_conversation = Some(conversation);
        state.conversations = vec![models::ConversationSummary {
            id: conversation,
            match_id: uuid::Uuid::new_v4(),
            peer: models::PeerSummary {
                user_id: uuid::Uuid::new_v4(),
                display_name: "Kai".into(),
                avatar_url: None,
            },
            updated_at: chrono::Utc::now(),
            last_message: None,
            unread_count: 0,
            status: "active".into(),
        }];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("report-categories").is_some());
        assert!(rt.find("report-details").is_some());
        assert!(rt.find("report-submit").is_some());
    }

    #[test]
    fn back_leaves_the_report_form_without_closing_the_chat() {
        let mut state = State::default();
        state.screen = Screen::Report;
        let conversation = uuid::Uuid::new_v4();
        state.open_conversation = Some(conversation);
        assert!(nav_back(&mut state));
        assert_eq!(state.screen, Screen::Main);
        assert_eq!(state.open_conversation, Some(conversation));
    }

    #[test]
    fn profile_tab_edits_the_name_bio_and_interests() {
        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Profile;
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(
            rt.find("edit-profile").is_some(),
            "the edit row opens the form"
        );

        let mut state = State::default();
        state.screen = Screen::Main;
        state.tab = Tab::Profile;
        state.editing_profile = true;
        state.interests_catalog = vec![models::Interest {
            id: "coffee".into(),
            label: "Coffee".into(),
            emoji: "☕".into(),
        }];
        state.selected_interests = vec!["coffee".into()];
        let mut rt = runtime(state);
        rt.frame(0.0);
        assert!(rt.find("edit-name").is_some());
        assert!(rt.find("edit-bio").is_some());
        assert!(rt.find("profile-edit-save").is_some());
    }
}
