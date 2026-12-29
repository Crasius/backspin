//! The wall before the first scan, with the geometry of the loaded one.

use bsp_i18n::t;
use bsp_model::settings::LibrarySettings;
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, vec2};
use ui_theme::theme::tokens;
use ui_widgets::feedback::skeleton::{self, Loading};

use super::super::layout::{self, Layout};
use super::super::{PAGE_PADDING, Page};
use super::arrange::headings;
use super::{DrawnCard, WALL_TOP};

/// The skeleton's rows, and its heading bar's width: about "Yesterday" (our own numbers).
const SKELETON_ROWS: usize = 2;
const SKELETON_HEADING_WIDTH: f32 = 120.0;

/// The skeleton of the wall before the first scan: one heading and two rows of tiles with the
/// loaded wall's geometry, the first one big while heroes are on (a newest day of at least three
/// clips), so nothing moves when the clips arrive (UL-07).
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, area: Rect, library: LibrarySettings) {
    let has_hero = library.best_clip_big;
    let heading = headings(has_hero);
    let columns = layout::columns(area.width(), library.tile_size);
    let count = if has_hero { 1 + 2 * (columns - 2) } else { columns * SKELETON_ROWS };
    let day = layout::Part::day(count, has_hero.then_some(0));
    let width = (area.width() - 2.0 * PAGE_PADDING).max(1.0);
    let wall = Layout::new((width, 0.0), columns, heading, [day]);
    let loading = Loading { id: Id::unique("library scan"), generation: 0 };
    let origin = area.min + vec2(PAGE_PADDING, WALL_TOP);
    if let Some(rect) = wall.day_rect(0, origin) {
        let rect = rect.with_max_x(rect.left() + SKELETON_HEADING_WIDTH);
        skeleton::paint(ui, rect, tokens::RADIUS_SMALL.into(), loading);
        // The page says "Loading" once, not per placeholder.
        let response = ui.interact(rect, Id::unique("library loading"), Sense::hover());
        response
            .widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, t!("wall.loading")));
    }
    for place in wall.places() {
        let Some((rect, is_hero)) = wall.tile_rect(place, origin) else {
            continue;
        };
        skeleton::paint(ui, rect, tokens::RADIUS_TILE.into(), loading);
        let drawn = DrawnCard { clip: None, rect, is_hero, is_blurred: false, is_opened: false };
        page.state.grid.drawn.push(drawn);
    }
}
