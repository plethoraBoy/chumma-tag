//! The complete set of authored theme tokens and their metadata.
//!
//! Every visual colour in the app resolves from these seventeen tokens.
//! Semantic colours (the readable ink on a fill, soft tints, shadows) are
//! derived from them in [`crate::ui`] rather than stored, so a theme can never
//! define a fill and a foreground that disagree.

use serde::{Deserialize, Serialize};

use crate::theme::color::{normalize_hex, parse_hex};

/// One authored colour of a theme.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TokenId {
    Bg,
    Surface,
    SurfaceAlt,
    Input,
    Text,
    Muted,
    Faint,
    Border,
    Brand,
    Icon,
    NavBg,
    NavActive,
    NavInactive,
    Success,
    Warning,
    Danger,
    Info,
}

/// Groups used by the Theme Studio editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenGroup {
    Surfaces,
    Text,
    Lines,
    Navigation,
    Status,
}

impl TokenGroup {
    pub const ALL: [TokenGroup; 5] = [
        TokenGroup::Surfaces,
        TokenGroup::Text,
        TokenGroup::Lines,
        TokenGroup::Navigation,
        TokenGroup::Status,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TokenGroup::Surfaces => "Backgrounds",
            TokenGroup::Text => "Text",
            TokenGroup::Lines => "Lines, accent and icons",
            TokenGroup::Navigation => "Navigation",
            TokenGroup::Status => "Status",
        }
    }
}

impl TokenId {
    /// Every token, in editor order.
    pub const ALL: [TokenId; 17] = [
        TokenId::Bg,
        TokenId::Surface,
        TokenId::SurfaceAlt,
        TokenId::Input,
        TokenId::Text,
        TokenId::Muted,
        TokenId::Faint,
        TokenId::Border,
        TokenId::Brand,
        TokenId::Icon,
        TokenId::NavBg,
        TokenId::NavActive,
        TokenId::NavInactive,
        TokenId::Success,
        TokenId::Warning,
        TokenId::Danger,
        TokenId::Info,
    ];

    pub fn key(self) -> &'static str {
        match self {
            TokenId::Bg => "bg",
            TokenId::Surface => "surface",
            TokenId::SurfaceAlt => "surface-alt",
            TokenId::Input => "input",
            TokenId::Text => "text",
            TokenId::Muted => "muted",
            TokenId::Faint => "faint",
            TokenId::Border => "border",
            TokenId::Brand => "brand",
            TokenId::Icon => "icon",
            TokenId::NavBg => "nav-bg",
            TokenId::NavActive => "nav-active",
            TokenId::NavInactive => "nav-inactive",
            TokenId::Success => "success",
            TokenId::Warning => "warning",
            TokenId::Danger => "danger",
            TokenId::Info => "info",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TokenId::Bg => "App background",
            TokenId::Surface => "Cards and sheets",
            TokenId::SurfaceAlt => "Raised surfaces",
            TokenId::Input => "Text fields",
            TokenId::Text => "Primary text",
            TokenId::Muted => "Secondary text",
            TokenId::Faint => "Muted text",
            TokenId::Border => "Borders and dividers",
            TokenId::Brand => "Accent and selected",
            TokenId::Icon => "Icons",
            TokenId::NavBg => "Navigation bar",
            TokenId::NavActive => "Active tab",
            TokenId::NavInactive => "Inactive tab",
            TokenId::Success => "Success",
            TokenId::Warning => "Warning",
            TokenId::Danger => "Danger",
            TokenId::Info => "Information",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            TokenId::Bg => "Behind every screen.",
            TokenId::Surface => "Cards, groups and the tab dock.",
            TokenId::SurfaceAlt => "Chips, quiet buttons and inset rows.",
            TokenId::Input => "Text fields and code boxes.",
            TokenId::Text => "Headings and reading copy.",
            TokenId::Muted => "Captions and supporting lines.",
            TokenId::Faint => "Metadata and micro labels.",
            TokenId::Border => "Hairlines around cards and fields.",
            TokenId::Brand => "Primary buttons, chips, active tabs.",
            TokenId::Icon => "Tab, back and action glyphs.",
            TokenId::NavBg => "The floating bottom dock.",
            TokenId::NavActive => "The selected tab's pill.",
            TokenId::NavInactive => "Unselected tab glyphs and labels.",
            TokenId::Success => "Presence, approval and counts.",
            TokenId::Warning => "Attention that is not danger.",
            TokenId::Danger => "Destructive actions and errors.",
            TokenId::Info => "Neutral notices and status.",
        }
    }

    pub fn group(self) -> TokenGroup {
        match self {
            TokenId::Bg | TokenId::Surface | TokenId::SurfaceAlt | TokenId::Input => {
                TokenGroup::Surfaces
            }
            TokenId::Text | TokenId::Muted | TokenId::Faint => TokenGroup::Text,
            TokenId::Border | TokenId::Brand | TokenId::Icon => TokenGroup::Lines,
            TokenId::NavBg | TokenId::NavActive | TokenId::NavInactive => TokenGroup::Navigation,
            TokenId::Success | TokenId::Warning | TokenId::Danger | TokenId::Info => {
                TokenGroup::Status
            }
        }
    }

    pub fn get(self, tokens: &ThemeTokens) -> &str {
        match self {
            TokenId::Bg => &tokens.bg,
            TokenId::Surface => &tokens.surface,
            TokenId::SurfaceAlt => &tokens.surface_alt,
            TokenId::Input => &tokens.input,
            TokenId::Text => &tokens.text,
            TokenId::Muted => &tokens.muted,
            TokenId::Faint => &tokens.faint,
            TokenId::Border => &tokens.border,
            TokenId::Brand => &tokens.brand,
            TokenId::Icon => &tokens.icon,
            TokenId::NavBg => &tokens.nav_bg,
            TokenId::NavActive => &tokens.nav_active,
            TokenId::NavInactive => &tokens.nav_inactive,
            TokenId::Success => &tokens.success,
            TokenId::Warning => &tokens.warning,
            TokenId::Danger => &tokens.danger,
            TokenId::Info => &tokens.info,
        }
    }

    fn get_mut(self, tokens: &mut ThemeTokens) -> &mut String {
        match self {
            TokenId::Bg => &mut tokens.bg,
            TokenId::Surface => &mut tokens.surface,
            TokenId::SurfaceAlt => &mut tokens.surface_alt,
            TokenId::Input => &mut tokens.input,
            TokenId::Text => &mut tokens.text,
            TokenId::Muted => &mut tokens.muted,
            TokenId::Faint => &mut tokens.faint,
            TokenId::Border => &mut tokens.border,
            TokenId::Brand => &mut tokens.brand,
            TokenId::Icon => &mut tokens.icon,
            TokenId::NavBg => &mut tokens.nav_bg,
            TokenId::NavActive => &mut tokens.nav_active,
            TokenId::NavInactive => &mut tokens.nav_inactive,
            TokenId::Success => &mut tokens.success,
            TokenId::Warning => &mut tokens.warning,
            TokenId::Danger => &mut tokens.danger,
            TokenId::Info => &mut tokens.info,
        }
    }
}

