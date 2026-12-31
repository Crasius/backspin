//! The wall: the day groups of the derived order, newest first, each under its heading ("Yesterday"
//! and "16 clips"), the day's best clip as its 2x2 hero when General > Library keeps that on, in a
//! scroll area that draws only what its view shows (virtualised: a library of thousands of clips
//! costs one screen of tiles per frame), the skeleton before the first scan, and the states when
//! there is no tile.
//!
//! `arrange` turns the sections into a layout, `headings` draws what stands over the clips,
//! `scroll` keeps the wall's place, `hovered` grows the overlay of the tile the pointer rests on,
//! `slide` moves a group in one line, `hero` picks each day's best clip, `rail` is the date rail,
//! which replaces the scroll gutter while the wall is taller than its view, and `skeleton` and
//! `states` stand there without clips. A day's hero stays put while its day is in view, except for
//! a new clip that ranks best.
//!
//! Each frame the tiles in view ask for their pictures in drawing order, then the row below
//! (`crate::thumbs`).
//!
//! The tile size (General > Library > Tile size) sets the column rule (`layout::columns`);
//! Ctrl+wheel and Ctrl+Plus/Minus/0 over the wall step it (`tile_size`). The new size shows in the
//! same frame, and the first tile in view stays in view: the scroll anchor (`scroll`) moves for a
//! new size as for a new width.
//!
//! The tile under the pointer counts as hovered only in a frame the wall did not scroll (US-01): a
//! tile the wheel carries under a still pointer was not chosen, so its rest starts once the wall
//! stands. Before, a scroll through the wall loaded clip after clip ahead and opened their
//! previews: the 204 cards of the memory tour ended with 1.7 GB of private bytes and 1.2 GB of
//! video memory. A scrolled frame asks for one more: a wheel's last step reaches the wall in the
//! last frame egui's input asks for, and the frame after it is the first that finds the wall
//! standing and starts the rest.

mod arrange;
mod headings;
mod hero;
mod hovered;
pub(super) mod rail;
mod scroll;
mod skeleton;
mod slide;
mod states;
mod tile_size;

pub(super) use self::hovered::preview_at;
pub(super) use self::states::say;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, Id, Pos2, Rect, Role, ScrollArea, Ui, UiBuilder, vec2};
use ui_theme::theme::tokens;
use ui_widgets::feedback::skeleton::Loading;

use super::added::heading::Said;
use super::card;
use super::card::answer::Stands;
use super::card::rows::{self, Row};
use super::hover::overlay;
use super::layout::Layout;
use super::menu;
use super::tile::{self, Chosen, Tile};
use super::{Page, View, added};
use crate::logic::Model;
use crate::logic::derived::{ClipTexts, Derived, Hold};
use crate::logic::filter::Filter;
use crate::logic::groups::Over;
use crate::logic::lines::Lines;
use crate::logic::words::Day;
use crate::thumbs::Thumb;

