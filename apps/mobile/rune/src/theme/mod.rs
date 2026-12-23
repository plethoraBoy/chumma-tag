//! The theme engine: definitions, presets, custom themes, validation,
//! persistence and the studio's selection state.
//!
//! Screens never choose colours themselves. They read a [`ThemeTokens`]
//! palette resolved from the active theme (or the live draft while the Theme
//! Studio is open), and `ui` turns that into the semantic `Palette` every
//! screen draws with.

pub mod color;
pub mod custom;
pub mod persist;
pub mod preset;
pub mod studio;
pub mod tokens;

#[cfg(test)]
mod tests;

pub use custom::CustomTheme;
pub use persist::{AppearanceMode, ThemeSettings};
pub use studio::{Status, StudioState, StudioView};
pub use tokens::{ThemeTokens, TokenGroup, TokenId};

use rune::prefs::Prefs;
use rune::Phase;
use uuid::Uuid;

use custom::MAX_CUSTOM_THEMES;
use preset::Preset;

/// The active theme plus everything the Theme Studio needs to change it.
pub struct ThemeRuntime {
    prefs: Prefs,
    pub settings: ThemeSettings,
    pub studio: StudioState,
}

impl Default for ThemeRuntime {
    fn default() -> Self {
        ThemeRuntime::load()
    }
}

impl ThemeRuntime {
    /// Open the app's preference store and restore the saved theme. In tests
    /// this is an in-memory store, exactly like the credential store, so a
    /// test run never reads or writes real settings.
    pub fn load() -> ThemeRuntime {
        #[cfg(test)]
        let prefs = Prefs::memory();
        #[cfg(not(test))]
        let prefs = Prefs::open(persist::PREFS_APP_ID);
        ThemeRuntime::with_prefs(prefs)
    }

    /// Restore from an explicit store (tests, or a future settings import).
    pub fn with_prefs(prefs: Prefs) -> ThemeRuntime {
        let settings = persist::load(&prefs);
        ThemeRuntime {
            prefs,
            settings,
            studio: StudioState::new(),
        }
    }

