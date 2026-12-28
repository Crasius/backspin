//! The user's collections on the library page: the rail at the wall's left, the picked collection's
//! title and rule line over the wall, the quick-add popover, drag and drop onto the rail, the
//! delete confirmation and the collection's empty state.
//!
//! - `rail`: the tree of collections with their counts, All clips at the top, its keys, inline
//!   rename, and the drop targets for clips and for collections.
//! - `head`: the title row ("Highlights / Aces  6 clips", the switch "Include sub-collections",
//!   the collection's menu) and the rule line ("Clips from Counter-Strike 2 with an ace in the
//!   last 90 days", "and 1 added by hand", "+ Rule"); `rule` the popover of one rule.
//! - `quick`: the popover of C ("Add 3 clips to…"), at a tile, the selection bar or the Viewer.
//! - `delete`: the one question before a collection goes; it names the sub-collections that go with
//!   it and says the clips stay. No undo toast.
//! - `drag_out`: a drag of tiles that leaves the window hands their videos to Windows as a file
//!   drag.
//!
//! The picked collection is a field of the library's filter (`Filter::collection`), so the
//! filter popover's Collection field and the rail pick the same thing and the app keeps it with
//! the filter. Every change of the definitions goes through the page's `Shelf`, which refuses it
//! while they did not load cleanly; a refused change shows its reason as a toast.
//!
//! Keys: Ctrl+B opens and closes the rail anywhere on the page outside a text field; C on a tile
//! or with clips selected opens the quick add. The rail's own keys are in `rail`.

mod delete;
mod drag_out;
mod drop;
mod head;
pub(super) mod history;
pub(super) mod panes;
mod quick;
mod rail;
pub(super) mod rows;
mod rule;

use std::collections::HashSet;

use bsp_i18n::t;
use bsp_model::collection::{CollectionId, Collections};
use bsp_model::ids::ClipId;
use egui::{Key, Modifiers, Rangef, Rect, Ui};
use ui_theme::keys;
use ui_theme::theme::tokens;

use super::{Page, View};
use crate::logic::collections::saved;
use crate::shelf::Refused;

pub(super) use drag_out::hand_over;
pub(super) use head::{HEAD_HEIGHT, empty_state, show as show_head};
pub(super) use quick::place;

/// The rail's width with its line (248), until the user drags its edge.
pub const RAIL_WIDTH: f32 = 248.0;
/// The least width the wall keeps beside the rail (our own number: two tiles of the smallest
/// column rule); a window narrower than that leaves the rail out until there is room.
pub(super) const WALL_LEAST: f32 = 440.0;
/// The narrowest and the widest the user may drag the rail (our own numbers).
pub(super) const RAIL_RANGE: Rangef = Rangef { min: 180.0, max: 480.0 };

/// What the collections' view keeps between frames.
#[derive(Default)]
pub(crate) struct State {
    /// The user closed the rail (Ctrl+B, its button); the app keeps it.
    pub is_closed: bool,
    /// The collections whose wall leaves out their sub-collections' clips (the switch off);
    /// the app keeps them.
    pub without_subs: Vec<CollectionId>,
    /// The collections whose children the rail hides.
    pub folded: HashSet<CollectionId>,
    pub rail: rail::RailState,
    pub quick: Option<quick::Open>,
    /// The collection waiting on the delete question.
    pub deleting: Option<CollectionId>,
    pub rule: Option<rule::Open>,
    /// "Save as collection" in the filter popover, carried out with the page's next keys.
    pub save_filter: bool,
}

impl State {
    pub fn with_subs(&self, id: CollectionId) -> bool {
        !self.without_subs.contains(&id)
    }

    /// Whether a popover or the delete question stands open: Escape is theirs.
    pub fn is_asking(&self) -> bool {
        self.quick.is_some() || self.rule.is_some() || self.deleting.is_some()
    }
}

