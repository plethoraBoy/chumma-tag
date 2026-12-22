use super::chats::chats;
use super::discover::discover;
use super::matches::matches;
use super::profile::profile;
use super::*;

// ---------------------------------------------------------------------------
// Main shell
// ---------------------------------------------------------------------------

pub(super) fn main_tabs(state: &State, p: &Palette) -> El {
    let content = match state.tab {
        Tab::Discover => ui::fade_in(discover(state, p)),
        Tab::Matches => ui::fade_in(matches(state, p)),
        Tab::Chats => ui::fade_in(chats(state, p)),
        Tab::Profile => ui::fade_in(profile(state, p)),
    };
    col()
        .w_full()
        .h_full()
        .child(content)
        .child(tab_bar(state, p))
}

fn unread_total(state: &State) -> i64 {
    state
        .conversations
        .iter()
        .map(|conversation| conversation.unread_count)
        .sum()
}

/// Icon with an optional green count badge pinned to its corner.
fn tab_icon(glyph: &'static rune::Icon, active: bool, badge: Option<i64>, p: &Palette) -> El {
    let mut stack = el().w(32.0).h(24.0).child(
        el().absolute(2.0, 2.0)
            .w(22.0)
            .h(22.0)
            .center()
            .child(icon(glyph, 20.0).color(if active { p.on_brand } else { p.muted })),
    );
    if let Some(count) = badge.filter(|count| *count > 0) {
        stack = stack.child(el().absolute(17.0, 0.0).child(ui::badge(count, p)));
    }
    stack
}

/// Floating bottom dock: four labeled targets, the active one a white pill.
fn tab_bar(state: &State, p: &Palette) -> El {
    let mut dock = row()
        .w_full()
        .h(72.0)
        .padding(7.0)
        .gap(4.0)
        .center_y()
        .radius(999.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .shadow(24.0, 12.0, p.shadow)
        .continuous_corners();
    for tab in [Tab::Discover, Tab::Matches, Tab::Chats, Tab::Profile] {
        let active = state.tab == tab;
        let glyph = match tab {
            Tab::Discover => &ui::ICON_DISCOVER,
            Tab::Matches => &ui::ICON_MATCHES,
            Tab::Chats => &ui::ICON_CHATS,
            Tab::Profile => &ui::ICON_PROFILE,
        };
        let badge = match tab {
            Tab::Matches => Some(state.matches.len() as i64),
            Tab::Chats => Some(unread_total(state)),
            _ => None,
        };
        let inner = if active {
            row()
                .h(58.0)
                .px(12.0)
                .gap(8.0)
                .center()
                .radius(999.0)
                .fill(p.brand)
                .motion(Spring::SNAPPY)
                .child(tab_icon(glyph, true, badge, p))
                .child(text(tab.label()).font(ui::NAV).color(p.on_brand))
        } else {
            col()
                .h(58.0)
                .gap(4.0)
                .center()
                .child(tab_icon(glyph, false, badge, p))
                .child(text(tab.label()).font(ui::NAV).color(p.faint))
        };
        dock = dock.child(
            el().grow(1.0).center().child(
                ui::pressable(
                    inner
                        .key(format!("tab-{tab:?}"))
                        .role("button")
                        .label(tab.label()),
                )
                .a11y_selected(active)
                .on_press(move |s: &mut State| s.switch_tab(tab)),
            ),
        );
    }
    col().w_full().px(18.0).pt(8.0).pb(10.0).child(dock)
}