/// The wall's padding at its top (`padding: 6px 20px 0`).
const WALL_TOP: f32 = 6.0;
/// The room a tile's ring takes beside it.
const RING_ROOM: f32 = tokens::RING_WIDTH;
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
    anchor: Option<scroll::Anchor>,
    /// What the last frame showed: the filter, and the geometry, which is another one whenever a tile
    /// may have another place ([`arrange`]).
    laid_out: Option<(Filter, Rc<Layout>)>,
    pub drawn: Vec<DrawnCard>,
    /// The clips add-ons drew their own way last frame (`super::card::rows`).
    pub rows: Vec<Row>,
    /// How they stand in each view, and the one a range of the selection starts in; none where that
    /// is the wall.
    pub lines: Vec<(Id, Lines)>,
    pub range_from: Option<Id>,
    /// An offset the rail, Back to today or the panel's steps asked for.
    jump: Option<f32>,
    /// A clip to bring into view (the panel's Previous and Next).
    pub reveal: Option<ClipId>,
    /// Each day's hero and the days in view last frame (`hero`).
    heroes: hero::Heroes,
    in_view: HashSet<Day>,
    geometry: Option<arrange::Geometry>,
    /// The rail's marks, and the order ([`Derived::arranged`]) they were made for.
    marks: Option<(u64, Vec<rail::Mark>)>,
    /// The scroll offset and the view's height last frame.
    offset: f32,
    view: f32,
    /// A tile's menu stood open last frame: Escape is the menu's, not the selection's.
    pub has_menu: bool,
    /// Whose menu is about to open or open, for which the storages were asked
    /// (`super::card::answer::opens`): its tile, or what an add-on draws for the clip.
    pub asked: Option<Id>,
    /// Ctrl+wheel not yet a whole tile size step (`super::tile_size`).
    resize: tile_size::Pending,
    /// The clip under the pointer last frame, and whether the wall scrolled.
    pub pointed: Option<ClipId>,
    has_scrolled: bool,
    /// How far each group in one line is slid, by its name (`added::walls::name_of`), and where
    /// its arrows send it.
    slid: HashMap<u64, f32>,
    /// Rises with every change of `slid`.
    slid_version: u64,
    sliding: HashMap<u64, f32>,
}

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
    /// Whether the wall stood for another filter than `filter` last.
    fn is_of_another(&self, filter: &Filter) -> bool {
        self.laid_out.as_ref().is_some_and(|(of, _)| of != filter)
    }

    /// Which arrivals wait (module doc): those before the last tile in view while the wall is
    /// scrolled down; on one with groups all while the user's `hand` is on it, since an arrival can
    /// move its whole group. The same where an add-on shows the clips its own way: how far its page is
    /// scrolled is not known.
    pub(crate) fn hold(&self, hand: Hand, has_groups: bool) -> Hold {
        let is_shown_another_way = self.drawn.is_empty() && !self.rows.is_empty();
        if (has_groups || is_shown_another_way) && hand != Hand::Free {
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

    /// The clip in view with the keyboard. By the tiles' ids, not by `Context::read_response` of the
    /// focused widget: that response of a widget which took the focus this frame and is not drawn
    /// yet loses it the focus (the rail's in-place rename of a new collection did).
    pub(super) fn focused(&self, ctx: &Context) -> Option<ClipId> {
        let focused = ctx.memory(egui::Memory::focused)?;
        let mut clips = self.drawn.iter().filter_map(|tile| tile.clip);
        let tile = clips.find(|clip| tile::tile_id(*clip) == focused);
        tile.or_else(|| rows::focused(&self.rows, focused))
    }

    /// What the keyboard knows `clip` by: its tile, or what an add-on draws for it.
    pub(super) fn id_of(&self, clip: ClipId) -> Id {
        let is_tile = self.drawn.iter().any(|tile| tile.clip == Some(clip));
        let row = self.rows.iter().find(|row| row.clip == clip && !is_tile);
        row.map_or_else(|| tile::tile_id(clip), |row| row.id)
    }
}

/// Whether there is a clip to show, which the wall may still wait for.
pub(super) fn has_clips(page: &Page<'_>) -> bool {
    page.model.is_scanned()
        && !page.state.added.lists.is_waiting()
        && !page.derived.order().is_empty()
}

/// No wall is drawn in this frame: somebody has its place.
pub(super) fn is_gone(page: &mut Page<'_>) {
    let state = &mut page.state.grid;
    state.drawn.clear();
    state.pointed = None;
    (state.has_menu, state.has_scrolled) = (false, false);
    page.state.rail.set_shown(false);
    page.state.overlay.close();
}

/// Draws the wall, its skeleton or its state into `ui`; the tile under the pointer (or under
/// the overlay the pointer is on) is the page's hovered one.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    page.has_wall = true;
    page.hovered = wall(ui, page, view);
}