/// What a drag on the page carries: tiles' clips onto a rail row, or a rail row to a new place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Dragged {
    Clips(Vec<ClipId>),
    Collection(CollectionId),
}

/// The rail's rect at the left of `full` and the rest, while it is open and the wall keeps its
/// least width beside it (and beside the details panel, `panel` wide). A rail dragged `width` wide
/// gives up what is more than its first width before it goes.
pub(super) fn split(full: Rect, state: &State, (width, panel): (f32, f32)) -> (Option<Rect>, Rect) {
    if state.is_closed || !has_room(full, (width, panel)) {
        return (None, full);
    }
    let (rail, rest) = full.split_left_right_at_x(
        full.left() + RAIL_RANGE.clamp(width).min(full.width() - panel - WALL_LEAST),
    );
    (Some(rail), rest)
}

/// Whether the rail would show if it were open: the head offers its button while it does not.
pub(super) fn has_room(full: Rect, (width, panel): (f32, f32)) -> bool {
    full.width() - panel - RAIL_RANGE.clamp(width).min(RAIL_WIDTH) >= WALL_LEAST
}

/// Draws the rail into `rect`.
pub(super) fn show_rail(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    rail::show(ui, rect, page, view);
}

/// Ctrl+B, Ctrl+N and Ctrl+Shift+N anywhere on the page; C with clips selected (module doc).
pub(super) fn keys(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>, order: &[ClipId]) {
    if !ui.is_enabled() {
        return;
    }
    let ctx = ui.ctx();
    let command = |key: Key, shift: bool| {
        let modifiers =
            if shift { Modifiers::COMMAND | Modifiers::SHIFT } else { Modifiers::COMMAND };
        !keys::is_typing(ctx) && ctx.input_mut(|input| input.consume_key(modifiers, key))
    };
    if command(Key::B, false) {
        page.state.collections.is_closed = !page.state.collections.is_closed;
    }
    let now = ctx.input(|input| input.time);
    if std::mem::take(&mut page.state.collections.save_filter) {
        save_filter(page, view, now);
    }
    if command(Key::N, true) {
        if let Some(picked) = page.filter.collection {
            create_and_rename(page, view, now, Some(picked));
        }
    } else if command(Key::N, false) && page.shelf.can_change() {
        create_and_rename(page, view, now, None);
    }
    let has_selection = !page.state.selection.is_empty();
    let tile_has_focus = ctx
        .memory(egui::Memory::focused)
        .is_some_and(|focused| order.iter().any(|&clip| super::tile::tile_id(clip) == focused));
    if has_selection && !tile_has_focus && keys::plain_key(ctx, Key::C) {
        let clips: Vec<ClipId> = page.state.selection.in_order(order).collect();
        let anchor = ctx.content_rect();
        let anchor = Rect::from_center_size(anchor.center(), egui::Vec2::ZERO);
        open_quick_with(page, clips, anchor, None);
    }
}

/// Opens the quick add for `clips` at `anchor`; the focus goes back to `from` when it closes.
pub(super) fn open_quick_with(
    page: &mut Page<'_>,
    clips: Vec<ClipId>,
    anchor: Rect,
    from: Option<egui::Id>,
) {
    if !clips.is_empty() {
        page.state.collections.quick = Some(quick::Open::new(clips, anchor).from(from));
    }
}

/// Draws the popovers and the question that stand over the page (and over the Viewer), and the
/// count of the clips a drag carries at the pointer.
pub(super) fn show_over(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    quick::show(ui, page, view);
    rule::show(ui, page, view);
    delete::show(ui, page, view);
    badge(ui);
}

