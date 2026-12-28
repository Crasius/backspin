//! The wall: the day groups of the derived order, newest first, each under its heading ("Yesterday"
//! and "16 clips"), the day's best clip as its 2x2 hero when General > Library keeps that on, in a
//! scroll area that draws only what its view shows (virtualised: a library of thousands of clips
//! costs one screen of tiles per frame), the skeleton before the first scan, and the states when
//! there is no tile.
//!
//! Scrolled down, the sticky day line (44 high, the frame colour at .94 over the tiles, a line
//! under it) names the day at the view's top; the pictures under it show through its .06, though
//! nothing under it takes the pointer. The date rail (`super::rail`) replaces the scroll gutter
//! while the wall is taller than its view.
//!
//! Past the end (`layout::Ends`): a wall taller than its view holds room below its last row, so
//! the wheel scrolls that row up into the view's top third and the window's bottom gets air. The
//! rail and every jump measure the tiles alone; the rail's thumb rests at its bottom in the room.
//!
//! The scroll anchor (US-04): while the user is scrolled down, the first tile in view keeps its
//! place on screen when the library or the width changes, and new clips that would stand before the
//! last tile in view wait outside the order ([`GridState::hold`], the derived view's Arrivals), so
//! no tile in view moves for them, whatever their count. At the top the wall stays at the top, so a
//! new clip shows. A new filter or search starts at the top. A day's hero stays put while its day
//! is in view, except for a new clip that ranks best (`hero`).
//!
//! Each frame the tiles in view ask for their pictures in drawing order, then the row below
//! (`crate::thumbs`).
//!
//! The tile size (General > Library > Tile size) sets the column rule (`layout::columns`);
//! Ctrl+wheel and Ctrl+Plus/Minus/0 over the wall step it (`tile_size`). The new size shows in the
//! same frame, and the first tile in view stays in view: the scroll anchor above moves for a new
//! size as for a new width.
//!
//! The tile under the pointer counts as hovered only in a frame the wall did not scroll (US-01): a
//! tile the wheel carries under a still pointer was not chosen, so its rest starts once the wall
//! stands. Before, a scroll through the wall loaded clip after clip ahead and opened their
//! previews: the 204 cards of the memory tour ended with 1.7 GB of private bytes and 1.2 GB of
//! video memory. A scrolled frame asks for one more: a wheel's last step reaches the wall in the
//! last frame egui's input asks for, and the frame after it is the first that finds the wall
//! standing and starts the rest.

mod heading;
mod hero;
mod line;
mod tile_size;

use std::collections::{HashMap, HashSet};

use bsp_i18n::t;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::settings::HoverPreview as Mode;
use bsp_model::settings::{LibrarySettings, TileSize};
use bsp_model::time::TimeSpan;
use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Context, Id, Margin, Pos2, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::feedback::skeleton::{self, Loading};

use super::card;
use super::card::answer::answer;
use super::hover::overlay;
use super::layout::{self, Layout};
use super::menu;
use super::tile::{self, Chosen, Tile};
use super::{PAGE_PADDING, Page, View, rail, states};
use crate::logic::filter::Filter;
use crate::logic::words::Day;
use crate::thumbs::Thumb;
pub(super) use line::reveal as reveal_in_line;

/// The wall's padding at its top (`padding: 6px 20px 0`).
const WALL_TOP: f32 = 6.0;
/// The sticky day line (44 high, the words 12 under its top, the frame at .94).
const BAND_HEIGHT: f32 = 44.0;
/// The skeleton's rows, and its heading bar's width: about "Yesterday" (our own numbers).
const SKELETON_ROWS: usize = 2;
const SKELETON_HEADING_WIDTH: f32 = 120.0;
/// A smaller change of the scroll offset between two frames is no scroll (module doc): half a
/// point, below what moves a tile on screen.
const SCROLL_STILL: f32 = 0.5;

