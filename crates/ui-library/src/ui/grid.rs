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
//! new clip shows, except while the user's hand is on a clip ([`GridState::hand`]): then nothing
//! moves at all. When groups change, the tile that keeps its place is the one under the pointer,
//! else the one with the keyboard, else the first. A new filter or search starts at the top. A day's hero stays put while its day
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

mod hero;
mod slide;
mod tile_size;

use std::collections::{HashMap, HashSet};

use backspin_contract::place::Place;
use bsp_i18n::t;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::settings::HoverPreview as Mode;
use bsp_model::settings::{LibrarySettings, TileSize};
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Context, Id, Margin, Pos2, Rect, Response, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::feedback::skeleton::{self, Loading};

use super::added::heading::Said;
use super::card;
use super::card::answer::answer;
use super::hover::overlay;
use super::layout::{self, Layout};
use super::menu;
use super::tile::{self, Chosen, Tile};
use super::{PAGE_PADDING, Page, View, added, rail, states};
use crate::logic::Model;
use crate::logic::derived::{ClipTexts, Derived, Hold, Section};
use crate::logic::filter::Filter;
use crate::logic::groups::{Group, Over};
use crate::logic::words::{self, Day};
use crate::thumbs::Thumb;

/// The wall's padding at its top (`padding: 6px 20px 0`).
const WALL_TOP: f32 = 6.0;
/// The sticky day line (44 high, the words 12 under its top, the frame at .94).
const BAND_HEIGHT: f32 = 44.0;
const BAND_TOP: f32 = 12.0;
const BAND_ALPHA: f32 = 0.94;
/// Between a heading's name and its count (`gap: 10px`).
const HEADING_GAP: f32 = tokens::GAP_10;
/// Where a line's baseline sits in its height, for Inter (ascent over line height, about).
const BASELINE_SHARE: f32 = 0.8;
/// What a group's own heading takes until the first one was measured.
const OWN_HEIGHT: f32 = 56.0;
/// The room a tile's ring takes beside it.
const RING_ROOM: f32 = tokens::RING_WIDTH;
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
    /// What the last frame laid out: the filter, then everything a tile's place hangs on.
    laid_out: Option<(Filter, Laid)>,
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
    /// The tile under the pointer last frame, and whether the wall scrolled.
    pointed: Option<ClipId>,
    has_scrolled: bool,
    /// How far each group in one line is slid, by its name (`added::walls::name_of`), and where
    /// its arrows send it.
    slid: HashMap<u64, f32>,
    sliding: HashMap<u64, f32>,
}

/// What the tiles' places hang on: the order's version and that of the headings' heights, the
/// width and the tile size.
type Laid = (u64, u64, u32, TileSize);

/// Where the user's hand is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hand {
    Free,
    /// On a clip, with the pointer or the keyboard: it keeps its place.
    OnClip,
    /// Dragging, scrolling or in a menu: nothing moves.
    Busy,
}

impl GridState {
    /// Other clips stand on the wall from now on: it starts at the top.
    pub(super) fn start_at_top(&mut self) {
        self.anchor = None;
        self.jump = Some(0.0);
    }

    /// Which arrivals wait (module doc): all while the user's `hand` is on the wall; those before
    /// the last tile in view while it is scrolled down.
    pub(crate) fn hold(&self, hand: Hand) -> Hold {
        if hand != Hand::Free {
            return Hold::All;
        }
        let last = self.anchor.and(self.drawn.last().and_then(|tile| tile.clip));
        last.map_or(Hold::None, Hold::Before)
    }

    /// Where the user's hand is on the wall. `has_pointer_come` as in [`View`]: a pointer the
    /// window came to lie under holds nothing, nor does a window behind another one.
    pub(crate) fn hand(&self, ctx: &Context, has_pointer_come: bool) -> Hand {
        if self.has_menu || self.has_scrolled || egui::DragAndDrop::has_any_payload(ctx) {
            return Hand::Busy;
        }
        let is_pointed = self.pointed.is_some() && has_pointer_come;
        let is_walked = ui_widgets::focus::is_visible(ctx) && self.focused(ctx).is_some();
        let is_ours = ctx.input(|input| input.focused);
        if is_ours && (is_pointed || is_walked) { Hand::OnClip } else { Hand::Free }
    }