fn wall(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) -> Option<ClipId> {
    let focused = page.state.grid.focused(ui.ctx());
    let has_focus = focused.is_some();
    page.state.grid.drawn.clear();
    page.state.grid.has_menu = false;
    let area = ui.available_rect_before_wrap();
    // What stood there before is in nobody's view any more, and the wall starts at its top.
    if page.derived.order().is_empty() || page.state.grid.is_of_another(page.filter) {
        page.state.grid.in_view.clear();
    }
    if !page.model.is_scanned() || page.state.added.lists.is_waiting() {
        page.state.rail.set_shown(false);
        skeleton::show(ui, page, area, view.library);
        return None;
    }
    if page.derived.order().is_empty() {
        states::show(ui, page, view, area);
        return None;
    }
    tile_size::resize(ui, page, view, (area, has_focus));
    hero::pick(page, view.library.best_clip_big);
    let (layout, has_rail) = arrange::lay_out(page, area, view.library);
    page.state.rail.set_shown(has_rail);
    let wall = if has_rail { area.with_max_x(area.right() - rail::WIDTH) } else { area };
    let (ends, tiles_height) = scroll::ends(&layout, wall.height());
    let mut wall_scroll = ScrollArea::vertical()
        .id_salt("library wall")
        .auto_shrink([false, false])
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .content_margin(scroll::margin());
    let wheeled = overlay::wheel(ui.ctx(), &page.state.overlay, page.state.grid.offset);
    if let Some(offset) = scroll::scroll_to(page, &layout, ends.end).or(wheeled) {
        wall_scroll = wall_scroll.vertical_scroll_offset(offset);
    }
    let mut hovered = None;
    let mut offset = 0.0;
    let output = ui_widgets::within(ui, wall, |ui| {
        wall_scroll.show_viewport(ui, |ui, viewport| {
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
        headings::band(ui, wall, page, layout.section_at(offset));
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
        scroll::jump(ui.ctx(), page, 0.0);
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

/// The date rail in `rect` beside the wall at `place`; a jump it asks for.
fn rail_beside(
    ui: &mut Ui,
    page: &mut Page<'_>,
    (layout, rect): (&Layout, Rect),
    place: rail::Place,
) {
    let (arranged, sections) = (page.derived.arranged(), page.derived.sections());
    let last = page.state.grid.marks.take().filter(|(of, _)| *of == arranged);
    let marks = last.unwrap_or_else(|| (arranged, rail::marks(sections, page.today)));
    let (_, marks) = page.state.grid.marks.insert(marks);
    let asked = ui_widgets::within(ui, rect, |ui| {
        rail::show(ui, rect, (layout, sections, marks.as_slice()), place)
    });
    page.state.rail.set_drawn(asked.drawn);
    if let Some(to) = asked.offset {
        scroll::jump(ui.ctx(), page, to);
    }
}

/// The clip at `place` of the wall's order.
pub(super) fn clip_at(page: &Page<'_>, place: usize) -> Option<ClipId> {
    page.derived.clips().get(place).copied()
}

/// The clips as the wall reads them ([`Layout::reading_order`]): the order a range runs in.
pub(super) fn reading_order(page: &Page<'_>, layout: &Layout) -> Vec<ClipId> {
    layout.reading_order().filter_map(|place| clip_at(page, place)).collect()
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
        let band = full.with_max_y(full.top() + headings::BAND_HEIGHT);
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
    let held = hovered.or(focused).filter(|_| page.derived.has_groups());
    page.state.grid.anchor = scroll::anchor(page, layout, viewport.top(), held);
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
    let (wall, mut hovered, mut overlay_tile) = (hovered::visible_wall(ui), None, None);
    let mut in_view = HashSet::new();
    // The overlay stays only while the pointer is still on its tile or on it this frame.
    let pointer = ctx.pointer_hover_pos();
    let overlay_pointed = page.state.overlay.pointed(pointer);
    let picked = card::answer::picked(page);
    ask_cards(page, layout, viewport);
    let mut places = layout.visible(viewport.y_range()).peekable();
    for section in layout.sections_in(viewport.y_range()) {
        in_view.extend(page.derived.sections().get(section).map(|section| section.day));
        page.state.grid.has_menu |= headings::show_own(ui, page, view, (section, layout, origin));
        page.state.grid.has_menu |= headings::show(ui, page, view, (section, layout, origin));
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
            let face = page.state.added.cards.face(entry, over.as_deref());
            let mark = card::mark(page.model, entry, view.copies, now);
            let mark = if face.has_job() { mark.aside() } else { mark };
            let on = (pointer, overlay_pointed, rect);
            let is_long = hovered::rests_long(page, view, (entry.id, &mark), on);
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
                has_panel: page.state.details.is_there(),
                has_overlay: is_long && page.state.overlay.clip() == Some(entry.id),
                chosen: chosen(page, entry.id),
                mark: &mark,
                copies: view.copies,
                many: card::answer::many_of(page, entry.id, picked.many()),
                joined: card::answer::joined(page, entry.id, &picked.clips),
                offered: (view.exports, view.recordings),
                added: page.places.map(|places| menu::Added { places, model: page.model }),
                face,
                single: single.as_ref(),
            };
            let out = tile::show(ui, &tile, view.pictures());
            page.state.grid.drawn.push(DrawnCard {
                clip: Some(entry.id),
                rect,
                is_hero,
                is_blurred: super::picture::is_blurred(thumb, rect),
                is_opened: tile.is_opened,
            });
            hovered = out.is_hovered.then_some(entry.id).or(hovered);
            if is_long && !out.is_menu_open {
                overlay_tile = Some((place, rect, thumb));
            }
            card::answer::respond(&ctx, page, view, entry.id, (&out, Stands::Tile(place, layout)));
        }
        if line.is_some() {
            slide::show(ui, page, layout, (section, origin));
            ui.set_clip_rect(whole);
        }
    }
    page.state.grid.in_view = in_view;
    hovered::show(ui, page, view, (overlay_tile, wall), layout);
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

/// Where `clip` stands in the multi-selection.
pub(super) fn chosen(page: &Page<'_>, clip: ClipId) -> Chosen {
    if page.state.selection.contains(clip) {
        Chosen::Selected
    } else if page.state.selection.is_empty() {
        Chosen::Idle
    } else {
        Chosen::Selecting
    }
}