/// A tile the last frame drew and where: what the walkthroughs measure. `clip` is `None` for a
/// skeleton tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnCard {
    pub clip: Option<ClipId>,
    pub rect: Rect,
    /// The day's best clip, drawn 2x2.
    pub is_hero: bool,
    /// The picture shows as the blurred stand-in.
    pub is_blurred: bool,
    /// The tile carries the accent ring of the clip opened last.
    pub is_opened: bool,
}

/// What the wall keeps between frames.
#[derive(Default)]
pub(crate) struct GridState {
    anchor: Option<Anchor>,
    /// Where the lines of the matches stand (`line`).
    lines: line::Lines,
    /// The filter, library and matches version, width and tile size the last frame laid out.
    laid_out: Option<(Filter, (u64, u64), u32, TileSize)>,
    pub drawn: Vec<DrawnCard>,
    /// An offset the rail, Back to today or the panel's steps asked for.
    jump: Option<f32>,
    /// A clip to bring into view (the panel's Previous and Next).
    pub reveal: Option<ClipId>,
    /// Each day's hero and the days in view last frame (`hero`).
    heroes: HashMap<Day, hero::Hero>,
    in_view: HashSet<Day>,
    /// The scroll offset and the view's height last frame.
    offset: f32,
    view: f32,
    /// A tile's menu stood open last frame: Escape is the menu's, not the selection's.
    pub has_menu: bool,
    /// Ctrl+wheel not yet a whole tile size step (`super::tile_size`).
    resize: tile_size::Pending,
}

impl GridState {
    /// The last tile in view while the user is scrolled down: arrivals before it wait (module doc).
    /// `None` at the top.
    pub(crate) fn hold(&self) -> Option<ClipId> {
        self.anchor.and(self.drawn.last().and_then(|tile| tile.clip))
    }
}

/// The tile that holds the scroll position, and its top's distance below the view's top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Anchor {
    clip: ClipId,
    below_top: f32,
}

/// Draws the wall, its skeleton or its state into `ui`; the tile under the pointer (or under
/// the overlay the pointer is on).
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) -> Option<ClipId> {
    let has_focus = tile_size::tile_has_focus(ui.ctx(), &page.state.grid.drawn);
    page.state.grid.drawn.clear();
    page.state.grid.has_menu = false;
    let area = ui.available_rect_before_wrap();
    if !page.model.is_scanned() {
        page.state.rail.set_shown(false);
        skeleton(ui, page, area, view.library);
        return None;
    }
    if page.derived.order().is_empty() {
        page.state.rail.set_shown(false);
        page.state.overlay.close();
        states::show(ui, page, view);
        return None;
    }
    tile_size::resize(ui, page, view, (area, has_focus));
    hero::pick(page, view.library.best_clip_big);
    let (layout, has_rail) = lay_out(ui.ctx(), page, area, view.library);
    page.state.rail.set_shown(has_rail);
    let wall = if has_rail { area.with_max_x(area.right() - rail::WIDTH) } else { area };
    let width = wall.width();
    let size = view.library.tile_size;
    let (ends, tiles_height) = ends(&layout, wall.height());
    let mut scroll = ScrollArea::vertical()
        .id_salt("library wall")
        .auto_shrink([false, false])
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .content_margin(margin());
    let wheeled = overlay::wheel(ui.ctx(), &page.state.overlay, page.state.grid.offset);
    if let Some(offset) = scroll_to(ui.ctx(), page, &layout, (width, size, ends.end)).or(wheeled) {
        scroll = scroll.vertical_scroll_offset(offset);
    }
    let mut hovered = None;
    let mut offset = 0.0;
    let output = ui_widgets::within(ui, wall, |ui| {
        scroll.show_viewport(ui, |ui, viewport| {
            offset = viewport.top().max(0.0);
            ui.set_min_height(tiles_height);
            // The tiles are one grid a screen reader knows several can be selected in.
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(Role::Grid);
                node.set_label(t!("wall.name"));
                node.set_multiselectable();
            });
            // Under the sticky day line nothing takes the pointer: the tiles are cut off there,
            // and only their pictures are painted under it (module doc).
            let band = (viewport.top() > 0.0).then(|| {
                let full = ui.clip_rect();
                let band = full.with_max_y(full.top() + BAND_HEIGHT);
                ui.set_clip_rect(full.with_min_y(band.bottom()));
                band
            });
            let origin = ui.max_rect().min;
            hovered = draw(ui, page, view, &layout, (origin, viewport, band));
            page.state.grid.anchor = anchor(page, &layout, viewport.top());
        })
    });
    let has_scrolled = (offset - page.state.grid.offset).abs() >= SCROLL_STILL;
    page.state.grid.offset = offset;
    page.state.grid.view = output.inner_rect.height();
    if offset > 0.0 {
        heading::band(ui, wall, page, layout.day_at(offset));
    }
    if has_rail {
        rail_beside(
            ui,
            page,
            (&layout, area.with_min_x(wall.right() - rail::BORDER)),
            rail::Place { offset, range: ends.end },
        );
    }
    if offset > output.inner_rect.height()
        && rail::back_to_today(ui, area.center().x, area.bottom())
    {
        jump(ui.ctx(), page, 0.0);
    }
    if has_scrolled {
        // The next frame sees whether the wall stands (module doc).
        ui.ctx().request_repaint();
        return None;
    }
    let pointer = ui.ctx().pointer_hover_pos();
    hovered.or_else(|| page.state.overlay.pointed(pointer))
}

