use super::*;
use crate::theme::color::{contrast_ratio, oklab_distance, parse_hex, to_hex};
use crate::theme::custom::MAX_CUSTOM_THEMES;
use crate::theme::persist::{self, AppearanceMode, ThemeSettings};
use crate::theme::preset;
use crate::theme::tokens::{ThemeTokens, TokenId};
use crate::ui;
use rune::prefs::Prefs;
use rune::{Color, TextEdit};
use uuid::Uuid;

fn runtime() -> ThemeRuntime {
    ThemeRuntime::with_prefs(Prefs::memory())
}

fn temp_store(name: &str) -> (Prefs, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "chummatag-theme-{name}-{}.json",
        Uuid::new_v4().simple()
    ));
    (Prefs::at(&path), path)
}

fn assert_contrast(what: &str, fg: Color, bg: Color, minimum: f32) {
    let ratio = contrast_ratio(fg, bg);
    assert!(
        ratio >= minimum,
        "{what}: {ratio:.2}:1 is below {minimum:.1}:1"
    );
}

#[test]
fn there_are_twelve_named_presets_with_unique_grounds() {
    let presets = preset::presets();
    assert_eq!(presets.len(), 12);
    let expected = [
        "Classic",
        "Midnight",
        "Ocean",
        "Forest",
        "Sunset",
        "Rose",
        "Violet",
        "Amber",
        "Nord",
        "Cyberpunk",
        "Minimal",
        "AMOLED Black",
    ];
    for (preset, name) in presets.iter().zip(expected) {
        assert_eq!(preset.name, name);
    }
    for dark in [false, true] {
        let mut grounds = std::collections::HashSet::new();
        for preset in presets {
            let tokens = if dark { &preset.dark } else { &preset.light };
            assert!(
                grounds.insert(tokens.bg.clone()),
                "{} repeats a background",
                preset.id
            );
        }
    }
}

#[test]
fn every_preset_is_complete_and_readable_in_both_appearances() {
    for preset in preset::presets() {
        for dark in [false, true] {
            let tokens = if dark { &preset.dark } else { &preset.light };
            assert!(
                tokens.is_complete(),
                "{} is missing {:?}",
                preset.id,
                tokens.invalid_fields()
            );
            let p = ui::palette_from_tokens(tokens, dark);
            let what = format!("{} ({})", preset.id, if dark { "dark" } else { "light" });
            assert_contrast(&format!("{what} text"), p.text, p.bg, 7.0);
            assert_contrast(&format!("{what} secondary"), p.muted, p.surface, 4.5);
            assert_contrast(&format!("{what} muted"), p.faint, p.surface, 4.5);
            assert_contrast(&format!("{what} button ink"), p.on_brand, p.brand, 4.5);
            assert_contrast(
                &format!("{what} nav ink"),
                p.nav_active_ink,
                p.nav_active,
                4.5,
            );
            assert_contrast(&format!("{what} nav idle"), p.nav_inactive, p.nav_bg, 4.5);
            assert_contrast(&format!("{what} count ink"), p.on_mint, p.mint, 4.5);
            assert_contrast(&format!("{what} icon"), p.icon, p.surface, 3.0);
            assert!(
                oklab_distance(p.mint, p.coral) >= 0.1,
                "{what}: success and danger look alike"
            );
        }
    }
}

#[test]
fn appearance_modes_resolve_to_the_expected_palette() {
    assert!(AppearanceMode::System.is_dark(true));
    assert!(!AppearanceMode::System.is_dark(false));
    assert!(AppearanceMode::Dark.is_dark(false));
    assert!(!AppearanceMode::Light.is_dark(true));
    assert_eq!(
        ThemeSettings::default().appearance,
        AppearanceMode::System,
        "the default follows the device"
    );
}

