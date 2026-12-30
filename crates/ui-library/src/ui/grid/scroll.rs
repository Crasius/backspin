//! Where the wall stands: how far it scrolls, and the clip that keeps its place.
//!
//! Past the end (`layout::Ends`): a wall taller than its view holds room below its last row, so
//! the wheel scrolls that row up into the view's top third and the window's bottom gets air. The
//! rail and every jump measure the tiles alone; the rail's thumb rests at its bottom in the room.
//!
//! The scroll anchor (US-04): while the user is scrolled down, the first tile in view keeps its
//! place on screen when the library or the width changes, and new clips that would stand before the
//! last tile in view wait outside the order ([`super::GridState::hold`], the derived view's
//! Arrivals), so no tile in view moves for them, whatever their count. At the top the wall stays at
//! the top, so a new clip shows. A new filter or search starts at the top.
//!
//! On a wall with groups nothing moves at all while the user's hand is on a clip
//! ([`super::GridState::hand`]), and when groups change, the tile that keeps its place is the one
//! under the pointer, else the one with the keyboard, else the first.

use bsp_model::ids::ClipId;
use bsp_model::settings::TileSize;
use egui::{Context, Margin, Pos2};

use super::super::layout::{self, Layout};
use super::super::{self as ui, PAGE_PADDING, Page};
use super::headings::BAND_HEIGHT;
use super::{WALL_TOP, clip_at};

/// The tile that holds the scroll position, and its top's distance below the view's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    clip: ClipId,
    below_top: f32,
}

/// The wall's margin: the padding at the sides, 6 at the top; the bottom keeps the padding so
/// the last row does not touch the window's edge (our own).
pub(super) fn margin() -> Margin {
    let side = ui::side(PAGE_PADDING);
    Margin { left: side, right: side, top: ui::side(WALL_TOP), bottom: side }
}

/// How far the wall of `layout` scrolls in a view `view` high (module doc, Past the end), and the
/// height its scroll content holds inside the margin for that.
pub(super) fn ends(layout: &Layout, view: f32) -> (layout::Ends, f32) {
    let margin = margin();
    let (top, bottom) = (f32::from(margin.top), f32::from(margin.bottom));
    let ends = layout::Ends::of(top + layout.height() + bottom, top + layout.last_row_top(), view);
    (ends, ends.height - top - bottom)
}

/// Scrolls the wall to `offset` next frame.
pub(super) fn jump(ctx: &Context, page: &mut Page<'_>, offset: f32) {
    page.state.grid.jump = Some(offset.max(0.0));
    ctx.request_repaint();
}

/// The offset to scroll to this frame: an asked jump, the top after a filter change, the anchor's
/// new place after the library, the width or the tile size changed, a clip the panel stepped to
/// when it is out of view (no further than `end`, the room past it is the user's), else none (the
/// user's own scrolling).
pub(super) fn scroll_to(
    page: &mut Page<'_>,
    layout: &Layout,
    (width, size, end): (f32, TileSize, f32),
) -> Option<f32> {
    if let Some(offset) = page.state.grid.jump.take() {
        page.state.grid.anchor = None;
        return Some(offset);
    }
    if let Some(clip) = page.state.grid.reveal.take()
        && let Some(place) = page.derived.place(clip)
        && let Some((rect, _)) = layout.tile_rect(place, Pos2::ZERO)
    {
        let (top, view) = (page.state.grid.offset, page.state.grid.view);
        let shown_top = top + BAND_HEIGHT;
        if rect.top() + WALL_TOP < shown_top || rect.bottom() + WALL_TOP > top + view {
            let to = rect.top() + WALL_TOP - BAND_HEIGHT - layout::HEADING_PAD;
            return Some(to.min(end).max(0.0));
        }
    }
    let heights = page.state.added.walls.heights_version();
    let laid = (page.derived.arranged(), heights, width.to_bits(), size);
    let before = page.state.grid.laid_out.replace((page.filter.clone(), laid))?;
    if before.0 != *page.filter {
        page.state.grid.anchor = None;
        return Some(0.0);
    }
    if before.1 == laid {
        return None;
    }
    let anchor = page.state.grid.anchor?;
    let place = page.derived.place(anchor.clip)?;
    layout.top_of(place).map(|top| (top - anchor.below_top).max(0.0))
}

/// The tile that keeps its place while the wall is scrolled down: the one the user's hand is on
/// (`held`), else the first in view; none at the top.
pub(super) fn anchor(
    page: &Page<'_>,
    layout: &Layout,
    top: f32,
    held: Option<ClipId>,
) -> Option<Anchor> {
    if top <= 0.0 {
        return None;
    }
    let place =
        held.and_then(|clip| page.derived.place(clip)).or_else(|| layout.first_below(top))?;
    Some(Anchor { clip: clip_at(page, place)?, below_top: layout.top_of(place)? - top })
}
