//! The wall's sections as its geometry needs them (`layout`): which stand under a day's line, which
//! under a group's and how high that is, and whether the date rail stands beside them.

use bsp_model::settings::LibrarySettings;
use egui::Rect;
use ui_theme::theme::tokens::TypeRole;

use super::super::layout::{self, Layout};
use super::super::{PAGE_PADDING, Page, added};
use super::{WALL_TOP, hero, rail};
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
            let hero = page.state.grid.heroes.get(&section.day);
            let hero = hero.and_then(|hero| {
                hero::place(page.model, page.derived, section.range.clone(), hero.clip)
            });
            return layout::Part::day(count, hero);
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

/// The wall's layout in `area` and whether it needs the date rail: laid out without the rail
/// first, and again beside it when the wall is taller than its view.
pub(super) fn lay_out(page: &Page<'_>, area: Rect, library: LibrarySettings) -> (Layout, bool) {
    let heading = headings(library.best_clip_big);
    let lay = |with_rail: bool| {
        let width = area.width() - if with_rail { rail::WIDTH } else { 0.0 };
        let columns = layout::columns(width, library.tile_size);
        let parts = page.derived.sections().iter().map(|section| part(page, section));
        let width = (width - 2.0 * PAGE_PADDING).max(1.0);
        Layout::new((width, page.state.added.heads), columns, heading, parts)
    };
    let layout = lay(false);
    if layout.height() + WALL_TOP > area.height() { (lay(true), true) } else { (layout, false) }
}