/// A full theme palette as authored by a preset or a person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeTokens {
    pub bg: String,
    pub surface: String,
    pub surface_alt: String,
    pub input: String,
    pub text: String,
    pub muted: String,
    pub faint: String,
    pub border: String,
    pub brand: String,
    pub icon: String,
    pub nav_bg: String,
    pub nav_active: String,
    pub nav_inactive: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
    pub info: String,
}

impl Default for ThemeTokens {
    fn default() -> Self {
        ThemeTokens::fallback(true)
    }
}

impl ThemeTokens {
    /// The shipped Classic palette for an appearance. It is both the default
    /// theme and the safe fallback for any missing or corrupt value.
    pub fn fallback(dark: bool) -> ThemeTokens {
        if dark {
            ThemeTokens {
                bg: "#08080A".into(),
                surface: "#19191C".into(),
                surface_alt: "#232327".into(),
                input: "#141417".into(),
                text: "#F5F5F7".into(),
                muted: "#98989F".into(),
                faint: "#8A8A92".into(),
                border: "#2E2E33".into(),
                brand: "#F5F5F7".into(),
                icon: "#F5F5F7".into(),
                nav_bg: "#19191C".into(),
                nav_active: "#F5F5F7".into(),
                nav_inactive: "#98989F".into(),
                success: "#30D158".into(),
                warning: "#E9CA82".into(),
                danger: "#FF6961".into(),
                info: "#64D2FF".into(),
            }
        } else {
            ThemeTokens {
                bg: "#F3F3F5".into(),
                surface: "#FFFFFF".into(),
                surface_alt: "#EBEBEF".into(),
                input: "#F1F1F4".into(),
                text: "#0A0A0C".into(),
                muted: "#6E6E76".into(),
                faint: "#6B6B74".into(),
                border: "#E3E3E8".into(),
                brand: "#0A0A0C".into(),
                icon: "#0A0A0C".into(),
                nav_bg: "#FFFFFF".into(),
                nav_active: "#0A0A0C".into(),
                nav_inactive: "#6E6E76".into(),
                success: "#12A150".into(),
                warning: "#A16207".into(),
                danger: "#D93A31".into(),
                info: "#0B7BC2".into(),
            }
        }
    }

    /// The token's colour, or `None` when it is not a valid HEX string.
    pub fn color(&self, id: TokenId) -> Option<rune::Color> {
        parse_hex(id.get(self))
    }

    /// Replace one token, returning false (and changing nothing) when the
    /// value is not a six-digit HEX colour.
    pub fn set_hex(&mut self, id: TokenId, value: &str) -> bool {
        let Some(normalized) = normalize_hex(value) else {
            return false;
        };
        *id.get_mut(self) = normalized;
        true
    }

    /// Tokens whose value is not a valid six-digit HEX colour.
    pub fn invalid_fields(&self) -> Vec<TokenId> {
        TokenId::ALL
            .into_iter()
            .filter(|id| parse_hex(id.get(self)).is_none())
            .collect()
    }

    pub fn is_complete(&self) -> bool {
        self.invalid_fields().is_empty()
    }

    /// A copy where every missing or malformed token is replaced by
    /// `fallback`'s value, so an old or corrupted payload still renders.
    pub fn sanitized(&self, fallback: &ThemeTokens) -> ThemeTokens {
        let mut out = self.clone();
        for id in TokenId::ALL {
            if parse_hex(id.get(&out)).is_none() {
                let value = id.get(fallback).to_string();
                *id.get_mut(&mut out) = value;
            }
        }
        out
    }
}