#[test]
fn hex_validation_rejects_bad_values_and_keeps_the_old_colour() {
    let mut tokens = ThemeTokens::fallback(true);
    let before = tokens.bg.clone();
    assert!(!tokens.set_hex(TokenId::Bg, "#12345"));
    assert!(!tokens.set_hex(TokenId::Bg, "not a colour"));
    assert_eq!(tokens.bg, before, "an invalid value never applies");
    assert!(tokens.set_hex(TokenId::Bg, "112233"));
    assert_eq!(tokens.bg, "#112233");
}

#[test]
fn corrupt_tokens_are_replaced_by_safe_defaults() {
    let mut tokens = ThemeTokens::fallback(false);
    tokens.text = "nope".into();
    tokens.surface = "".into();
    let fallback = ThemeTokens::fallback(false);
    let clean = tokens.sanitized(&fallback);
    assert_eq!(clean.text, fallback.text);
    assert_eq!(clean.surface, fallback.surface);
    assert!(clean.is_complete());
}

#[test]
fn button_ink_is_chosen_automatically() {
    let mut tokens = ThemeTokens::fallback(false);
    tokens.brand = "#FFFFFF".into();
    assert_eq!(
        ui::palette_from_tokens(&tokens, false).on_brand,
        Color::BLACK
    );
    tokens.brand = "#000000".into();
    assert_eq!(
        ui::palette_from_tokens(&tokens, false).on_brand,
        Color::WHITE
    );
}

#[test]
fn a_success_colour_too_close_to_danger_is_moved_away() {
    let mut tokens = ThemeTokens::fallback(true);
    tokens.success = tokens.danger.clone();
    let p = ui::palette_from_tokens(&tokens, true);
    assert!(
        oklab_distance(p.mint, p.coral) >= 0.12,
        "success {:#?} vs danger {:#?}",
        to_hex(p.mint),
        to_hex(p.coral)
    );
}

#[test]
fn creating_a_theme_copies_the_active_preset_and_selects_it() {
    let mut theme = runtime();
    theme.select_theme("ocean");
    theme.create_custom(false);
    let draft = theme.studio.draft().expect("draft");
    let id = draft.custom.id.clone();
    assert!(id.starts_with("custom-"));
    assert_eq!(draft.custom.base, "ocean");
    assert_eq!(draft.custom.light, preset::preset("ocean").unwrap().light);
    assert_eq!(theme.settings.active, id);
    assert_eq!(theme.settings.custom.len(), 1);
    assert!(theme.studio.is_editing());
}

#[test]
fn editing_a_theme_updates_the_saved_copy_and_survives_undo_reset() {
    let mut theme = runtime();
    theme.create_custom(false);
    let id = theme.studio.draft().unwrap().custom.id.clone();
    let origin = theme.studio.draft().unwrap().origin.light.clone();

    theme.studio_select_token(TokenId::Bg);
    theme.studio.hex = TextEdit::new("#010203");
    theme.studio_hex_submit();
    assert_eq!(theme.studio.draft().unwrap().custom.light.bg, "#010203");
    assert_eq!(
        theme.settings.custom_theme(&id).unwrap().light.bg,
        "#010203"
    );

    theme.studio_undo();
    assert_eq!(theme.studio.draft().unwrap().custom.light.bg, origin.bg);
    assert_eq!(
        theme.settings.custom_theme(&id).unwrap().light.bg,
        origin.bg
    );

    theme.studio.hex = TextEdit::new("#040506");
    theme.studio_hex_submit();
    theme.studio_reset();
    assert_eq!(theme.studio.draft().unwrap().custom.light.bg, origin.bg);
}

#[test]
fn a_theme_can_be_renamed_and_deleted() {
    let mut theme = runtime();
    theme.create_custom(false);
    let id = theme.studio.draft().unwrap().custom.id.clone();
    theme.studio.name = TextEdit::new("Aurora");
    theme.studio_name_submit();
    assert_eq!(theme.settings.custom_theme(&id).unwrap().name, "Aurora");

    theme.delete_custom(&id);
    assert!(theme.settings.custom_theme(&id).is_none());
    assert_eq!(theme.settings.active, preset::CLASSIC);
    assert!(
        !theme.studio.is_editing(),
        "the editor closes with its theme"
    );
}

