//! How wide the rail and the details panel stand beside the wall. The user drags each by its line
//! towards the wall; the app keeps both widths across starts.
//!
//! What the user gave is kept as it is, and a frame draws as much of it as the page has room for:
//! the wall keeps [`WALL_LEAST`]. In a page that gets narrower the wider panel gives up what it has
//! over its usual width first, so a wide one is back once the window is. The rail goes only where it
//! has no room at its usual width either.

use bsp_i18n::t;
use egui::{Rangef, Rect, Ui};
use serde::{Deserialize, Serialize};
use ui_widgets::controls::splitter::{Bounds, Line, on_line};

use crate::ui::added::rail;
use crate::ui::{Page, details};

/// The least the wall keeps beside the panels (two tiles of the smallest column rule).
const WALL_LEAST: f32 = 440.0;
/// The narrowest a panel gets: a rail's lines still say their names, the details' two buttons
/// their words (our own numbers).
const RAIL_LEAST: f32 = 180.0;
const DETAILS_LEAST: f32 = 300.0;

/// The widths the user gave (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widths {
    pub rail: f32,
    pub details: f32,
}

impl Default for Widths {
    fn default() -> Self {
        Self { rail: rail::WIDTH, details: details::WIDTH }
    }
}

/// How wide the panels stand in a page; `None` for one that does not.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Beside {
    rail: Option<f32>,
    details: Option<f32>,
}

/// Where the page's three columns are.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Columns {
    pub rail: Option<Rect>,
    pub wall: Rect,
    pub details: Option<Rect>,
}

impl Widths {
    /// The panels in a page `full` wide that wants those said.
    fn beside(self, full: f32, has_rail: bool, has_details: bool) -> Beside {
        let room = full - WALL_LEAST;
        let rail_wanted = self.rail.max(RAIL_LEAST);
        let rail_first = if has_rail { rail_wanted.min(rail::WIDTH) } else { 0.0 };
        let details = has_details.then(|| {
            let most = (room - rail_first).max(details::WIDTH);
            self.details.max(DETAILS_LEAST).min(most)
        });
        let left = room - details.unwrap_or(0.0);
        let rail = (has_rail && left >= rail_first).then(|| rail_wanted.min(left));
        Beside { rail, details }
    }

    /// Whether the rail has room in a page `full` wide, beside the details where these are open.
    pub(in crate::ui) fn has_room(self, full: f32, has_details: bool) -> bool {
        self.beside(full, true, has_details).rail.is_some()
    }

    /// How wide the rail is in a page `full` wide, or would be with room.
    pub(in crate::ui) fn rail_in(self, full: f32, has_details: bool) -> f32 {
        self.beside(full, true, has_details).rail.unwrap_or(rail::WIDTH)
    }
}

/// The page's columns in `full` (module doc).
pub(in crate::ui) fn columns(full: Rect, page: &Page<'_>) -> Columns {
    let added = &page.state.added;
    let has_rail = !added.is_rail_closed && added.has_rail();
    let own = page.state.widths.beside(full.width(), has_rail, page.state.details.is_open());
    let left = full.left() + own.rail.unwrap_or(0.0);
    let right = (full.right() - own.details.unwrap_or(0.0)).max(left);
    Columns {
        rail: own.rail.map(|_| full.with_max_x(left)),
        wall: full.with_min_x(left).with_max_x(right),
        details: own.details.map(|_| full.with_min_x(right)),
    }
}

/// The panels' lines, which the user drags; over all that stands beside them. The neighbour keeps
/// its width.
pub(in crate::ui) fn lines(ui: &mut Ui, full: Rect, columns: &Columns, page: &mut Page<'_>) {
    let room = full.width() - WALL_LEAST;
    let [rail, details] =
        [columns.rail, columns.details].map(|own| own.map_or(0.0, |rect| rect.width()));
    let widths = &mut page.state.widths;
    if columns.rail.is_some() {
        let at = |width: f32| full.left() + width;
        let range = Rangef::new(at(RAIL_LEAST), at((room - details).max(rail)));
        let line = Line {
            at: at(rail),
            shown: at(rail),
            along: full.y_range(),
            bounds: Bounds { range, default: at(rail::WIDTH) },
            size: rail,
        };
        if let Some(to) = on_line(ui, line, t!("rail.width")).1 {
            widths.rail = to - full.left();
        }
    }
    if columns.details.is_some() {
        let at = |width: f32| full.right() - width;
        let range = Rangef::new(at((room - rail).max(details)), at(DETAILS_LEAST));
        let line = Line {
            at: at(details),
            shown: at(details),
            along: full.y_range(),
            bounds: Bounds { range, default: at(details::WIDTH) },
            size: details,
        };
        if let Some(to) = on_line(ui, line, t!("details.width")).1 {
            widths.details = full.right() - to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_keeps_its_least_width_and_a_wide_panel_gives_way_before_the_rail_goes() {
        let usual = Widths::default();
        let wide = Widths { rail: 500.0, details: 900.0 };
        let narrow = Widths { rail: 0.0, details: 0.0 };
        for full in (720..=2560).step_by(10) {
            let full = f32::from(u16::try_from(full).unwrap());
            for (has_rail, has_details) in [(true, false), (false, true), (true, true)] {
                let first = usual.beside(full, has_rail, has_details);
                for own in [wide, narrow] {
                    let own = own.beside(full, has_rail, has_details);
                    let taken = own.rail.unwrap_or(0.0) + own.details.unwrap_or(0.0);
                    let usual = first.rail.unwrap_or(0.0) + first.details.unwrap_or(0.0);
                    assert!(taken <= (full - WALL_LEAST).max(usual), "{full}: {own:?}");
                    assert!(first.rail.is_none() || own.rail.is_some(), "{full}: {own:?}");
                    assert!(own.rail.is_none_or(|rail| rail >= RAIL_LEAST));
                    assert!(own.details.is_none_or(|details| details >= DETAILS_LEAST));
                }
            }
        }
        let all = wide.beside(2560.0, true, true);
        assert_eq!(all, Beside { rail: Some(500.0), details: Some(900.0) }, "with room for both");
    }
}
