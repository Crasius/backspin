//! Overlay settings take the Viewer's details card. The player remains the canvas.
//! The Back button, clip facts and scope stay visible while the selected part's rows scroll.
//! A click on a part in the picture also selects it here. As in Settings, edits apply at once.

use bsp_i18n::t;
use bsp_model::clip::InputOverlay;
use egui::{Align, Layout, Rect, Sense, Ui, Vec2, pos2, vec2};
use ui_overlay::Part;
use ui_overlay::canvas::{self, Stage as Page};
use ui_overlay::panel::{self, ROW};
use ui_overlay::rules::Whose;
use ui_overlay::whose::{self, Line};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown;
use ui_widgets::controls::tabs::{self, Segments};

use super::{Look, Removal};
use crate::stage::parts::SIDE_PAD;
use crate::stage::{Stage, viewer};

const GAP: f32 = tokens::SPACE_S;
const SCOPE: f32 = tokens::HEAD_CONTROL;
const NOTE: f32 = tokens::CONTROL_HEIGHT_SMALL;
const TABS: f32 = tokens::ROW_CONTROL + tokens::SPACE_XS;
const HEAD: f32 = SCOPE + NOTE + TABS;

/// Keep the same inset as the clip details. Both pages leave the scrollbar in that inset.
pub(in crate::stage) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, part: Part) {
    let Some(look) = super::look(stage.session, stage.overlay_defaults) else { return };
    let layers = stage.layers;
    let Some(layer) = layers.get(part) else { return };
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let top = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD));
    head(ui, stage, top, look);
    let start = top.bottom() + GAP;
    let line = egui::Stroke::new(1.0, theme::palette(ui.ctx()).line);
    ui.painter().hline(inner.x_range(), start, line);
    let body = Rect::from_min_max(pos2(rect.left(), start), rect.max);
    ui_widgets::within(ui, body, |ui| {
        let Some(overlay) = stage.session.overlay.as_mut() else { return };
        let page = (part, overlay.edit.stage());
        let reset = overlay.scroll_page.replace(page) != Some(page);
        let rows = viewer::detail_scroll(ui, body, "viewer overlay", reset)
            .content_margin(egui::Margin::from(vec2(SIDE_PAD, GAP)));
        rows.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(inner.width());
            panel::title(ui, layer);
            if let Some(mut ctx) = super::ctx(stage) {
                if body.height() >= panel::PREVIEW + panel::TITLE + 3.0 * ROW {
                    panel::preview(ui, &mut ctx, layer);
                    ui.add_space(GAP);
                }
                panel::sections(ui, &mut ctx, layer, false);
            }
            if look.scope == Whose::Clip {
                foot(ui, stage);
            }
            ui.add_space(tokens::SPACE_L);
        });
    });
}

/// Scope, inheritance and the stages (Layout, and one for each layer with pieces) follow the
/// Settings editor.
fn head(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, look: Look) {
    let palette = theme::palette(ui.ctx());
    let scope_row = Rect::from_min_size(rect.min, vec2(rect.width(), SCOPE));
    let font = TypeRole::Label.font();
    let look_of = t!("overlay.look_of");
    let label = text::line(ui, look_of, font, palette.text_primary, f32::INFINITY);
    let label_width = label.size().x;
    let at = pos2(scope_row.left(), scope_row.center().y - label.size().y / 2.0);
    ui.painter().galley(at, label, palette.text_primary);
    let session = &mut *stage.session;
    let Some(overlay) = session.overlay.as_mut() else { return };
    let game = &session.entry.sidecar.game;
    let list = Rect::from_min_max(
        pos2(scope_row.left() + label_width + GAP, scope_row.top()),
        pos2(scope_row.right(), scope_row.bottom()),
    );
    let scopes = [Whose::Clip, Whose::Game, Whose::All];
    let options = [t!("overlay.this_clip"), overlay.words.game.as_str(), t!("overlay.all_games")];
    let mut chosen = scopes.iter().position(|scope| *scope == look.scope).unwrap_or(0);
    let picked = ui_widgets::within(ui, list, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let width = ui.available_width();
            dropdown::choose(ui, dropdown::Look::Panel(width), &options, &mut chosen, look_of)
        })
        .inner
    });
    if picked && let Some(scope) = scopes.get(chosen) {
        overlay.scope = *scope;
    }

    let defaults = &mut *stage.overlay_defaults;
    let has_game = defaults.game_has_own(game);
    let (follows_all, reset_all) = (t!("overlay.follows_all"), t!("overlay.reset_all"));
    let follows = if has_game { overlay.words.follows_game.as_str() } else { follows_all };
    let reset_clip = if has_game { overlay.words.reset_to_game.as_str() } else { reset_all };
    let line = match look.scope {
        Whose::Clip if overlay.own.is_some() => Line::Own { reset: reset_clip, name: reset_clip },
        Whose::Clip => Line::Follows(follows),
        Whose::Game if has_game => Line::Own { reset: reset_all, name: reset_all },
        Whose::Game => Line::Follows(follows_all),
        Whose::All if defaults.defaults != InputOverlay::default() => {
            Line::Own { reset: whose::RESET_BUILT_IN.get(), name: whose::RESET_BUILT_IN.get() }
        }
        Whose::All => Line::BuiltIn,
    };
    let note = Rect::from_min_size(pos2(rect.left(), scope_row.bottom()), vec2(rect.width(), NOTE));
    // A long game name still fits in the tooltip and accessible name.
    let line = match line {
        Line::Own { name, .. } if whose::width(ui, line) > note.width() => {
            Line::Own { reset: t!("overlay.reset"), name }
        }
        _ => line,
    };
    if whose::line(ui, note, line) {
        match look.scope {
            Whose::Clip => overlay.own = None,
            Whose::Game => defaults.reset_game(game),
            Whose::All => defaults.set_for_all(InputOverlay::default()),
        }
    }

    let room = Rect::from_min_size(pos2(rect.left(), note.bottom()), vec2(rect.width(), TABS));
    let layers = stage.layers;
    let pieces = layers.of_pieces().map(|own| Page::Pieces(own.part));
    let stages: Vec<Page> = std::iter::once(Page::Layout).chain(pieces).collect();
    let labels: Vec<&str> = stages.iter().map(|own| own.label(layers)).collect();
    let mut tab = stages.iter().position(|own| *own == overlay.edit.stage()).unwrap_or(0);
    let changed = ui_widgets::within(ui, room, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let changed =
                labels.len() > 1 && tabs::segmented(ui, Segments::Toolbar, &labels, &mut tab);
            canvas::viewer_tools(ui, &mut overlay.edit);
            changed
        })
        .inner
    });
    if changed && let Some(stage) = stages.get(tab) {
        overlay.edit.set_stage(*stage);
    }
}

/// Removing the track, where there is one, still asks for confirmation.
fn foot(ui: &mut Ui, stage: &mut Stage<'_>) {
    if !stage.session.has_track() {
        return;
    }
    ui.add_space(GAP);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let asked = ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| Button::subtle(t!("overlay.remove")).show(ui).clicked()).inner
    });
    if asked && let Some(overlay) = stage.session.overlay.as_mut() {
        overlay.removal = Removal::Asking { is_new: true };
    }
}