#[test]
fn an_empty_name_is_rejected() {
    let mut theme = runtime();
    theme.create_custom(false);
    let before = theme.studio.draft().unwrap().custom.name.clone();
    theme.studio.name = TextEdit::new("   ");
    theme.studio_name_submit();
    assert_eq!(theme.studio.draft().unwrap().custom.name, before);
    assert!(theme.studio.status.as_ref().unwrap().error);
}

#[test]
fn invalid_hex_never_changes_the_draft() {
    let mut theme = runtime();
    theme.create_custom(false);
    theme.studio_select_token(TokenId::Surface);
    let before = theme.studio.draft().unwrap().custom.light.surface.clone();
    theme.studio.hex = TextEdit::new("#12");
    theme.studio_hex_submit();
    assert_eq!(theme.studio.draft().unwrap().custom.light.surface, before);
    assert!(theme.studio.status.as_ref().unwrap().error);
}

#[test]
fn a_valid_hex_field_previews_before_it_is_committed() {
    let mut theme = runtime();
    theme.create_custom(false);
    theme.studio_select_token(TokenId::Bg);
    theme.studio.hex = TextEdit::new("#112233");
    assert_eq!(theme.studio.live_tokens(false).unwrap().bg, "#112233");
    theme.studio.hex = TextEdit::new("nope");
    assert_eq!(
        theme.studio.live_tokens(false).unwrap().bg,
        theme.saved_tokens(false).bg,
        "invalid text leaves the last colour showing"
    );
}

#[test]
fn picker_drags_change_the_selected_colour() {
    let mut theme = runtime();
    theme.create_custom(false);
    theme.studio_select_token(TokenId::Brand);
    let before = theme.studio.draft().unwrap().custom.light.brand.clone();

    // Press at the far right of the saturation square: full saturation.
    theme.studio_sv_drag(rune::Phase::Down, 300.0, 0.0, 300.0, 150.0);
    theme.studio_sv_drag(rune::Phase::Up, 300.0, 0.0, 300.0, 150.0);
    let after = theme.studio.draft().unwrap().custom.light.brand.clone();
    assert_ne!(before, after);

    theme.studio_hue_drag(rune::Phase::Down, 100.0, 200.0);
    theme.studio_hue_drag(rune::Phase::Up, 100.0, 200.0);
    let hue = theme.studio.hsv.h;
    assert!((hue - 180.0).abs() < 1.0, "hue {hue}");
}

#[test]
fn theme_settings_survive_a_restart() {
    let (prefs, path) = temp_store("restart");
    let expected = {
        let mut theme = ThemeRuntime::with_prefs(prefs);
        theme.set_appearance(AppearanceMode::Dark);
        theme.select_theme("rose");
        theme.create_custom(true);
        theme.studio_select_token(TokenId::Bg);
        theme.studio.hex = TextEdit::new("#0A0B0C");
        theme.studio_hex_submit();
        theme.settings.clone()
    };
    let reloaded = ThemeRuntime::with_prefs(Prefs::at(&path));
    assert_eq!(reloaded.settings, expected);
    assert_eq!(reloaded.settings.appearance, AppearanceMode::Dark);
    let active = reloaded
        .settings
        .custom_theme(&reloaded.settings.active)
        .unwrap();
    assert_eq!(active.dark.bg, "#0A0B0C", "the dark palette was edited");
    let _ = std::fs::remove_file(path);
}

#[test]
fn corrupt_saved_settings_fall_back_to_the_default_theme() {
    let (mut prefs, path) = temp_store("corrupt");
    prefs
        .set(persist::THEME_KEY, &"{not json".to_string())
        .unwrap();
    let theme = ThemeRuntime::with_prefs(prefs);
    assert_eq!(theme.settings, ThemeSettings::default());
    assert_eq!(theme.active_name(), "Classic");
    let _ = std::fs::remove_file(path);
}

