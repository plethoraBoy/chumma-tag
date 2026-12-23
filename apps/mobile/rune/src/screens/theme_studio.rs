//! Theme Studio: choose a theme, then tune every token with a live preview.
//!
//! The screen owns no state. It renders [`StudioState`] and forwards gestures
//! to the `studio_*` handlers on `State`, which commit changes to the draft and
//! persist them as they happen.

use super::*;

use crate::theme::color::{best_ink, contrast_ratio, parse_hex, Hsv, READABLE};
use crate::theme::persist::AppearanceMode;
use crate::theme::preset;
use crate::theme::studio::StudioView;
use crate::theme::{ThemeTokens, TokenGroup, TokenId};

// Sizes of the colour picker. They are fixed so the knob can be placed from
// the HSV values without a layout read; the drag callback still reports the
// real laid-out size.
const SV_WIDTH: f32 = 240.0;
const SV_HEIGHT: f32 = 150.0;
const SV_COLUMNS: usize = 12;
const SV_ROWS: usize = 8;
const HUE_HEIGHT: f32 = 26.0;
const HUE_SEGMENTS: usize = 24;

pub(super) fn theme_studio(state: &State, p: &Palette) -> El {
    if state.theme.studio.view == StudioView::Editor && state.theme.studio.draft().is_some() {
        editor(state, p)
    } else {
        gallery(state, p)
    }
}

fn header(title: &str, p: &Palette) -> El {
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            ui::icon_button(&ui::ICON_BACK, 40.0, "theme-back", "Back", false, p).on_press(
                |s: &mut State| {
                    s.theme_studio_back();
                },
            ),
        )
        .child(ui::title(title, p))
}

