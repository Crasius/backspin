//! How the user arranged the page: the widths of the rail and of the details panel, which they drag
//! by the edge towards the wall (arrows with the keyboard; a double click brings the first width
//! back), and whether the match history has a day's games apart. The app keeps it across starts.

use bsp_i18n::t;
use egui::{Rangef, Rect, Ui};
use serde::{Deserialize, Serialize};
use ui_theme::theme::tokens;
use ui_widgets::controls::splitter::{Bounds, Edge, on_edge};

use super::{RAIL_RANGE, RAIL_WIDTH, WALL_LEAST};

/// The narrowest and the widest the details panel may be dragged (our own numbers).
const DETAILS_RANGE: Rangef = Rangef { min: 300.0, max: 640.0 };

/// What the user arranged (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Panes {
    pub rail: f32,
    pub details: f32,
    pub history_by_game: bool,
}

impl Default for Panes {
    fn default() -> Self {
        Self { rail: RAIL_WIDTH, details: tokens::DETAILS_WIDTH, history_by_game: true }
    }
}

impl Panes {
    /// The details panel's width in a page `full` wide: a dragged one gives up what is more than its
    /// first width before the wall gets too narrow.
    pub(in crate::ui) fn details_in(&self, full: f32) -> f32 {
        let wanted = DETAILS_RANGE.clamp(self.details);
        wanted.min((full - WALL_LEAST).max(tokens::DETAILS_WIDTH))
    }

    /// The edge of the rail `rect`.
    pub(in crate::ui) fn drag_rail(&mut self, ui: &mut Ui, rect: Rect) {
        let bounds = Bounds { range: RAIL_RANGE, default: RAIL_WIDTH };
        on_edge(ui, (rect, Edge::Right), &mut self.rail, bounds, t!("collections.width"));
    }

    /// The edge of the details panel `rect`.
    pub(in crate::ui) fn drag_details(&mut self, ui: &mut Ui, rect: Rect) {
        let bounds = Bounds { range: DETAILS_RANGE, default: tokens::DETAILS_WIDTH };
        on_edge(ui, (rect, Edge::Left), &mut self.details, bounds, t!("details.width"));
    }
}