/// The headings of a wall with heroes or without, and of one with matches (`layout::Headings`).
fn headings(has_heroes: bool, has_matches: bool) -> layout::Headings {
    if has_matches {
        return layout::Headings { line: card::portrait::SIDE, pad: layout::PLAIN_PAD };
    }
    let pad = if has_heroes { layout::HEADING_PAD } else { layout::PLAIN_PAD };
    layout::Headings { line: layout::line_box(TypeRole::Heading.size()), pad }
}

/// The wall's layout in `area` and whether it needs the date rail: laid out without the rail
/// first, and again beside it when the wall is taller than its view.
fn lay_out(ctx: &Context, page: &Page<'_>, area: Rect, library: LibrarySettings) -> (Layout, bool) {
    let has_matches = page.derived.sections().iter().any(|section| section.group.is_some());
    let heading = headings(library.best_clip_big, has_matches);
    let lay = |with_rail: bool, is_final: bool| {
        let width = area.width() - if with_rail { rail::WIDTH } else { 0.0 };
        let columns = layout::columns(width, library.tile_size);
        let days = page.derived.sections().iter().map(|section| layout::Day {
            count: section.range.len(),
            // A day with a hero is one section (`hero::pick`).
            hero: page.state.grid.heroes.get(&section.day).and_then(|hero| {
                hero::place(page.model, page.derived, section.range.clone(), hero.clip)
            }),
            line: section.group.as_ref().filter(|_| library.match_line).map(|group| {
                // The first try only measures the height, which no line's place changes.
                let size = (section.range.len(), columns);
                if is_final { page.state.grid.lines.at(ctx, group, size) } else { 0.0 }
            }),
        });
        Layout::new((width - 2.0 * PAGE_PADDING).max(1.0), columns, heading, days)
    };
    let has_rail = lay(false, false).height() + WALL_TOP > area.height();
    (lay(has_rail, true), has_rail)
}

/// The date rail in `rect` beside the wall at `place`; a jump it asks for.
fn rail_beside(
    ui: &mut Ui,
    page: &mut Page<'_>,
    (layout, rect): (&Layout, Rect),
    place: rail::Place,
) {
    let today = page.today;
    let asked = ui_widgets::within(ui, rect, |ui| {
        rail::show(ui, rect, (layout, page.derived.sections(), today), place)
    });
    page.state.rail.set_drawn(asked.drawn);
    if let Some(to) = asked.offset {
        jump(ui.ctx(), page, to);
    }
}

