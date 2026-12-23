//! Local, private persistence of theme preferences.
//!
//! Themes live in Rune's app-preferences store (`rune::prefs::Prefs`): a small
//! JSON file in the platform config directory, scoped to this app. That is a
//! different mechanism from the E2EE device identity, which lives in the
//! platform credential store under `com.chummatag.e2ee`; theme code never
//! reads or writes that service. Nothing here is tied to a signed-in account,
//! so preferences survive sign-out, account switches and restarts.

use rune::prefs::Prefs;
use serde::{Deserialize, Serialize};

use crate::theme::custom::CustomTheme;
use crate::theme::preset::{self, CLASSIC};
use crate::theme::tokens::ThemeTokens;

/// Reverse-DNS id of the app's preference folder.
pub const PREFS_APP_ID: &str = "com.chummatag.app";
/// The one key holding every theme setting, versioned inside its JSON.
pub const THEME_KEY: &str = "theme";
/// Layout version of the stored document.
pub const SETTINGS_VERSION: u32 = 1;

/// How the app chooses between a theme's light and dark palettes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    /// Follow the device.
    #[default]
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    pub const ALL: [AppearanceMode; 3] = [
        AppearanceMode::System,
        AppearanceMode::Light,
        AppearanceMode::Dark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AppearanceMode::System => "System",
            AppearanceMode::Light => "Light",
            AppearanceMode::Dark => "Dark",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            AppearanceMode::System => "system",
            AppearanceMode::Light => "light",
            AppearanceMode::Dark => "dark",
        }
    }

    /// Whether the dark palette should be used right now.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            AppearanceMode::System => system_dark,
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
        }
    }
}

/// Everything the theme engine remembers between launches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeSettings {
    pub version: u32,
    pub appearance: AppearanceMode,
    /// Id of the selected preset or custom theme.
    pub active: String,
    /// People's own themes, newest last.
    #[serde(default)]
    pub custom: Vec<CustomTheme>,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        ThemeSettings {
            version: SETTINGS_VERSION,
            appearance: AppearanceMode::System,
            active: CLASSIC.to_string(),
            custom: Vec::new(),
        }
    }
}

impl ThemeSettings {
    pub fn custom_theme(&self, id: &str) -> Option<&CustomTheme> {
        self.custom.iter().find(|theme| theme.id == id)
    }

    pub fn custom_theme_mut(&mut self, id: &str) -> Option<&mut CustomTheme> {
        self.custom.iter_mut().find(|theme| theme.id == id)
    }

    /// The active theme's display name.
    pub fn active_name(&self) -> &str {
        if let Some(preset) = preset::preset(&self.active) {
            return preset.name;
        }
        self.custom_theme(&self.active)
            .map(|theme| theme.name.as_str())
            .unwrap_or("Classic")
    }
}

/// Parse a stored document, rejecting anything unreadable or from an
/// unknown version. Never panics on user-controlled text.
pub fn parse_settings(json: &str) -> Option<ThemeSettings> {
    let settings: ThemeSettings = serde_json::from_str(json).ok()?;
    (settings.version == SETTINGS_VERSION).then_some(settings)
}

/// Bring a decoded document into a safe, usable shape: unique ids, valid
/// names and complete palettes, and an active theme that exists.
pub fn validated(mut settings: ThemeSettings) -> ThemeSettings {
    let mut seen = std::collections::HashSet::new();
    settings.custom.retain_mut(|theme| {
        let name = match crate::theme::custom::clean_name(&theme.name) {
            Some(name) => name,
            None => return false,
        };
        if !theme.id.starts_with("custom-") || !seen.insert(theme.id.clone()) {
            return false;
        }
        let fallback = preset::preset(&theme.base)
            .map(|base| (base.light.clone(), base.dark.clone()))
            .unwrap_or_else(|| (ThemeTokens::fallback(false), ThemeTokens::fallback(true)));
        theme.name = name;
        theme.light = theme.light.sanitized(&fallback.0);
        theme.dark = theme.dark.sanitized(&fallback.1);
        true
    });
    settings
        .custom
        .truncate(crate::theme::custom::MAX_CUSTOM_THEMES);
    if !preset::is_preset(&settings.active) && settings.custom_theme(&settings.active).is_none() {
        settings.active = CLASSIC.to_string();
    }
    settings
}

/// Read the saved settings; anything missing or corrupt falls back to the
/// default theme rather than failing startup.
pub fn load(prefs: &Prefs) -> ThemeSettings {
    let Some(json) = prefs.get::<String>(THEME_KEY) else {
        return ThemeSettings::default();
    };
    match parse_settings(&json) {
        Some(settings) => validated(settings),
        None => ThemeSettings::default(),
    }
}

/// Persist the settings. On failure the in-memory theme still applies for
/// this run; the caller shows the error.
pub fn save(prefs: &mut Prefs, settings: &ThemeSettings) -> Result<(), String> {
    let json = serde_json::to_string(settings).map_err(|err| err.to_string())?;
    prefs.set(THEME_KEY, &json).map_err(|err| err.to_string())
}