/// Two overlapping dots: the light and the dark appearance of a theme.
fn swatch_pair(light: &ThemeTokens, dark: &ThemeTokens, p: &Palette) -> El {
    let dot = |hex: &str| {
        let color = parse_hex(hex).unwrap_or(p.border);
        el().w(22.0)
            .h(22.0)
            .radius(999.0)
            .fill(color)
            .border(1.0, p.border)
    };
    row()
        .w(34.0)
        .child(dot(&light.bg))
        .child(dot(&dark.bg).offset(-10.0, 0.0))
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

fn gallery(state: &State, p: &Palette) -> El {
    let settings = &state.theme.settings;
    let studio = &state.theme.studio;
    let dark = p.dark;

    let mut column = ui::scroll_column("theme-studio-gallery")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(16.0)
        .child(header("Theme Studio", p))
        .child(
            ui::caption(
                "Pick an appearance and a theme, or make one of your own. Changes apply immediately.",
                p,
            )
            .w_full(),
        );

    if let Some(status) = &studio.status {
        column = column.child(ui::banner(&status.message, status.error, p));
    }

    // Appearance.
    column = column.child(ui::section_label("Appearance", p));
    let mut modes = row().w_full().gap(8.0).px(14.0).py(14.0);
    for mode in AppearanceMode::ALL {
        let active = settings.appearance == mode;
        modes = modes.child(
            ui::chip(mode.label(), active, p)
                .key(format!("theme-mode-{}", mode.key()))
                .grow(1.0)
                .role("button")
                .label(format!("{} appearance", mode.label()))
                .a11y_selected(active)
                .on_press(move |s: &mut State| s.theme.set_appearance(mode)),
        );
    }
    column = column.child(
        ui::group("theme-appearance", p)
            .child(modes)
            .child(ui::row_divider(p))
            .child(
                ui::caption("System follows your device. Light and Dark pin one.", p)
                    .w_full()
                    .px(14.0)
                    .pb(12.0),
            ),
    );

    // Ready-made themes.
    column = column.child(ui::section_label("Ready-made", p));
    let mut presets = ui::group("theme-presets", p);
    for (index, preset) in preset::presets().iter().enumerate() {
        if index > 0 {
            presets = presets.child(ui::row_divider(p));
        }
        let id = preset.id;
        let selected = settings.active == preset.id;
        presets = presets.child(
            ui::setting_row(
                &format!("theme-preset-{id}"),
                preset.name,
                Some(if selected { "Selected" } else { preset.tagline }),
                Some(swatch_pair(&preset.light, &preset.dark, p)),
                p,
            )
            .a11y_selected(selected)
            .on_press(move |s: &mut State| s.theme.select_theme(id)),
        );
    }
    column = column.child(presets);

    // People's own themes.
    column = column.child(ui::section_label("Your themes", p));
    if settings.custom.is_empty() {
        column = column.child(ui::empty_state(
            "No themes of your own yet",
            "Create one from any ready-made theme and make it yours.",
            p,
        ));
    } else {
        for custom in &settings.custom {
            let id = custom.id.clone();
            let edit_id = id.clone();
            let delete_id = id.clone();
            let selected = settings.active == id;
            let confirming = studio.confirm_delete.as_deref() == Some(id.as_str());
            let mut actions = row().gap(6.0);
            actions = actions.child(
                ui::small_button("Edit", &format!("theme-edit-{id}"), p)
                    .on_press(move |s: &mut State| s.theme.edit_custom(&edit_id, dark)),
            );
            actions = actions.child(if confirming {
                ui::small_danger("Confirm delete", &format!("theme-delete-{id}"), p)
                    .on_press(move |s: &mut State| s.theme.delete_custom(&delete_id))
            } else {
                ui::small_button("Delete", &format!("theme-delete-{id}"), p).on_press(
                    move |s: &mut State| {
                        s.theme.studio.confirm_delete = Some(delete_id.clone());
                    },
                )
            });
            column = column.child(
                ui::group(&format!("theme-custom-{id}"), p)
                    .child(
                        ui::setting_row(
                            &format!("theme-custom-row-{id}"),
                            &custom.name,
                            Some(if selected { "Selected" } else { "Custom theme" }),
                            Some(swatch_pair(&custom.light, &custom.dark, p)),
                            p,
                        )
                        .a11y_selected(selected)
                        .on_press({
                            let id = id.clone();
                            move |s: &mut State| s.theme.select_theme(&id)
                        }),
                    )
                    .child(row().w_full().px(18.0).pb(12.0).child(actions)),
            );
        }
    }

    // Create, restore.
    column = column.child(
        ui::primary_button("Create a theme", "theme-create", p)
            .on_press(move |s: &mut State| s.theme.create_custom(dark)),
    );
    if studio.confirm_restore {
        column = column.child(
            ui::card("theme-restore-confirm", p)
                .child(ui::body("Go back to Classic and follow the system?", p).w_full())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            ui::secondary_button("Cancel", "theme-restore-cancel", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.theme.studio.confirm_restore = false),
                        )
                        .child(
                            ui::danger_button("Restore", "theme-restore-confirm", p)
                                .grow(1.0)
                                .on_press(|s: &mut State| s.theme.restore_defaults()),
                        ),
                ),
        );
    } else {
        column = column.child(
            ui::secondary_button("Restore defaults", "theme-restore", p)
                .on_press(|s: &mut State| s.theme.studio.confirm_restore = true),
        );
    }
    column
}

// ---------------------------------------------------------------------------
// Editor
// ---------------------------------------------------------------------------