/// "3 clips" beside the pointer while tiles are dragged.
fn badge(ui: &Ui) {
    let Some(Dragged::Clips(clips)) =
        egui::DragAndDrop::payload::<Dragged>(ui.ctx()).as_deref().cloned()
    else {
        return;
    };
    let Some(pointer) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let palette = ui_theme::theme::palette(ui.ctx());
    let words = crate::logic::words::clips(clips.len());
    egui::Area::new(egui::Id::unique("collections drag badge"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pointer + egui::vec2(12.0, -28.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            ui_theme::theme::style::popup_frame(&palette).show(ui, |ui| {
                let galley = ui_theme::text::line(
                    ui,
                    &words,
                    tokens::TypeRole::Control.font(),
                    palette.text_strong,
                    200.0,
                );
                let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                ui.painter().galley(rect.min, galley, palette.text_strong);
            });
        });
}

/// Makes `change` to the collections; a refusal is a toast with its reason.
pub(super) fn change<T>(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    change: impl FnOnce(&mut Collections) -> Result<T, bsp_model::collection::Refusal>,
) -> Option<T> {
    match page.shelf.change(change) {
        Ok(done) => Some(done),
        Err(refused) => {
            refuse(view, now, &refused);
            None
        }
    }
}

pub(super) fn refuse(view: &mut View<'_>, now: f64, refused: &Refused) {
    view.toasts.warning(now, refused.to_string(), None);
}

/// The name a new collection starts with, in the language in use: a name the user keeps or
/// changes, like any other; the inline rename takes it at once.
fn new_name() -> &'static str {
    t!("collections.new_name")
}

/// A new collection under `parent` named `name`, or "New collection 2" and on while a sibling
/// holds the name; its id.
pub(super) fn create(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    (parent, name): (Option<CollectionId>, &str),
) -> Option<CollectionId> {
    let clock = page.clock;
    change(page, view, now, |collections| {
        let mut tried = name.to_owned();
        let mut number = 1;
        loop {
            match collections.create(clock, &tried, parent) {
                Err(bsp_model::collection::Refusal::NameTaken(_))
                    if number <= collections.len() =>
                {
                    number += 1;
                    tried = format!("{name} {number}");
                }
                done => return done,
            }
        }
    })
}

/// A new collection under `parent`, picked and in the rail's rename: "+" and Ctrl+N.
pub(super) fn create_and_rename(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    parent: Option<CollectionId>,
) {
    if let Some(id) = create(page, view, now, (parent, new_name())) {
        if let Some(parent) = parent {
            page.state.collections.folded.remove(&parent);
        }
        page.filter.collection = Some(id);
        page.state.selection.clear();
        page.state.collections.is_closed = false;
        page.state.collections.rail.rename(id, new_name());
    }
}

/// "Save as collection" in the filter popover: the wall's filter as a new collection's rules
/// (`crate::logic::collections::saved`), picked, in the rail's rename.
pub(super) fn save_filter(page: &mut Page<'_>, view: &mut View<'_>, now: f64) {
    let rules = saved::rules_of(page.filter, page.shelf.index.kinds());
    let parent = page.filter.collection;
    let Some(id) = create(page, view, now, (parent, new_name())) else {
        return;
    };
    change(page, view, now, |collections| collections.set_filter(id, Some(rules)));
    page.filter.clear();
    page.filter.collection = Some(id);
    page.state.collections.is_closed = false;
    page.state.collections.rail.rename(id, new_name());
}

/// Adds `clips` to `id` by hand, notes the collection as used (its place among the recent),
/// and, with `moved_from`, takes them out of that collection: Shift on a drop.
pub(super) fn add_clips(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    (id, clips): (CollectionId, &[ClipId]),
) {
    let at = page.now;
    if change(page, view, now, |collections| collections.mark_used(id, at)).is_none() {
        return;
    }
    let edit = bsp_model::collection::Edit::Add(id);
    for &clip in clips {
        let holds = page.model.entry(clip).map(|entry| entry.sidecar.collections.clone());
        if holds.is_some_and(|held| !edit.changes_nothing(&held)) {
            page.changes.push((clip, crate::logic::Change::Membership(edit)));
        }
    }
}

/// The room a row keeps at its ends.
const ROW_PAD: f32 = tokens::GAP_10;
