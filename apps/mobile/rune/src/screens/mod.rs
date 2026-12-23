//! Every screen of the app, rendered from [`State`].

use rune::{
    col, el, icon, row, text, Color, Cx, Drag, El, FileDialogOptions, LoopSpec, Phase, ScrollSpec,
    Spring, SurfaceFit, TextEdit, Tx,
};
use serde_json::json;
use uuid::Uuid;

use chrono::Utc;

use crate::api::PendingCall;
use crate::state::{Action, Screen, State, Tab, SWIPE_COMMIT_POINTS};
use crate::ui::{self, Palette};

pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    let dark = state.theme.is_dark(cx.system_dark());
    let p = state.palette(dark);
    let [top, right, bottom, left] = cx.safe_area();
    let keyboard = cx.keyboard_inset();
    let content = if state.locked {
        lock_screen(state, &p)
    } else {
        match state.screen {
            Screen::Phone => phone(state, &p),
            Screen::Otp => otp(state, &p),
            Screen::Checking => checking(state, &p),
            Screen::Birthdate => birthdate(state, &p),
            Screen::ProfileSetup => profile_setup(state, &p),
            Screen::Interests => interests(state, &p),
            Screen::Preferences => preferences(state, &p),
            Screen::Emergency => emergency(state, &p),
            Screen::SecurityCenter => security_center(state, &p),
            Screen::Report => report(state, &p),
            Screen::ThemeStudio => theme_studio(state, &p),
            Screen::Main => match state.open_conversation {
                Some(_) => chat_thread(state, &p),
                None => main_tabs(state, &p),
            },
        }
    };
    col()
        .key("app-root")
        .w_full()
        .h_full()
        .pt(top)
        .pr(right)
        .pb(bottom.max(keyboard))
        .pl(left)
        .fill(p.bg)
        .child(content)
}

// ---------------------------------------------------------------------------
// Shared bits
// ---------------------------------------------------------------------------

fn lock_screen(state: &State, p: &Palette) -> El {
    let mut card = ui::feature_card("lock", p)
        .child(ui::title("Enter passcode", p))
        .child(ui::caption("ChummaTag is locked. Enter your passcode to continue.", p).w_full())
        .child(
            ui::field(
                &state.passcode_input,
                "passcode-input",
                "Passcode",
                "Enter passcode",
                p,
            )
            .on_edit(|s: &mut State| &mut s.passcode_input)
            .secure(),
        );
    if let Some(err) = &state.lock_error {
        card = card.child(ui::banner(err, true, p));
    }
    card = card.child(
        ui::primary_button("Unlock", "unlock", p).on_press(|s: &mut State| {
            s.unlock_with_passcode();
        }),
    );
    ui::scroll_column("lock-screen")
        .px(18.0)
        .pt(40.0)
        .pb(24.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .center()
                .gap(14.0)
                .child(ui::brand_mark(64.0, p))
                .child(text("ChummaTag").font(ui::WORDMARK).color(p.text)),
        )
        .child(card)
}

fn notices(state: &State, p: &Palette) -> Option<El> {
    if let Some(error) = &state.error {
        Some(ui::banner(error, true, p))
    } else {
        state
            .flash
            .as_ref()
            .map(|flash| ui::banner(flash, false, p))
    }
}

fn server_field(state: &State, p: &Palette) -> El {
    ui::field(
        &state.base_url,
        "base-url",
        "API server",
        "http://127.0.0.1:18080",
        p,
    )
    .h(48.0)
    .on_edit(|s: &mut State| &mut s.base_url)
}

/// Onboarding has four steps: birthday, profile, interests, preferences.
const ONBOARDING_STEPS: usize = 4;

/// Onboarding shell: brand row, step progress, a two-line hero and the form.
fn auth_shell(p: &Palette, step: usize, line: &str, accent: &str, sub: &str, content: El) -> El {
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(16.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(ui::brand_row(p)),
        )
        .child(
            ui::scroll_column("auth-scroll")
                .gap(18.0)
                .pb(12.0)
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(ui::step_progress(step, ONBOARDING_STEPS, p))
                        .child(text(line).font(ui::DISPLAY).color(p.text).wrap().w_full())
                        .child(
                            text(accent)
                                .font(ui::DISPLAY)
                                .color(p.brand)
                                .wrap()
                                .w_full(),
                        )
                        .child(ui::caption(sub, p).w_full().pt(2.0)),
                )
                .child(content),
        )
}

fn platform_name() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "desktop"
    }
}

mod auth;
mod chats;
mod discover;
mod matches;
mod profile;
mod report;
mod safety;
mod security;
mod shell;
mod theme_studio;

// Screen entry points and shared helpers, visible across the screens tree.
use auth::*;
use chats::*;
use report::*;
use safety::*;
use security::*;
use shell::*;
use theme_studio::*;