fn editor(state: &State, p: &Palette) -> El {
    let studio = &state.theme.studio;
    let variant = studio.variant_dark;
    // The list and the preview follow the appearance being edited, not the
    // one currently pinned by the app.
    let tokens = studio
        .live_tokens(variant)
        .unwrap_or_else(|| state.theme.saved_tokens(variant));
    let selected_hex = studio.selected.get(&tokens).to_string();

    let mut column = ui::scroll_column("theme-studio-editor")
        .px(20.0)
        .pt(10.0)
        .pb(12.0)
        .gap(16.0)
        .child(header("Edit theme", p));

    // Name.
    column = column.child(
        ui::group("theme-name", p)
            .child(
                col()
                    .w_full()
                    .px(14.0)
                    .py(14.0)
                    .gap(8.0)
                    .child(
                        ui::field(
                            &studio.name,
                            "theme-name-field",
                            "Theme name",
                            "My theme",
                            p,
                        )
                        .on_edit(|s: &mut State| &mut s.theme.studio.name),
                    )
                    .child(
                        ui::small_button("Rename", "theme-name-apply", p)
                            .on_press(|s: &mut State| s.theme.studio_name_submit()),
                    ),
            )
            .child(ui::divider(p)),
    );

    // Which appearance is being edited.
    column = column.child(ui::section_label("Appearance being edited", p));
    column = column.child(
        ui::group("theme-variant", p).child(
            row()
                .w_full()
                .gap(8.0)
                .px(14.0)
                .py(14.0)
                .child(
                    ui::chip("Light", !variant, p)
                        .key("theme-variant-light")
                        .grow(1.0)
                        .on_press(|s: &mut State| s.theme.studio_set_variant(false)),
                )
                .child(
                    ui::chip("Dark", variant, p)
                        .key("theme-variant-dark")
                        .grow(1.0)
                        .on_press(|s: &mut State| s.theme.studio_set_variant(true)),
                ),
        ),
    );

    // Live preview using the same palette the rest of the app draws with.
    column = column.child(ui::section_label("Preview", p));
    column = column.child(preview(state, &tokens, variant, p));

    // Colour picker.
    column = column.child(ui::section_label("Colour", p));
    column = column.child(
        ui::card("theme-picker", p)
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(
                        el().w(28.0)
                            .h(28.0)
                            .radius(8.0)
                            .fill(parse_hex(&selected_hex).unwrap_or(p.border))
                            .border(1.0, p.border),
                    )
                    .child(ui::body(studio.selected.label(), p).grow(1.0))
                    .child(ui::micro(selected_hex.clone(), p)),
            )
            .child(ui::micro(contrast_note(studio.selected, &tokens), p))
            .child(sv_picker(studio))
            .child(hue_picker(studio))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        ui::field(&studio.hex, "theme-hex", "HEX colour", "#RRGGBB", p)
                            .grow(1.0)
                            .on_edit(|s: &mut State| &mut s.theme.studio.hex),
                    )
                    .child(
                        ui::small_button("Apply", "theme-hex-apply", p)
                            .on_press(|s: &mut State| s.theme.studio_hex_submit()),
                    ),
            ),
    );

    // Every token, grouped the way the editor groups them.
    for group in TokenGroup::ALL {
        column = column.child(ui::section_label(group.label(), p));
        let mut card = ui::group(&format!("theme-tokens-{group:?}"), p);
        let mut first = true;
        for id in TokenId::ALL.into_iter().filter(|id| id.group() == group) {
            if !first {
                card = card.child(ui::row_divider(p));
            }
            first = false;
            let selected = studio.selected == id;
            // The safety red is fixed: a theme may never hide destructive
            // actions or the danger state.
            let editable = id != TokenId::Danger;
            let swatch = el()
                .w(22.0)
                .h(22.0)
                .radius(6.0)
                .fill(tokens.color(id).unwrap_or(p.border))
                .border(1.0, p.border);
            let trailing = row().gap(8.0).center_y().child(swatch).child(if selected {
                ui::pill("Editing", p)
            } else if editable {
                ui::micro(id.get(&tokens), p)
            } else {
                ui::outline_pill("Fixed", p)
            });
            let mut entry = ui::setting_row(
                &format!("theme-token-{}", id.key()),
                id.label(),
                Some(if editable {
                    id.hint()
                } else {
                    "Safety red, kept distinct from success."
                }),
                Some(trailing),
                p,
            );
            if editable {
                entry = entry
                    .a11y_selected(selected)
                    .on_press(move |s: &mut State| s.theme.studio_select_token(id));
            }
            card = card.child(entry);
        }
        column = column.child(card);
    }

    if let Some(status) = &studio.status {
        column = column.child(ui::banner(&status.message, status.error, p));
    }

    // Commit actions.
    column = column.child(
        row()
            .w_full()
            .gap(8.0)
            .child(
                ui::secondary_button("Undo", "theme-undo", p)
                    .grow(1.0)
                    .disabled(!studio.can_undo())
                    .on_press(|s: &mut State| s.theme.studio_undo()),
            )
            .child(
                ui::secondary_button("Reset", "theme-reset", p)
                    .grow(1.0)
                    .on_press(|s: &mut State| s.theme.studio_reset()),
            )
            .child(
                ui::primary_button("Done", "theme-done", p)
                    .grow(1.0)
                    .on_press(|s: &mut State| s.theme.close_editor()),
            ),
    );
    column
}

