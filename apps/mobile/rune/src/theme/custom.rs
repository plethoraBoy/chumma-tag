//! People's own themes: the saved model and the editable draft.
//!
//! A custom theme keeps both appearances, so the same theme follows the
//! device between light and dark. The draft is what the editor mutates; it is
//! copied into the saved list on every committed change and never touches a
//! preset.

use serde::{Deserialize, Serialize};

use crate::theme::preset::Preset;
use crate::theme::tokens::{ThemeTokens, TokenId};

/// Longest accepted theme name (characters, trimmed).
pub const MAX_NAME_CHARS: usize = 24;
/// How many custom themes are kept; beyond this the oldest is refused.
pub const MAX_CUSTOM_THEMES: usize = 20;

/// A saved user theme.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    /// Preset id this theme was created from, for Reset.
    pub base: String,
    pub light: ThemeTokens,
    pub dark: ThemeTokens,
}

impl CustomTheme {
    pub fn new(id: String, name: String, base: &Preset) -> CustomTheme {
        CustomTheme {
            id,
            name: clean_name(&name).unwrap_or_else(|| "My theme".to_string()),
            base: base.id.to_string(),
            light: base.light.clone(),
            dark: base.dark.clone(),
        }
    }

    pub fn tokens(&self, dark: bool) -> &ThemeTokens {
        if dark {
            &self.dark
        } else {
            &self.light
        }
    }
}

/// Trim and bound a user-entered theme name; empty names are rejected.
pub fn clean_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_NAME_CHARS).collect())
}

/// One undo step: everything the editor can change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub name: String,
    pub light: ThemeTokens,
    pub dark: ThemeTokens,
}

/// An editable copy of a custom theme.
#[derive(Clone, Debug)]
pub struct ThemeDraft {
    pub custom: CustomTheme,
    /// The state Reset returns to.
    pub origin: Snapshot,
}

impl ThemeDraft {
    pub fn create(id: String, base: &Preset) -> ThemeDraft {
        let custom = CustomTheme::new(id, format!("{} copy", base.name), base);
        let origin = Snapshot {
            name: custom.name.clone(),
            light: custom.light.clone(),
            dark: custom.dark.clone(),
        };
        ThemeDraft { custom, origin }
    }

    pub fn edit(custom: &CustomTheme) -> ThemeDraft {
        ThemeDraft {
            custom: custom.clone(),
            origin: Snapshot {
                name: custom.name.clone(),
                light: custom.light.clone(),
                dark: custom.dark.clone(),
            },
        }
    }

    pub fn tokens(&self, dark: bool) -> &ThemeTokens {
        self.custom.tokens(dark)
    }

    pub fn tokens_mut(&mut self, dark: bool) -> &mut ThemeTokens {
        if dark {
            &mut self.custom.dark
        } else {
            &mut self.custom.light
        }
    }

    pub fn set_token(&mut self, dark: bool, id: TokenId, hex: &str) -> bool {
        self.tokens_mut(dark).set_hex(id, hex)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            name: self.custom.name.clone(),
            light: self.custom.light.clone(),
            dark: self.custom.dark.clone(),
        }
    }

    pub fn restore(&mut self, snapshot: Snapshot) {
        self.custom.name = snapshot.name;
        self.custom.light = snapshot.light;
        self.custom.dark = snapshot.dark;
    }

    /// Put the edited variant back to where it started.
    pub fn reset_variant(&mut self, dark: bool) {
        if dark {
            self.custom.dark = self.origin.dark.clone();
        } else {
            self.custom.light = self.origin.light.clone();
        }
    }

    /// Put the whole draft back to where it started.
    pub fn reset_all(&mut self) {
        self.restore(self.origin.clone());
    }
}