    /// The tile in view with the keyboard. By the tiles' ids, not by `Context::read_response` of the
    /// focused widget: that response of a widget which took the focus this frame and is not drawn
    /// yet loses it the focus (the rail's in-place rename of a new collection did).
    pub(super) fn focused(&self, ctx: &Context) -> Option<ClipId> {
        let focused = ctx.memory(egui::Memory::focused)?;
        let mut clips = self.drawn.iter().filter_map(|tile| tile.clip);
        clips.find(|clip| tile::tile_id(*clip) == focused)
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
    let focused = page.state.grid.focused(ui.ctx());
    let has_focus = focused.is_some();
    page.state.grid.drawn.clear();
    page.state.grid.has_menu = false;
    let area = ui.available_rect_before_wrap();
    if !page.model.is_scanned() {
        page.state.rail.set_shown(false);
        skeleton(ui, page, area, view.library);
        return None;
    }
    if page.derived.order().is_empty() {
        nothing(ui, page, view, area);
        return None;
    }
    tile_size::resize(ui, page, view, (area, has_focus));
    hero::pick(page, view.library.best_clip_big);
    let (layout, has_rail) = lay_out(page, area, view.library);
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
    if let Some(offset) = scroll_to(page, &layout, (width, size, ends.end)).or(wheeled) {
        scroll = scroll.vertical_scroll_offset(offset);
    }
    let mut hovered = None;
    let mut offset = 0.0;
    let output = ui_widgets::within(ui, wall, |ui| {
        scroll.show_viewport(ui, |ui, viewport| {
            offset = viewport.top().max(0.0);
            ui.set_min_height(tiles_height);
            hovered = inside(ui, page, view, &layout, (viewport, focused));
        })
    });
    let has_scrolled = (offset - page.state.grid.offset).abs() >= SCROLL_STILL;
    page.state.grid.offset = offset;
    page.state.grid.has_scrolled = has_scrolled;
    page.state.grid.view = output.inner_rect.height();
    if offset > 0.0 {
        band(ui, wall, page, layout.section_at(offset));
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
    let hovered = hovered.or_else(|| page.state.overlay.pointed(pointer));
    page.state.grid.pointed = hovered;
    hovered
}

/// The day headings of a wall with heroes or without (`layout::Headings`).
fn headings(has_heroes: bool) -> layout::Headings {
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
fn lay_out(page: &Page<'_>, area: Rect, library: LibrarySettings) -> (Layout, bool) {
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
    page: &mut Page<'_>,
    layout: &Layout,
    (width, size, end): (f32, TileSize, f32),
) -> Option<f32> {
    if let Some(offset) = page.state.grid.jump.take() {
        page.state.grid.anchor = None;
        return Some(offset);
    }
    if let Some(clip) = page.state.grid.reveal.take()
        && let Some(place) = place_of(page, clip)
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

/// The tile that keeps its place while the wall is scrolled down: the one the user's hand is on
/// (`held`), else the first in view; none at the top.
fn anchor(page: &Page<'_>, layout: &Layout, top: f32, held: Option<ClipId>) -> Option<Anchor> {
    if top <= 0.0 {
        return None;
    }
    let place = held.and_then(|clip| place_of(page, clip)).or_else(|| layout.first_below(top))?;
    Some(Anchor { clip: clip_at(page, place)?, below_top: layout.top_of(place)? - top })
}

/// The wall's visible part: the scroll area's clip, never past the wall's own sides, so a hover
/// overlay stays off the rail beside it; above and below it may grow over the clip's
/// edge.
fn visible_wall(ui: &Ui) -> Rect {
    let (clip, own) = (ui.clip_rect(), ui.max_rect());
    Rect::from_min_max(
        pos2(clip.left().max(own.left()), clip.top()),
        pos2(clip.right().min(own.right()), clip.bottom()),
    )
}

/// The wall without a clip to show: the add-ons' heads and why it is empty.
fn nothing(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>, area: Rect) {
    page.state.rail.set_shown(false);
    page.state.overlay.close();
    let top = Rect::from_min_size(
        area.min + vec2(PAGE_PADDING, WALL_TOP),
        vec2((area.width() - 2.0 * PAGE_PADDING).max(1.0), 0.0),
    );
    let heads = added::views::show_heads(ui, top, page, view);
    page.state.added.heads = heads;
    ui.add_space(heads);
    states::show(ui, page, view);
}

/// The scroll area's inside: the add-ons' heads, then the wall as far as `viewport` shows it; the
/// tile under the pointer.
fn inside(
    ui: &mut Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    layout: &Layout,
    (viewport, focused): (Rect, Option<ClipId>),
) -> Option<ClipId> {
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
    let top = Rect::from_min_size(origin, vec2(ui.max_rect().width(), 0.0));
    let heads = added::views::show_heads(ui, top, page, view);
    if (heads - page.state.added.heads).abs() > 0.5 {
        page.state.added.heads = heads;
        ui.ctx().request_repaint();
    }
    let hovered = draw(ui, page, view, layout, (origin, viewport, band));
    let held = hovered.or(focused);
    page.state.grid.anchor = anchor(page, layout, viewport.top(), held);
    hovered
}

/// The clip at `place` of the wall: its index in the shown clips, itself and its words.
fn at_place<'a>(
    (model, derived): (&'a Model, &'a Derived),
    place: usize,
) -> Option<(usize, &'a ClipEntry, &'a ClipTexts)> {
    let index = *derived.order().get(place)?;
    Some((index, model.shown().get(index)?, derived.texts(index)?))
}

/// What the group of the single `clip` at `index` says on its card.
fn single(page: &Page<'_>, index: usize, clip: ClipId) -> Option<Said> {
    let clips = || vec![backspin_contract::clip::ClipId(clip.as_u128())];
    let group = page.derived.single(index)?;
    Some(Said::over(page.places, group, clips, 1))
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
    // The overlay stays only while the pointer is still on its tile or on it this frame.
    let pointer = ctx.pointer_hover_pos();
    let overlay_pointed = page.state.overlay.pointed(pointer);
    let (selected, many) = (card::answer::selected(page), card::answer::many(page));
    ask_cards(page, layout, viewport);
    let mut places = layout.visible(viewport.y_range()).peekable();
    for section in layout.sections_in(viewport.y_range()) {
        in_view.extend(page.derived.sections().get(section).map(|section| section.day));
        own_heading(ui, page, view, (section, layout, origin));
        page.state.grid.has_menu |= headings_of(ui, page, view, (section, layout, origin));
        let over = over(page, section);
        // Clips in one line are cut off at the wall's sides, their rings' width past the tiles.
        let whole = ui.clip_rect();
        let line = layout.line_rect(section, origin).map(|(rect, _)| rect.expand(RING_ROOM));
        ui.set_clip_rect(line.map_or(whole, |line| line.intersect(whole)));
        while let Some(place) = places.next_if(|&place| layout.section_of(place) == Some(section)) {
            let Some((rect, is_hero)) = layout.tile_rect(place, origin) else { continue };
            let Some(own) = at_place((page.model, page.derived), place) else { continue };
            let (index, entry, texts) = own;
            let pixels_wide = rect.width() * ppp;
            let thumb =
                page.thumbs.thumb(entry, page.model.is_here(entry.id), pixels_wide, pass, now);
            if let Some(band) = band {
                under_band(ui, band.intersect(rect), rect, (thumb, loading));
            }
            let mark = card::mark(page.model, entry, view.copies, now);
            let is_long =
                rests_long(page, view, (entry.id, &mark), (pointer, overlay_pointed, rect));
            let single = single(page, index, entry.id);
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
                has_panel: page.state.details.is_open(),
                has_overlay: is_long && page.state.overlay.clip() == Some(entry.id),
                chosen: chosen(page, entry.id),
                mark: &mark,
                copies: view.copies,
                many: card::answer::many_of(page, entry.id, many),
                joined: card::answer::joined(page, entry.id, &selected),
                offered: (view.exports, view.recordings),
                has_input: page.state.input.found == Some(entry.id),
                added: page.places.map(|places| menu::Added { places, model: page.model }),
                face: page.state.added.cards.face(entry, over.as_deref()),
                single: single.as_ref(),
            };
            let out = tile::show(ui, &tile, view.pictures.as_deref_mut());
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
        if line.is_some() {
            slide::show(ui, page, layout, (section, origin));
            ui.set_clip_rect(whole);
        }
    }
    page.state.grid.in_view = in_view;
    show_overlay(ui, page, view, (overlay_tile, wall), layout);
    prefetch(page, layout, viewport, ppp);
    hovered
}

/// The add-on whose heading stands over section `index`.
fn over(page: &Page<'_>, index: usize) -> Option<String> {
    let Over::Group { group, .. } = page.derived.sections().get(index)?.over else { return None };
    Some(page.derived.group_at(group)?.added.addon.clone())
}

/// Asks the add-ons what they say on the cards in `viewport`.
fn ask_cards(page: &mut Page<'_>, layout: &Layout, viewport: Rect) {
    let Some(places) = page.places else { return };
    let (model, order) = (page.model, page.derived.order());
    let in_view = layout.visible(viewport.y_range()).filter_map(|place| {
        let entry = model.shown().get(*order.get(place)?)?;
        Some((entry.id, entry.sidecar.game.as_str()))
    });
    page.state.added.cards.ask(places, model, in_view);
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
        has_input: page.state.input.found == Some(clip) && !entry.sidecar.input_removed,
        is_selected: page.state.selection.contains(clip),
        many,
        copies: view.copies,
        joined: &card::answer::joined_of(page, clip),
        export: card::answer::export_of((view.exports, view.recordings), entry, many),
        added: page.places.map(|places| menu::Added { places, model: page.model }),
    };
    if response.drag_started() {
        card::answer::drag(ui.ctx(), page, clip);
    }
    let has_panel = page.state.details.is_open();
    let (ask, has_opened) =
        tile::on_overlay(ui, &response, &about, (chosen(page, clip), has_panel));
    if has_opened {
        card::answer::opened(ui.ctx(), page, view, clip);
    }
    if let Some(ask) = ask {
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

/// The headings over section `index`: its day's line where it opens a day, and its group's. Whether
/// a menu of theirs stands open.
fn headings_of(
    ui: &Ui,
    page: &Page<'_>,
    view: &mut View<'_>,
    (index, layout, origin): (usize, &Layout, Pos2),
) -> bool {
    let Some(section) = page.derived.sections().get(index) else { return false };
    let mut is_open = false;
    if let Some(rect) = layout.day_rect(index, origin) {
        let day = heading(ui, rect, index, (&section.label, &section.count));
        if section.over == Over::Day {
            is_open |= heading_menu(ui, page, &day, (section, None));
        }
    }
    let Over::Group { group, days } = &section.over else { return is_open };
    let group = page.derived.group_at(*group);
    let (Some(group), Some(rect)) = (group, layout.group_rect(index, origin)) else {
        return is_open;
    };
    let count = section.range.len();
    let said = Said::over(page.places, group, || newest_first(page, section.range.clone()), count);
    if page.filter.game.is_some() && said.heading().single_game_view.is_some() {
        return is_open;
    }
    let game = Some(group.game());
    let words = added::heading::Words {
        addon: &said.added.addon,
        heading: &said.heading(),
        days: days.as_deref(),
        count: &words::clips(count),
        has_menu: page.places.is_some_and(|places| added::menu::has_any(places, Some(&said), game)),
    };
    if let Some(width) = layout.shared_width(index) {
        let y = rect.bottom() + layout::GROUP_GAP / 2.0;
        let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
        ui.painter().hline(rect.left()..=rect.left() + width, y, line);
    }
    let id = Id::unique(("library group", added::walls::name_of(group), section.day));
    let shown = added::heading::show(ui, (id, rect), &words, view.pictures.as_deref_mut());
    if let Some(more) = shown.1.filter(Response::clicked) {
        let below = Response { rect: more.rect, ..shown.0.clone() };
        ui_widgets::controls::menu::toggle_below(ui, &below);
    }
    is_open | (words.has_menu && heading_menu(ui, page, &shown.0, (section, Some(&said))))
}

/// The heading an add-on drew itself over section `index`, on its game's own wall; its height holds
/// for the next frame.
fn own_heading(
    ui: &mut Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (index, layout, origin): (usize, &Layout, Pos2),
) {
    let Some((group, said)) = own_said(page, index) else { return };
    let Some(rect) = layout.group_rect(index, origin) else { return };
    let heading = said.heading();
    let Some(alone) = heading.single_game_view.as_deref() else { return };
    let day = page.derived.sections().get(index).map(|section| section.day);
    let id = Id::unique(("library own heading", added::walls::name_of(&group), day));
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), f32::INFINITY));
    let of = (&*said.added, &said.about);
    let height = added::views::draw_under(ui, (id, room), (page, view), of, alone);
    if page.state.added.walls.note_height(&group, height) {
        ui.ctx().request_repaint();
    }
}

/// The group over section `index` and its words, where it has a heading of its own.
fn own_said(page: &Page<'_>, index: usize) -> Option<(Group, Said)> {
    let section = page.derived.sections().get(index)?;
    let Over::Group { group, .. } = &section.over else { return None };
    let group = page.derived.group_at(*group)?;
    if page.filter.game.is_none() || group.own().heading.single_game_view.is_none() {
        return None;
    }
    let clips = || newest_first(page, section.range.clone());
    Some((group.clone(), Said::over(page.places, group, clips, section.range.len())))
}

/// The clips at `places` of the wall as an add-on is asked about them.
fn newest_first(
    page: &Page<'_>,
    places: std::ops::Range<usize>,
) -> Vec<backspin_contract::clip::ClipId> {
    let mut clips = page.derived.order().get(places).unwrap_or_default().to_vec();
    clips.sort_unstable();
    let ids = clips.into_iter().filter_map(|index| page.model.shown().get(index));
    ids.map(|entry| backspin_contract::clip::ClipId(entry.id.as_u128())).collect()
}

/// The menu of the heading `owner` of `section`; whether it stands open.
fn heading_menu(
    ui: &Ui,
    page: &Page<'_>,
    owner: &Response,
    (section, group): (&Section, Option<&Said>),
) -> bool {
    let Some(places) = page.places else { return false };
    if !owner.secondary_clicked() && !ui_widgets::controls::menu::is_open(ui, owner) {
        return false;
    }
    let clips: Vec<ClipId> =
        section.range.clone().filter_map(|place| clip_at(page, place)).collect();
    let target =
        added::menu::Target { places, place: Place::GroupMenu, model: page.model, clips: &clips };
    added::menu::heading(ui, owner, group, &target)
}

/// A day's heading: its name in 15/600 and its count in 13 px secondary, on one baseline 10
/// apart; a screen reader moves through the wall by its days.
fn heading(ui: &Ui, rect: Rect, section: usize, (label, count): (&str, &str)) -> Response {
    let response = ui.interact(rect, Id::unique(("library day", section)), Sense::CLICK);
    let spoken = format!("{label}, {count}");
    // The widget info gives the node its bounds; a heading is named by its label.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(spoken);
    });
    day_line(ui, rect, (label, count));
    response
}