    /// Whether the dark palette applies right now.
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.settings.appearance.is_dark(system_dark)
    }

    /// The set palette of the active theme for an appearance.
    pub fn saved_tokens(&self, dark: bool) -> ThemeTokens {
        if let Some(preset) = preset::preset(&self.settings.active) {
            return if dark {
                preset.dark.clone()
            } else {
                preset.light.clone()
            };
        }
        if let Some(custom) = self.settings.custom_theme(&self.settings.active) {
            return custom.tokens(dark).clone();
        }
        ThemeTokens::fallback(dark)
    }

    /// The palette screens should draw with: the live draft while editing,
    /// the saved theme otherwise.
    pub fn tokens(&self, dark: bool) -> ThemeTokens {
        self.studio
            .live_tokens(dark)
            .unwrap_or_else(|| self.saved_tokens(dark))
    }

    pub fn active_name(&self) -> &str {
        self.settings.active_name()
    }

    /// Persist the current settings, reporting failure in the studio.
    fn persist(&mut self) {
        if let Err(err) = persist::save(&mut self.prefs, &self.settings) {
            self.studio.status = Some(Status::error(format!("Theme couldn't be saved: {err}")));
        }
    }

    pub fn set_appearance(&mut self, mode: AppearanceMode) {
        if self.settings.appearance == mode {
            return;
        }
        self.settings.appearance = mode;
        self.persist();
    }

    /// Select a preset or custom theme by id.
    pub fn select_theme(&mut self, id: &str) {
        if !preset::is_preset(id) && self.settings.custom_theme(id).is_none() {
            return;
        }
        self.settings.active = id.to_string();
        self.persist();
    }

    /// Open the studio's gallery page.
    pub fn open_studio(&mut self) {
        self.studio.open_gallery();
    }

    /// Create a new custom theme from the active theme (or Classic).
    /// `dark` is the appearance currently in effect.
    pub fn create_custom(&mut self, dark: bool) {
        if self.settings.custom.len() >= MAX_CUSTOM_THEMES {
            self.studio.status = Some(Status::error(format!(
                "You can keep {MAX_CUSTOM_THEMES} themes. Delete one to make another."
            )));
            return;
        }
        let base: &Preset = preset::preset(&self.settings.active)
            .or_else(|| {
                self.settings
                    .custom_theme(&self.settings.active)
                    .and_then(|custom| preset::preset(&custom.base))
            })
            .unwrap_or_else(preset::default_preset);
        let id = format!("custom-{}", Uuid::new_v4().simple());
        self.studio.start_new(id, base, dark);
        if let Some(draft) = &self.studio.draft {
            self.settings.active = draft.custom.id.clone();
        }
        self.sync_draft();
    }

    /// Open one of the saved custom themes for editing. It becomes the active
    /// theme so the whole app previews the edit.
    pub fn edit_custom(&mut self, id: &str, dark: bool) {
        let Some(custom) = self.settings.custom_theme(id).cloned() else {
            return;
        };
        self.settings.active = custom.id.clone();
        self.studio.start_edit(&custom, dark);
        self.persist();
    }

    /// Delete a saved custom theme. If it was active the app returns to
    /// Classic, never to a missing id.
    pub fn delete_custom(&mut self, id: &str) {
        self.settings.custom.retain(|theme| theme.id != id);
        if self.settings.active == id {
            self.settings.active = preset::CLASSIC.to_string();
        }
        if self
            .studio
            .draft
            .as_ref()
            .is_some_and(|draft| draft.custom.id == id)
        {
            self.studio.open_gallery();
        }
        self.studio.confirm_delete = None;
        self.persist();
    }

    /// Back to Classic + System while keeping people's own themes.
    pub fn restore_defaults(&mut self) {
        self.settings.appearance = AppearanceMode::System;
        self.settings.active = preset::CLASSIC.to_string();
        self.studio.confirm_restore = false;
        self.persist();
    }

    /// Copy the draft into the saved list and persist it. Called after every
    /// committed editor change, so edits are never held hostage by a Save
    /// button.
    pub fn sync_draft(&mut self) {
        let Some(draft) = &self.studio.draft else {
            return;
        };
        let custom = draft.custom.clone();
        match self.settings.custom_theme_mut(&custom.id) {
            Some(existing) => *existing = custom,
            None => {
                if self.settings.custom.len() < MAX_CUSTOM_THEMES {
                    self.settings.custom.push(custom);
                }
            }
        }
        self.persist();
    }

    /// Leave the editor without deleting anything already saved.
    pub fn close_editor(&mut self) {
        self.studio.open_gallery();
    }

    pub fn studio_select_token(&mut self, id: TokenId) {
        self.studio.select_token(id);
    }

    pub fn studio_set_variant(&mut self, dark: bool) {
        self.studio.set_variant(dark);
    }

    /// Drag on the saturation/value square. `x`/`y` are in the element's own
    /// points, `w`/`h` its laid-out size.
    pub fn studio_sv_drag(&mut self, phase: Phase, x: f32, y: f32, w: f32, h: f32) {
        if !self.studio.is_editing() {
            return;
        }
        if phase == Phase::Down {
            self.studio.push_undo();
        }
        if matches!(phase, Phase::Down | Phase::Move) && w > 0.0 && h > 0.0 {
            let hsv = color::Hsv {
                h: self.studio.hsv.h,
                s: (x / w).clamp(0.0, 1.0),
                v: (1.0 - y / h).clamp(0.0, 1.0),
            };
            self.studio.apply_hsv(hsv);
        }
        if phase == Phase::Up {
            self.sync_draft();
        }
    }

    /// Drag on the hue strip.
    pub fn studio_hue_drag(&mut self, phase: Phase, x: f32, w: f32) {
        if !self.studio.is_editing() {
            return;
        }
        if phase == Phase::Down {
            self.studio.push_undo();
        }
        if matches!(phase, Phase::Down | Phase::Move) && w > 0.0 {
            let hsv = color::Hsv {
                h: (x / w).clamp(0.0, 0.999) * 360.0,
                s: self.studio.hsv.s,
                v: self.studio.hsv.v,
            };
            self.studio.apply_hsv(hsv);
        }
        if phase == Phase::Up {
            self.sync_draft();
        }
    }

    pub fn studio_hex_submit(&mut self) {
        if self.studio.commit_hex() {
            self.sync_draft();
        }
    }

    pub fn studio_name_submit(&mut self) {
        if self.studio.commit_name() {
            self.sync_draft();
        }
    }

    pub fn studio_undo(&mut self) {
        if self.studio.undo() {
            self.sync_draft();
        }
    }

    pub fn studio_reset(&mut self) {
        self.studio.reset_variant();
        self.sync_draft();
    }
}