/// The wall's margin: the padding at the sides, 6 at the top; the bottom keeps the padding so
/// the last row does not touch the window's edge (our own).
fn margin() -> Margin {
    let side = super::side(PAGE_PADDING);
    Margin { left: side, right: side, top: super::side(WALL_TOP), bottom: side }
}

/// How far the wall of `layout` scrolls in a view `view` high (module doc, Past the end), and the
/// height its scroll content holds inside the margin for that.
fn ends(layout: &Layout, view: f32) -> (layout::Ends, f32) {
    let margin = margin();
    let (top, bottom) = (f32::from(margin.top), f32::from(margin.bottom));
    let ends = layout::Ends::of(top + layout.height() + bottom, top + layout.last_row_top(), view);
    (ends, ends.height - top - bottom)
}

/// Scrolls the wall to `offset` next frame.
fn jump(ctx: &Context, page: &mut Page<'_>, offset: f32) {
    page.state.grid.jump = Some(offset.max(0.0));
    ctx.request_repaint();
}

/// The offset to scroll to this frame: an asked jump, the top after a filter change, the anchor's
/// new place after the library, the width or the tile size changed, a clip the panel stepped to
/// when it is out of view (no further than `end`, the room past it is the user's), else none (the
/// user's own scrolling).
fn scroll_to(
    ctx: &Context,
    page: &mut Page<'_>,
    layout: &Layout,
    (width, size, end): (f32, TileSize, f32),
) -> Option<f32> {
    if let Some(offset) = page.state.grid.jump.take() {
        page.state.grid.anchor = None;
        return Some(offset);
    }
    let now = (
        page.filter.clone(),
        (page.model.version(), page.derived.groups_version()),
        width.to_bits(),
        size,
    );
    if let Some(clip) = page.state.grid.reveal.take()
        && let Some(place) = place_of(page, clip)
        && let Some((rect, _)) = layout.tile_rect(place, Pos2::ZERO)
    {
        line::reveal(ctx, page, layout, place);
        let (top, view) = (page.state.grid.offset, page.state.grid.view);
        let shown_top = top + BAND_HEIGHT;
        if rect.top() + WALL_TOP < shown_top || rect.bottom() + WALL_TOP > top + view {
            let to = rect.top() + WALL_TOP - BAND_HEIGHT - layout::HEADING_PAD;
            page.state.grid.laid_out = Some(now);
            return Some(to.min(end).max(0.0));
        }
        // A filter changed with it (the match history's way here) starts no wall at the top.
        if page.state.grid.laid_out.as_ref().is_some_and(|before| before.0 != now.0) {
            page.state.grid.laid_out = Some(now);
            return None;
        }
    }
    let before = page.state.grid.laid_out.replace(now.clone())?;
    if before.0 != now.0 {
        page.state.grid.anchor = None;
        return Some(0.0);
    }
    if (before.1, before.2, before.3) == (now.1, now.2, now.3) {
        return None;
    }
    let anchor = page.state.grid.anchor?;
    let place = place_of(page, anchor.clip)?;
    layout.top_of(place).map(|top| (top - anchor.below_top).max(0.0))
}

fn place_of(page: &Page<'_>, clip: ClipId) -> Option<usize> {
    let shown = page.model.shown();
    page.derived
        .order()
        .iter()
        .position(|&index| shown.get(index).is_some_and(|entry| entry.id == clip))
}

/// The clip at `place` of the wall's order.
pub(super) fn clip_at(page: &Page<'_>, place: usize) -> Option<ClipId> {
    let index = *page.derived.order().get(place)?;
    Some(page.model.shown().get(index)?.id)
}