/// A day's name and count from `rect`'s top left, the count on the name's baseline 10 after it.
fn day_line(ui: &Ui, rect: Rect, (name, count): (&str, &str)) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let name = text::line(ui, name, TypeRole::Heading.font(), palette.text_primary, rect.width());
    let left = rect.left() + name.size().x + HEADING_GAP;
    let room = (rect.right() - left).max(0.0);
    let count = text::line(ui, count, TypeRole::Body.font(), palette.text_secondary, room);
    // Same family: the baseline sits at the same share of each line's height.
    let down = (name.size().y - count.size().y) * BASELINE_SHARE;
    ui.painter().galley(rect.min, name, palette.text_primary);
    ui.painter().galley(pos2(left, rect.top() + down), count, palette.text_secondary);
}

/// The sticky day line over the wall's top while scrolled down, naming day `day`.
fn band(ui: &Ui, wall: Rect, page: &Page<'_>, day: Option<usize>) {
    let Some(section) = day.and_then(|day| page.derived.sections().get(day)) else {
        return;
    };
    let palette = theme::palette(ui.ctx());
    let rect = Rect::from_min_size(wall.min, vec2(wall.width(), BAND_HEIGHT));
    ui.painter().rect_filled(rect, 0, palette.frame.gamma_multiply(BAND_ALPHA));
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line));
    let line = layout::line_box(TypeRole::Heading.size());
    let words = Rect::from_min_size(
        pos2(rect.left() + PAGE_PADDING, rect.top() + BAND_TOP),
        vec2(rect.width() - 2.0 * PAGE_PADDING, line),
    );
    day_line(ui, words, (&section.label, &section.count));
}

/// The skeleton of the wall before the first scan: one heading and two rows of tiles with the
/// loaded wall's geometry, the first one big while heroes are on (a newest day of at least three
/// clips), so nothing moves when the clips arrive (UL-07).
fn skeleton(ui: &mut Ui, page: &mut Page<'_>, area: Rect, library: LibrarySettings) {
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

/// The moment the overlay's preview showed last frame, for the walkthroughs.
pub(crate) fn preview_at(
    page_state: &super::ViewState,
) -> Option<(ClipId, Rect, Option<TimeSpan>)> {
    let (rect, at) = page_state.overlay.drawn()?;
    Some((page_state.overlay.clip()?, rect, at))
}