/// The full sample: ground, card, type, actions, field, chips, dock, status.
fn preview(state: &State, tokens: &ThemeTokens, dark: bool, p: &Palette) -> El {
    let preview = ui::palette_from_tokens(tokens, dark);
    let nav_item = |glyph: &'static rune::Icon, active: bool| {
        let item = el().grow(1.0).h_full().center();
        if active {
            item.radius(999.0)
                .fill(preview.nav_active)
                .child(icon(glyph, 14.0).color(preview.nav_active_ink))
        } else {
            item.child(icon(glyph, 14.0).color(preview.nav_inactive))
        }
    };
    ui::card("theme-preview", p).padding(14.0).gap(10.0).child(
        col()
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .radius(18.0)
            .fill(preview.bg)
            .continuous_corners()
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(ui::heading("A quiet morning", &preview))
                    .child(ui::pill(if dark { "Dark" } else { "Light" }, &preview)),
            )
            .child(
                text("Your messages, buttons and status all follow this palette.")
                    .font(ui::CAPTION)
                    .color(preview.muted)
                    .wrap()
                    .w_full(),
            )
            .child(
                col()
                    .w_full()
                    .padding(10.0)
                    .gap(6.0)
                    .radius(12.0)
                    .fill(preview.surface)
                    .border(1.0, preview.border)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(el().w(24.0).h(24.0).radius(999.0).fill(preview.surface_alt))
                            .child(
                                col()
                                    .grow(1.0)
                                    .gap(3.0)
                                    .child(el().w(70.0).h(6.0).radius(3.0).fill(preview.text))
                                    .child(el().w_full().h(5.0).radius(3.0).fill(preview.muted)),
                            ),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        el().h(34.0)
                            .grow(1.0)
                            .center()
                            .radius(999.0)
                            .fill(preview.brand)
                            .child(text("Primary").font(ui::BUTTON_SM).color(preview.on_brand)),
                    )
                    .child(
                        el().h(34.0)
                            .grow(1.0)
                            .center()
                            .radius(999.0)
                            .fill(preview.surface_alt)
                            .child(text("Secondary").font(ui::BUTTON_SM).color(preview.text)),
                    ),
            )
            .child(
                ui::field(
                    &state.theme.studio.preview_text,
                    "theme-preview-input",
                    "Message",
                    "Type here…",
                    &preview,
                )
                .on_edit(|s: &mut State| &mut s.theme.studio.preview_text),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .flex_wrap()
                    .child(ui::chip("Selected", true, &preview))
                    .child(ui::chip("Quiet", false, &preview)),
            )
            .child(
                row()
                    .w_full()
                    .h(36.0)
                    .padding(5.0)
                    .gap(4.0)
                    .radius(999.0)
                    .fill(preview.nav_bg)
                    .border(1.0, preview.border)
                    .child(nav_item(&ui::ICON_DISCOVER, true))
                    .child(nav_item(&ui::ICON_MATCHES, false))
                    .child(nav_item(&ui::ICON_CHATS, false))
                    .child(nav_item(&ui::ICON_PROFILE, false)),
            )
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .flex_wrap()
                    .child(status_dot("Success", preview.mint, &preview))
                    .child(status_dot("Warning", preview.warning, &preview))
                    .child(status_dot("Danger", preview.coral, &preview))
                    .child(status_dot("Info", preview.info, &preview)),
            ),
    )
}

fn status_dot(label: &str, color: Color, p: &Palette) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(ui::dot(color))
        .child(text(label).font(ui::MICRO).color(p.muted))
}