/// The clips as the wall reads them ([`Layout::reading_order`]): the order a range runs in.
pub(super) fn reading_order(page: &Page<'_>, layout: &Layout) -> Vec<ClipId> {
    layout.reading_order().filter_map(|place| clip_at(page, place)).collect()
}

/// The first tile in view while scrolled down; none at the top.
fn anchor(page: &Page<'_>, layout: &Layout, top: f32) -> Option<Anchor> {
    if top <= 0.0 {
        return None;
    }
    let place = layout.first_below(top)?;
    Some(Anchor { clip: clip_at(page, place)?, below_top: layout.top_of(place)? - top })
}

/// The wall's visible part: the scroll area's clip, never past the wall's own sides, so a hover
/// overlay stays off the collections rail beside it; above and below it may grow over the clip's
/// edge.
fn visible_wall(ui: &Ui) -> Rect {
    let (clip, own) = (ui.clip_rect(), ui.max_rect());
    Rect::from_min_max(
        pos2(clip.left().max(own.left()), clip.top()),
        pos2(clip.right().min(own.right()), clip.bottom()),
    )
}

/// Draws the heading of `section`, with the arrows of a line that holds more than it shows; whether
/// the section is a match, and where its line shows while more than that of its tiles, `drawn`, are
/// on their way through it.
fn draw_heading(
    ui: &mut Ui,
    page: &mut Page<'_>,
    layout: &Layout,
    (section, drawn, origin): (usize, usize, Pos2),
    in_view: &mut HashSet<Day>,
) -> (bool, Option<Rect>) {
    let Some(day) = page.derived.sections().get(section) else { return (false, None) };
    let is_match = day.group.is_some();
    let width = ui.max_rect().width();
    let is_line = is_match && page.state.library.match_line;
    let shown = Rect::everything_right_of(origin.x).with_max_x(origin.x + width);
    let cut = (is_line && drawn > layout.columns()).then_some(shown);
    let Some(rect) = layout.heading_rect(section, origin, width) else { return (is_match, cut) };
    let overflows = is_line && day.range.len() > layout.columns();
    let room = if overflows { line::ARROWS } else { 0.0 };
    heading::show(ui, rect.with_max_x(rect.right() - room), section, day);
    in_view.insert(day.day);
    if overflows {
        let top = rect.bottom() + layout::BLOCK_GAP;
        let row = vec2(rect.width(), layout.tile_size().y);
        let row = Rect::from_min_size(pos2(rect.left(), top), row);
        line::controls(ui, page, section, (rect, row, layout.columns()));
    }
    (is_match, cut)
}

