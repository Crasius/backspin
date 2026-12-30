//! The wall's sections as its geometry needs them (`layout`): which stand under a day's line, which
//! under a group's and how high that is, and whether the date rail stands beside them. The geometry
//! is laid out again only when one of them or the wall's size is another than last frame, which the
//! page tells by their versions without a look at the sections.
//!
//! [`Derived::arranged`]: crate::logic::derived::Derived::arranged

use std::rc::Rc;

use bsp_model::settings::{LibrarySettings, TileSize};
use egui::{Rect, Vec2};
use ui_theme::theme::tokens::TypeRole;

use super::super::layout::{self, Layout};
use super::super::{PAGE_PADDING, Page, added};
use super::{WALL_TOP, rail};
use crate::logic::derived::Section;
use crate::logic::groups::Over;

/// What a group's own heading takes until the first one was measured.
const OWN_HEIGHT: f32 = 56.0;

/// The day headings of a wall with heroes or without (`layout::Headings`).
pub(super) fn headings(has_heroes: bool) -> layout::Headings {
    let pad = if has_heroes { layout::HEADING_PAD } else { layout::PLAIN_PAD };
    let line = layout::line_box(TypeRole::Heading.size());
    layout::Headings { line, pad, group: added::heading::HEIGHT }
}

/// The section as the layout needs it.
fn part(page: &Page<'_>, section: &Section) -> layout::Part {
    let count = section.range.len();
    let kind = match &section.over {
        Over::Day => {
            let hero = page.state.grid.heroes.get(section.day);
            return layout::Part::day(count, hero.map(|hero| hero.place));
        }
        Over::Nothing => layout::Kind::Loose,
        Over::Group { group, .. } => {
            let group = page.derived.group_at(*group);
            let slid = group.filter(|group| group.own().in_one_line).map(|group| {
                let slid = page.state.grid.slid.get(&added::walls::name_of(group));
                slid.copied().unwrap_or_default()
            });
            let own = group.filter(|group| {
                page.filter.game.is_some() && group.own().heading.single_game_view.is_some()
            });
            let own = own.map(|group| page.state.added.walls.height_of(group, OWN_HEIGHT));
            layout::Kind::Group { own, slid }
        }
    };
    layout::Part { count, opens_day: section.opens_day, kind }
}

/// All the wall's geometry hangs on, by the versions of what changes it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Given {
    area: Vec2,
    /// The height of the add-ons' heads over the wall.
    heads: f32,
    tile_size: TileSize,
    headings: layout::Headings,
    /// The sections ([`Derived::arranged`]), their heroes, the heights of their own headings and
    /// how far their lines are slid.
    sections: [u64; 4],
}

/// The wall's geometry and what it was made from.
#[derive(Debug)]
pub(super) struct Geometry {
    given: Given,
    layout: Rc<Layout>,
    has_rail: bool,
}

impl Geometry {
    /// Without the rail, or beside it when the wall is taller than its view.
    fn of(given: Given, parts: &[layout::Part]) -> Self {
        let lay = |with_rail: bool| {
            let width = given.area.x - if with_rail { rail::WIDTH } else { 0.0 };
            let columns = layout::columns(width, given.tile_size);
            let width = (width - 2.0 * PAGE_PADDING).max(1.0);
            Layout::new((width, given.heads), columns, given.headings, parts.iter().copied())
        };
        let alone = lay(false);
        let has_rail = alone.height() + WALL_TOP > given.area.y;
        let layout = Rc::new(if has_rail { lay(true) } else { alone });
        Self { given, layout, has_rail }
    }
}

/// The wall's layout in `area`, and whether the date rail stands beside it.
pub(super) fn lay_out(
    page: &mut Page<'_>,
    area: Rect,
    library: LibrarySettings,
) -> (Rc<Layout>, bool) {
    let grid = &page.state.grid;
    let heights = page.state.added.walls.heights_version();
    let given = Given {
        area: area.size(),
        heads: page.state.added.heads,
        tile_size: library.tile_size,
        headings: headings(library.best_clip_big),
        sections: [page.derived.arranged(), grid.heroes.version(), heights, grid.slid_version],
    };
    let last = page.state.grid.geometry.take().filter(|last| last.given == given);
    let own = last.unwrap_or_else(|| {
        let parts = page.derived.sections().iter().map(|section| part(page, section));
        Geometry::of(given, &parts.collect::<Vec<_>>())
    });
    let own = page.state.grid.geometry.insert(own);
    (own.layout.clone(), own.has_rail)
}
