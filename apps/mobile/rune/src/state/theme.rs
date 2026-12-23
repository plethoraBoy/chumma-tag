use super::*;
use crate::ui::{self, Palette};

impl State {
    /// The semantic palette every screen draws with.
    pub fn palette(&self, dark: bool) -> Palette {
        ui::palette_from_tokens(&self.theme.tokens(dark), dark)
    }

    /// Open the Theme Studio from Profile.
    pub fn open_theme_studio(&mut self) {
        self.theme.open_studio();
        self.screen = Screen::ThemeStudio;
        self.error = None;
        self.flash = None;
    }

    /// In-app back inside the studio: the editor returns to the gallery, the
    /// gallery returns to Profile. Returns true when it handled the gesture.
    pub fn theme_studio_back(&mut self) -> bool {
        if self.screen != Screen::ThemeStudio {
            return false;
        }
        if self.theme.studio.is_editing() {
            self.theme.close_editor();
        } else {
            self.screen = Screen::Main;
            self.tab = Tab::Profile;
        }
        true
    }
}