/// Draws the headings and tiles in `viewport`, the pictures under the sticky day line `band`,
/// and asks for the next row's pictures; the tile under the pointer.
fn draw(
    ui: &mut Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    layout: &Layout,
    (origin, viewport, band): (Pos2, Rect, Option<Rect>),
) -> Option<ClipId> {
    let ctx = ui.ctx().clone();
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
    let ppp = ctx.pixels_per_point();
    let loading = Loading { id: Id::unique("library pictures"), generation: page.model.version() };
    let (wall, mut hovered, mut overlay_tile) = (visible_wall(ui), None, None);
    let mut in_view = HashSet::new();
    let has_panel = page.state.details.is_open();
    let overlay_clip = page.state.overlay.clip();
    // The overlay stays only while the pointer is still on its tile or on it this frame.
    let pointer = ctx.pointer_hover_pos();
    let overlay_pointed = page.state.overlay.pointed(pointer);
    let (selected, many) = (card::answer::selected(page), card::answer::many(page));
    for (section, places) in layout.visible(viewport.y_range()) {
        let of = (section, places.len(), origin);
        let (is_match, cut) = draw_heading(ui, page, layout, of, &mut in_view);
        // A line on its way cuts the tiles at its ends; at rest a tile keeps the room around it.
        let clip = ui.clip_rect();
        let cut = cut.unwrap_or(Rect::EVERYTHING);
        ui.set_clip_rect(clip.intersect(cut));
        for place in places {
            let (Some((rect, is_hero)), Some(&index)) =
                (layout.tile_rect(place, origin), page.derived.order().get(place))
            else {
                continue;
            };
            let (Some(entry), Some(texts)) =
                (page.model.shown().get(index), page.derived.texts(index))
            else {
                continue;
            };
            let pixels_wide = rect.width() * ppp;
            let thumb =
                page.thumbs.thumb(entry, page.model.is_here(entry.id), pixels_wide, pass, now);
            if let Some(band) = band {
                under_band(ui, band.intersect(cut).intersect(rect), rect, (thumb, loading));
            }
            let mark = card::mark(page.model, entry, view.copies, now).under(is_match);
            let is_long =
                rests_long(page, view, (entry.id, &mark), (pointer, overlay_pointed, rect));
            let tile = Tile {
                entry,
                texts,
                rect,
                is_hero,
                thumb,
                loading,
                is_pending: page.model.is_pending(entry.id),
                is_opened: page.state.opened == Some(entry.id),
                is_shown: page.state.details.shown() == Some(entry.id),
                has_panel,
                has_overlay: is_long && overlay_clip == Some(entry.id),
                chosen: chosen(page, entry.id),
                mark: &mark,
                copies: view.copies,
                many: card::answer::many_of(page, entry.id, many),
                joined: card::answer::joined(page, entry.id, &selected),
                offered: (view.exports, view.recordings),
            };
            let out = tile::show(ui, &tile);
            page.state.grid.drawn.push(DrawnCard {
                clip: Some(entry.id),
                rect,
                is_hero,
                is_blurred: super::picture::is_blurred(thumb, rect),
                is_opened: tile.is_opened,
            });
            if out.is_hovered {
                hovered = Some(entry.id);
            }
            if is_long && !out.is_menu_open {
                overlay_tile = Some((place, rect, thumb));
            }
            card::answer::respond(&ctx, page, view, (entry.id, place), (&out, layout));
        }
        ui.set_clip_rect(clip);
    }
    page.state.grid.in_view = in_view;
    show_overlay(ui, page, view, (overlay_tile, wall), layout);
    prefetch(page, layout, viewport, ppp);
    hovered
}

/// Whether the pointer rested long enough on the tile of `clip` at `rect` (or its overlay) for the
/// overlay to grow. A clip only on a copy grows it too: the app's preview streams its cut from the
/// copy (the gate here once kept the overlay shut for cloud clips). Never for one whose copy cannot
/// be reached.
fn rests_long(
    page: &Page<'_>,
    view: &View<'_>,
    (clip, mark): (ClipId, &card::Mark),
    (pointer, overlay_pointed, rect): (Option<Pos2>, Option<ClipId>, Rect),
) -> bool {
    let stays = pointer.is_some_and(|at| rect.contains(at)) || overlay_pointed == Some(clip);
    stays
        && mark.plays()
        && page.state.rest.is_long_on(clip)
        && view.library.hover_preview != Mode::Off
}

/// The part `shown` of the picture of the tile at `rect` that lies under the sticky day line, which
/// shows it through its .06.
fn under_band(ui: &mut Ui, shown: Rect, rect: Rect, (thumb, loading): (Thumb, Loading)) {
    if !shown.is_positive() {
        return;
    }
    let mut under = ui.new_child(UiBuilder::new().max_rect(rect));
    under.set_clip_rect(shown);
    super::picture::paint(&under, rect, thumb, loading);
}

/// Asks for the pictures of the row below `viewport`, after every tile drawn.
fn prefetch(page: &mut Page<'_>, layout: &Layout, viewport: Rect, ppp: f32) {
    let pixels_wide = layout.tile_size().x * ppp;
    for place in layout.row_after(viewport.y_range()) {
        let entry =
            page.derived.order().get(place).and_then(|&index| page.model.shown().get(index));
        if let Some(entry) = entry {
            page.thumbs.prefetch(entry, page.model.is_here(entry.id), pixels_wide);
        }
    }
}