#[test]
fn settings_from_an_unknown_version_are_ignored() {
    let (mut prefs, path) = temp_store("version");
    let json = r#"{"version":99,"appearance":"dark","active":"ocean","custom":[]}"#;
    prefs.set(persist::THEME_KEY, &json.to_string()).unwrap();
    let theme = ThemeRuntime::with_prefs(prefs);
    assert_eq!(theme.settings, ThemeSettings::default());
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_missing_active_theme_falls_back_to_classic() {
    let (mut prefs, path) = temp_store("missing");
    let json = r#"{"version":1,"appearance":"light","active":"gone","custom":[]}"#;
    prefs.set(persist::THEME_KEY, &json.to_string()).unwrap();
    let theme = ThemeRuntime::with_prefs(prefs);
    assert_eq!(theme.settings.active, preset::CLASSIC);
    assert_eq!(theme.settings.appearance, AppearanceMode::Light);
    let _ = std::fs::remove_file(path);
}

#[test]
fn corrupt_custom_theme_tokens_are_repaired_on_load() {
    let (mut prefs, path) = temp_store("repair");
    let json = r##"{"version":1,"appearance":"system","active":"custom-a","custom":[{"id":"custom-a","name":"Broken","base":"ocean","light":{"bg":"nope","text":"#123456"},"dark":{}}]}"##;
    prefs.set(persist::THEME_KEY, &json).unwrap();
    let theme = ThemeRuntime::with_prefs(prefs);
    let custom = theme.settings.custom_theme("custom-a").expect("kept");
    assert!(custom.light.is_complete());
    assert!(custom.dark.is_complete());
    assert_eq!(custom.light.text, "#123456", "valid fields are kept");
    assert_eq!(custom.light.bg, preset::preset("ocean").unwrap().light.bg);
    let _ = std::fs::remove_file(path);
}

#[test]
fn restoring_defaults_keeps_people_s_own_themes() {
    let mut theme = runtime();
    theme.set_appearance(AppearanceMode::Dark);
    theme.select_theme("cyberpunk");
    theme.create_custom(true);
    let id = theme.studio.draft().unwrap().custom.id.clone();
    theme.restore_defaults();
    assert_eq!(theme.settings.active, preset::CLASSIC);
    assert_eq!(theme.settings.appearance, AppearanceMode::System);
    assert!(theme.settings.custom_theme(&id).is_some());
}

#[test]
fn the_custom_theme_list_is_bounded() {
    let mut theme = runtime();
    for _ in 0..MAX_CUSTOM_THEMES {
        theme.create_custom(false);
        theme.close_editor();
    }
    assert_eq!(theme.settings.custom.len(), MAX_CUSTOM_THEMES);
    theme.create_custom(false);
    assert_eq!(theme.settings.custom.len(), MAX_CUSTOM_THEMES);
    assert!(theme.studio.status.as_ref().unwrap().error);
    assert!(!theme.studio.is_editing());
}

#[test]
fn the_studio_previews_the_draft_everywhere() {
    let mut theme = runtime();
    theme.create_custom(false);
    theme.studio_select_token(TokenId::Bg);
    theme.studio.hex = TextEdit::new("#101010");
    theme.studio_hex_submit();
    assert_eq!(theme.tokens(false).bg, "#101010");
    // Leaving the editor keeps the committed draft, it does not revert.
    theme.close_editor();
    assert_eq!(theme.saved_tokens(false).bg, "#101010");
}

#[test]
fn every_token_round_trips_through_its_hex_string() {
    for preset in preset::presets() {
        for dark in [false, true] {
            let tokens = if dark { &preset.dark } else { &preset.light };
            for id in TokenId::ALL {
                let color = parse_hex(id.get(tokens)).expect("valid token");
                assert_eq!(to_hex(color), id.get(tokens).to_uppercase(), "{id:?}");
            }
        }
    }
}
