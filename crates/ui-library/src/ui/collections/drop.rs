//! A drop on a row of the collections rail: what it does there, its mark on the row and the line
//! under the pointer that says it (`super::rail`, Drops).

use bsp_i18n::t;
use bsp_model::collection::CollectionId;
use egui::{Align2, Area, Id, Order, Pos2, Rect, Response, Sense, Stroke, Ui, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette};

use super::Dragged;
use super::rail::{Act, Row};
use crate::ui::Page;

/// What a drop on `row` does now, and its line under the pointer (module doc, Drops).
pub(super) fn drop_on(
    ui: &Ui,
    response: &Response,
    page: &Page<'_>,
    row: &Row,
    palette: &Palette,
    acts: &mut Vec<Act>,
) {
    let Some(dragged) = response.dnd_hover_payload::<Dragged>() else {
        return;
    };
    let Some(pointer) = ui.ctx().pointer_hover_pos() else {
        return;
    };
    let collections = page.shelf.collections();
    let target = row.id;
    let path = collections.path_name(target);
    let rect = response.rect;
    let line = Stroke::new(2.0, palette.accent);
    let (said, act) = match dragged.as_ref() {
        Dragged::Clips(clips) => {
            ui.painter().rect_stroke(rect, tokens::RADIUS_SMALL, line, egui::StrokeKind::Inside);
            let moving =
                ui.input(|input| input.modifiers.shift) && page.filter.collection.is_some();
            let said = t!("collections.drop.clips", moving, count = clips.len(), path);
            (Ok(said), Act::AddClips(target, clips.clone(), moving))
        }
        Dragged::Collection(moved) => {
            let (parent, place, words) = where_to(page, (row, rect), *moved, pointer.y);
            let edge = match words {
                Zone::Into => None,
                Zone::Before => Some(rect.top()),
                Zone::After => Some(rect.bottom()),
            };
            match edge {
                Some(y) => {
                    ui.painter().hline(rect.x_range(), y, line);
                }
                None => {
                    ui.painter().rect_stroke(
                        rect,
                        tokens::RADIUS_SMALL,
                        line,
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let mut tried = collections.clone();
            let said = tried.move_to(*moved, parent, place).map(|()| match words {
                Zone::Into => t!("collections.drop.into", path),
                Zone::Before | Zone::After => t!("collections.drop.here").to_owned(),
            });
            (said.map_err(|refusal| refusal.to_string()), Act::Move(*moved, parent, place))
        }
    };
    hint(ui, pointer, &said, palette);
    if response.dnd_release_payload::<Dragged>().is_some() {
        acts.push(act);
    }
}

#[derive(Clone, Copy)]
enum Zone {
    Before,
    Into,
    After,
}

/// Where a collection dropped at `y` on `row` goes: its parent, its place among the siblings
/// without itself, and the zone.
fn where_to(
    page: &Page<'_>,
    (row, rect): (&Row, Rect),
    moved: CollectionId,
    y: f32,
) -> (Option<CollectionId>, usize, Zone) {
    let collections = page.shelf.collections();
    let quarter = rect.height() / 4.0;
    let target = row.id;
    let zone = if y < rect.top() + quarter {
        Zone::Before
    } else if y > rect.bottom() - quarter {
        Zone::After
    } else {
        Zone::Into
    };
    if let Zone::Into = zone {
        return (Some(target), usize::MAX, zone);
    }
    let parent = row.parent;
    let place = collections
        .children(parent)
        .filter(|held| held.id() != moved)
        .position(|held| held.id() == target)
        .unwrap_or(0);
    let place = if let Zone::After = zone { place + 1 } else { place };
    (parent, place, zone)
}

/// The line under the pointer that says what a drop does, or why not.
fn hint(ui: &Ui, pointer: Pos2, said: &Result<String, String>, palette: &Palette) {
    let (words, ink) = match said {
        Ok(words) => (words.as_str(), palette.text_primary),
        Err(words) => (words.as_str(), palette.error),
    };
    Area::new(Id::unique("collections drop hint"))
        .order(Order::Tooltip)
        .fixed_pos(pointer + vec2(16.0, 12.0))
        .pivot(Align2::LEFT_TOP)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            theme::style::popup_frame(palette).show(ui, |ui| {
                let galley = text::line(ui, words, TypeRole::Body.font(), ink, 320.0);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, ink);
            });
        });
}