/// The overlay of the tile the pointer rested on long enough, or none; what the user asks of it is
/// asked of its tile.
fn show_overlay(
    ui: &Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (rested, wall): (Option<(usize, Rect, Thumb)>, Rect),
    layout: &Layout,
) {
    let Some((place, rect, thumb)) = rested else {
        page.state.overlay.close();
        return;
    };
    let Some(entry) = page.derived.order().get(place).and_then(|&i| page.model.shown().get(i))
    else {
        page.state.overlay.close();
        return;
    };
    let title = page
        .derived
        .order()
        .get(place)
        .and_then(|&index| page.derived.texts(index))
        .map(|texts| texts.title.clone())
        .unwrap_or_default();
    let mode = view.library.hover_preview;
    let response = overlay::show(
        ui,
        &mut page.state.overlay,
        (entry, &title, thumb),
        (rect, wall),
        (mode, view.preview.as_deref_mut()),
    );
    let clip = entry.id;
    let many = card::answer::many_of(page, clip, card::answer::many(page));
    // The overlay grows only from a clip whose video is here.
    let about = menu::Facts {
        clip,
        is_favourite: entry.sidecar.favourite,
        is_pending: page.model.is_pending(clip),
        is_here: true,
        is_blocked: false,
        is_recording: entry.sidecar.kind == ClipKind::Recording,
        is_selected: page.state.selection.contains(clip),
        many,
        copies: view.copies,
        joined: &card::answer::joined_of(page, clip),
        export: card::answer::export_of((view.exports, view.recordings), entry, many),
    };
    if response.drag_started() {
        card::answer::drag(ui.ctx(), page, clip);
    }
    let has_panel = page.state.details.is_open();
    if let Some(ask) = tile::on_overlay(ui, &response, &about, (chosen(page, clip), has_panel)) {
        answer(ui.ctx(), page, view, (clip, place), ask, layout);
    }
}

/// Where `clip` stands in the multi-selection.
fn chosen(page: &Page<'_>, clip: ClipId) -> Chosen {
    if page.state.selection.contains(clip) {
        Chosen::Selected
    } else if page.state.selection.is_empty() {
        Chosen::Idle
    } else {
        Chosen::Selecting
    }
}

/// The skeleton of the wall before the first scan: one heading and two rows of tiles with the
/// loaded wall's geometry, the first one big while heroes are on (a newest day of at least three
/// clips), so nothing moves when the clips arrive (UL-07).
fn skeleton(ui: &mut Ui, page: &mut Page<'_>, area: Rect, library: LibrarySettings) {
    let has_hero = library.best_clip_big;
    let heading = headings(has_hero, false);
    let columns = layout::columns(area.width(), library.tile_size);
    let count = if has_hero { 1 + 2 * (columns - 2) } else { columns * SKELETON_ROWS };
    let day = layout::Day { count, hero: has_hero.then_some(0), line: None };
    let wall = Layout::new((area.width() - 2.0 * PAGE_PADDING).max(1.0), columns, heading, [day]);
    let loading = Loading { id: Id::unique("library scan"), generation: 0 };
    let origin = area.min + vec2(PAGE_PADDING, WALL_TOP);
    if let Some(rect) = wall.heading_rect(0, origin, SKELETON_HEADING_WIDTH) {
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

/// The moment the overlay's preview showed last frame, for the walkthroughs.
pub(crate) fn preview_at(
    page_state: &super::ViewState,
) -> Option<(ClipId, Rect, Option<TimeSpan>)> {
    let (rect, at) = page_state.overlay.drawn()?;
    Some((page_state.overlay.clip()?, rect, at))
}