fn contrast_note(id: TokenId, tokens: &ThemeTokens) -> String {
    let color = tokens.color(id).unwrap_or(Color::WHITE);
    let bg = tokens.color(TokenId::Bg).unwrap_or(Color::BLACK);
    let surface = tokens.color(TokenId::Surface).unwrap_or(bg);
    let lift = |ratio: f32| {
        if ratio < READABLE {
            " · auto-lifted for readability"
        } else {
            ""
        }
    };
    match id {
        TokenId::Text | TokenId::Muted | TokenId::Faint | TokenId::Icon => {
            let on_bg = contrast_ratio(color, bg);
            let on_card = contrast_ratio(color, surface);
            format!(
                "On background {on_bg:.1}:1 · on cards {on_card:.1}:1 · target {READABLE:.1}:1{}",
                lift(on_bg.min(on_card))
            )
        }
        TokenId::Brand | TokenId::NavActive => format!(
            "Label on this fill {:.1}:1 · as text on background {:.1}:1",
            contrast_ratio(best_ink(color), color),
            contrast_ratio(color, bg)
        ),
        _ => format!(
            "Against the background: {:.1}:1{}",
            contrast_ratio(color, bg),
            lift(contrast_ratio(color, bg))
        ),
    }
}

/// Saturation/value square drawn as a grid (no element gradients), with a
/// knob at the current colour.
fn sv_picker(studio: &crate::theme::StudioState) -> El {
    let hue = studio.hsv.h;
    let cell_w = SV_WIDTH / SV_COLUMNS as f32;
    let cell_h = SV_HEIGHT / SV_ROWS as f32;
    let mut grid = col()
        .key("theme-sv")
        .w(SV_WIDTH)
        .h(SV_HEIGHT)
        .role("slider")
        .label("Saturation and brightness");
    for row_index in 0..SV_ROWS {
        let mut line = row().w(SV_WIDTH).h(cell_h);
        for column_index in 0..SV_COLUMNS {
            let color = Hsv {
                h: hue,
                s: column_index as f32 / (SV_COLUMNS - 1) as f32,
                v: 1.0 - row_index as f32 / (SV_ROWS - 1) as f32,
            }
            .to_color();
            line = line.child(el().w(cell_w).h(cell_h).fill(color));
        }
        grid = grid.child(line);
    }
    let knob_x = (studio.hsv.s * SV_WIDTH - 9.0).clamp(0.0, SV_WIDTH - 18.0);
    let knob_y = ((1.0 - studio.hsv.v) * SV_HEIGHT - 9.0).clamp(0.0, SV_HEIGHT - 18.0);
    grid.child(
        el().absolute(knob_x, knob_y)
            .w(18.0)
            .h(18.0)
            .radius(999.0)
            .fill(studio.hsv.to_color())
            .border(2.0, Color::WHITE)
            .shadow(6.0, 2.0, Color::BLACK.alpha(0.35)),
    )
    .radius(12.0)
    .continuous_corners()
    .clip_rounded(12.0)
    .self_center()
    .on_drag(|s: &mut State, d: &mut Drag, _tx: &mut Tx| {
        s.theme.studio_sv_drag(d.phase, d.x, d.y, d.w, d.h);
    })
}

/// Hue strip: one segment per step, with a marker on the current hue.
fn hue_picker(studio: &crate::theme::StudioState) -> El {
    let mut strip = row()
        .key("theme-hue")
        .w(SV_WIDTH)
        .h(HUE_HEIGHT)
        .role("slider")
        .label("Hue");
    let segment_w = SV_WIDTH / HUE_SEGMENTS as f32;
    for index in 0..HUE_SEGMENTS {
        let color = Hsv {
            h: index as f32 * (360.0 / HUE_SEGMENTS as f32),
            s: 1.0,
            v: 1.0,
        }
        .to_color();
        strip = strip.child(el().w(segment_w).h(HUE_HEIGHT).fill(color));
    }
    let marker_x = (studio.hsv.h / 360.0 * SV_WIDTH - 2.0).clamp(0.0, SV_WIDTH - 4.0);
    strip
        .child(
            el().absolute(marker_x, 0.0)
                .w(4.0)
                .h(HUE_HEIGHT)
                .radius(999.0)
                .fill(Color::WHITE)
                .border(1.0, Color::BLACK.alpha(0.4)),
        )
        .radius(999.0)
        .continuous_corners()
        .self_center()
        .on_drag(|s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            s.theme.studio_hue_drag(d.phase, d.x, d.w);
        })
}
