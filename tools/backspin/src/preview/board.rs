//! One view in every state it can be in, side by side, each a view of its own.
//!
//! The width of one is the width that is chosen, so as many stand beside each other as have room.
//! What opens over a view is left out: it would lie over its neighbours.

use backspin_contract::view::State;
use bsp_view::{Drawn, Forced, applies};
use egui::accesskit::Role;
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};

use crate::shot::{View, state_name};
use crate::stand::{Author, Guest, Stand};

const GAP: f32 = tokens::SPACE_XL;
const HEAD: f32 = 24.0;
/// How wide one is where the view fills whatever room there is.
const USUAL: f32 = 380.0;

/// The view in one state.
struct Cell {
    name: String,
    stand: Stand,
}

pub(super) struct Board {
    cells: Vec<Cell>,
}

impl Board {
    /// `view` at rest and in every state that shows, all of it or only what is made in the line
    /// `only`; the `guests` stand in it as they are.
    pub fn of(author: &Author, view: &View, guests: &[Guest], only: Option<&str>) -> Self {
        let one = |name: String, states: Option<State>| {
            let forced = Forced::all(states);
            let forced = only.iter().fold(forced, |own, line| own.only(line));
            let forced = view.pose.forced().and(forced);
            let mut stand = Stand::new(author, (&view.own, &view.node), forced);
            stand.stands_with(guests);
            Cell { name, stand }
        };
        let mut cells = vec![one("rest".to_owned(), None)];
        for state in applies(&view.node).into_iter().filter(|own| *own != State::Open) {
            cells.push(one(state_name(state).replace('-', " "), Some(state)));
        }
        Self { cells }
    }

    /// Draws them in the room of `ui`, each `width` wide, or as wide as is common without one.
    pub fn show(&mut self, ui: &mut Ui, width: Option<f32>) {
        let room = ui.available_width() - tokens::SCROLL_GUTTER;
        let width = width.unwrap_or(USUAL);
        let area = egui::ScrollArea::both().id_salt("states").auto_shrink(false);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(GAP - (HEAD - TypeRole::Small.line_height()));
            let across = across(room, width);
            for cells in self.cells.chunks_mut(across) {
                let highs: Vec<f32> =
                    cells.iter_mut().map(|own| own.stand.high(ui, width)).collect();
                let high = highs.iter().copied().fold(0.0, f32::max);
                let size = vec2((width + GAP).mul_add(points(cells.len()), GAP), HEAD + high + GAP);
                let (line, _) = ui.allocate_exact_size(size, Sense::hover());
                let mut left = line.left() + GAP;
                for (own, high) in cells.iter_mut().zip(highs) {
                    let at = pos2(left, line.top());
                    head(ui, &own.name, Rect::from_min_size(at, vec2(width, HEAD)));
                    let rect = Rect::from_min_size(at + vec2(0.0, HEAD), vec2(width, high));
                    ground(ui, rect);
                    let mut inner = ui.new_child(
                        egui::UiBuilder::new()
                            .scope_id(ui.scope_id().with(&own.name))
                            .max_rect(rect),
                    );
                    inner.shrink_clip_rect(rect);
                    own.stand.whole(&mut inner);
                    left += width + GAP;
                }
            }
        });
    }

    /// Lists what each draws from now on, for [`Self::drawn`], or nothing any more.
    pub fn lists(&self, is_on: bool) {
        self.cells.iter().for_each(|own| own.stand.lists(is_on));
    }

    /// What the last frame drew in all of them.
    pub fn drawn(&self) -> Vec<Drawn> {
        self.cells.iter().flat_map(|own| own.stand.drawn()).collect()
    }

    /// What the hands did in any of them: the state of the one, the action, and its value.
    pub fn heard(&self) -> Vec<(u32, backspin_contract::view::Value)> {
        self.cells.iter().flat_map(|own| own.stand.heard()).collect()
    }
}

/// The page under a view, with a line around it.
pub(super) fn ground(ui: &Ui, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let line = Stroke::new(1.0, palette.line);
    ui.painter().rect(rect, 0, palette.frame, line, StrokeKind::Inside);
}

fn head(ui: &Ui, words: &str, rect: Rect) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let own = text::line(ui, words, TypeRole::Small.font(), ink, rect.width());
    let response = ui.interact(rect, ui.scope_id().with(("state", words)), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words));
    ui.painter().galley(rect.min, own, ink);
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few of them")]
fn across(room: f32, width: f32) -> usize {
    (((room - GAP) / (width + GAP)) as usize).max(1)
}

fn points(count: usize) -> f32 {
    u16::try_from(count).unwrap_or(u16::MAX).into()
}
