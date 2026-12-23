//! Editable Theme Studio state: the draft, undo history and picker.
//!
//! All of this is plain data mutated by the screen; the runtime rebuilds the
//! view after every handler, which is what makes the preview live.

use rune::TextEdit;

use crate::theme::color::{parse_hex, to_hex, Hsv};
use crate::theme::custom::{clean_name, CustomTheme, Snapshot, ThemeDraft};
use crate::theme::preset::Preset;
use crate::theme::tokens::{ThemeTokens, TokenId};

/// How many undo steps the editor keeps.
pub const UNDO_DEPTH: usize = 24;

/// A short message shown under the editor controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub error: bool,
    pub message: String,
}

impl Status {
    pub fn ok(message: impl Into<String>) -> Status {
        Status {
            error: false,
            message: message.into(),
        }
    }

    pub fn error(message: impl Into<String>) -> Status {
        Status {
            error: true,
            message: message.into(),
        }
    }
}

/// Which page of the studio is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StudioView {
    #[default]
    Gallery,
    Editor,
}

/// Everything the Theme Studio screen reads and writes.
pub struct StudioState {
    pub view: StudioView,
    pub draft: Option<ThemeDraft>,
    /// Which appearance of the draft is being edited.
    pub variant_dark: bool,
    pub selected: TokenId,
    pub hsv: Hsv,
    pub undo: Vec<Snapshot>,
    pub hex: TextEdit,
    pub name: TextEdit,
    /// A working field inside the live preview, so it previews real typing.
    pub preview_text: TextEdit,
    pub status: Option<Status>,
    /// Custom theme id waiting for a second tap.
    pub confirm_delete: Option<String>,
    pub confirm_restore: bool,
}

impl Default for StudioState {
    fn default() -> Self {
        StudioState::new()
    }
}

impl StudioState {
    pub fn new() -> StudioState {
        StudioState {
            view: StudioView::Gallery,
            draft: None,
            variant_dark: true,
            selected: TokenId::Brand,
            hsv: Hsv {
                h: 0.0,
                s: 0.0,
                v: 1.0,
            },
            undo: Vec::new(),
            hex: TextEdit::new("#FFFFFF"),
            name: TextEdit::new(""),
            preview_text: TextEdit::new("Message preview"),
            status: None,
            confirm_delete: None,
            confirm_restore: false,
        }
    }

    pub fn is_editing(&self) -> bool {
        self.view == StudioView::Editor && self.draft.is_some()
    }

    pub fn draft(&self) -> Option<&ThemeDraft> {
        self.draft.as_ref()
    }

    pub fn open_gallery(&mut self) {
        self.view = StudioView::Gallery;
        self.draft = None;
        self.undo.clear();
        self.status = None;
        self.confirm_delete = None;
        self.confirm_restore = false;
    }

    /// Begin a brand-new custom theme copied from `base`.
    pub fn start_new(&mut self, id: String, base: &Preset, variant_dark: bool) {
        let draft = ThemeDraft::create(id, base);
        self.begin(draft, variant_dark);
        self.status = Some(Status::ok("New theme. Every change is saved as you go."));
    }

    /// Begin editing a saved theme.
    pub fn start_edit(&mut self, custom: &CustomTheme, variant_dark: bool) {
        let draft = ThemeDraft::edit(custom);
        self.begin(draft, variant_dark);
        self.status = None;
    }

    fn begin(&mut self, draft: ThemeDraft, variant_dark: bool) {
        self.view = StudioView::Editor;
        self.variant_dark = variant_dark;
        self.selected = TokenId::Brand;
        self.undo.clear();
        self.name = TextEdit::new(draft.custom.name.clone());
        self.draft = Some(draft);
        self.sync_fields();
    }

    /// The draft's tokens for an appearance, with the hex field's valid text
    /// applied on top so typing previews before it is committed.
    pub fn live_tokens(&self, dark: bool) -> Option<ThemeTokens> {
        let draft = self.draft.as_ref()?;
        let mut tokens = draft.tokens(dark).clone();
        if dark == self.variant_dark {
            if let Some(color) = parse_hex(&self.hex.text) {
                tokens.set_hex(self.selected, &to_hex(color));
            }
        }
        Some(tokens)
    }

    /// Refresh the hex field and picker from the selected token.
    pub fn sync_fields(&mut self) {
        let selected = self.selected;
        let Some(color) = self
            .draft
            .as_ref()
            .and_then(|draft| draft.tokens(self.variant_dark).color(selected))
        else {
            return;
        };
        self.hex.replace_text(to_hex(color));
        self.hsv = Hsv::from_color(color);
    }

    pub fn select_token(&mut self, id: TokenId) {
        self.selected = id;
        self.sync_fields();
        self.status = None;
    }

    pub fn set_variant(&mut self, dark: bool) {
        self.variant_dark = dark;
        self.sync_fields();
    }

    /// Record the current draft so the next change can be undone.
    pub fn push_undo(&mut self) {
        if let Some(draft) = &self.draft {
            self.undo.push(draft.snapshot());
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
        }
    }

    /// Undo the last change. Returns false when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop() else {
            return false;
        };
        if let Some(draft) = &mut self.draft {
            draft.restore(snapshot);
        }
        self.sync_fields();
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Reset the appearance being edited to where it started.
    pub fn reset_variant(&mut self) {
        self.push_undo();
        if let Some(draft) = &mut self.draft {
            draft.reset_variant(self.variant_dark);
        }
        self.sync_fields();
        self.status = Some(Status::ok("This appearance is back to how it started."));
    }

    /// Apply a colour from the saturation/value square or hue strip.
    pub fn apply_hsv(&mut self, hsv: Hsv) {
        let hex = to_hex(hsv.to_color());
        let dark = self.variant_dark;
        let selected = self.selected;
        let applied = self
            .draft
            .as_mut()
            .is_some_and(|draft| draft.set_token(dark, selected, &hex));
        if applied {
            self.hsv = hsv;
            self.hex.replace_text(hex);
        }
    }

    /// Apply a HEX value typed in the field. Returns false (and keeps the
    /// current colour) for an invalid value.
    pub fn commit_hex(&mut self) -> bool {
        let raw = self.hex.text.clone();
        let Some(color) = parse_hex(&raw) else {
            self.status = Some(Status::error("Use a six-digit HEX colour, like #1A2B3C."));
            return false;
        };
        let hex = to_hex(color);
        self.push_undo();
        let dark = self.variant_dark;
        let selected = self.selected;
        let applied = self
            .draft
            .as_mut()
            .is_some_and(|draft| draft.set_token(dark, selected, &hex));
        if applied {
            self.hex.replace_text(hex);
            self.hsv = Hsv::from_color(color);
            self.status = Some(Status::ok("Colour applied."));
        }
        applied
    }

    /// Rename the draft from the name field. Returns false for an empty name.
    pub fn commit_name(&mut self) -> bool {
        match clean_name(&self.name.text) {
            Some(name) => {
                if let Some(draft) = &mut self.draft {
                    draft.custom.name = name.clone();
                }
                self.name.replace_text(name);
                self.status = Some(Status::ok("Theme renamed."));
                true
            }
            None => {
                self.status = Some(Status::error("Give the theme a name first."));
                false
            }
        }
    }
}
