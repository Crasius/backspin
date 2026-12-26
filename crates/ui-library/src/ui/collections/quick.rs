//! The quick add (key C): a popover at the clip, the selection or the Viewer's "Add to collection",
//! with a field that narrows the collections as the user types and a row per collection with a
//! three-state check. The rows and what a click does are `crate::logic::collections::quick`.
//!
//! - **The field has the keyboard** when the popover opens ("Add 3 clips to…"). Down goes to the
//!   rows; Enter creates the typed collection and adds the clips when nothing holds that name,
//!   else ticks the first row; either closes the popover.
//! - **On a row** Space ticks and keeps the popover, Enter ticks and closes, a click ticks;
//!   Up from the first row goes back to the field.
//! - **Recent first**: with nothing typed the collections used most recently stand under
//!   "Recent", the others under a line.
//! - Escape or a press outside closes it and gives the focus back to the tile it came from.

use bsp_i18n::t;
use bsp_model::collection::{CollectionId, Edit};
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Area, Id, Key, Modifiers, Order, Rect, Sense, Ui, Vec2, pos2, vec2};
use ui_theme::pointer;
use ui_theme::theme::tokens;
use ui_theme::theme::{self, icons, motion, style};
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::controls::toggles::Tri;

use super::rows::{self, Lead, Look, ROW};
use crate::logic::Change;
use crate::logic::collections::quick::{self as logic, Row as Suggestion};
use crate::ui::{Page, View};

/// The popover's width (320) and the room inside its edge.
const WIDTH: f32 = 320.0;
const PAD: f32 = 1.0 + tokens::MENU_PAD;
const HEADING: f32 = 26.0;
const LINE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
const FIELD_GAP: f32 = tokens::SPACE_XS;

/// The open popover.
pub(crate) struct Open {
    clips: Vec<ClipId>,
    anchor: Rect,
    typed: String,
    /// What takes the focus when drawn next: the field (`None` inside) or a row.
    focus: Option<Stop>,
    /// The tile the popover came from, for the focus on its way back.
    from: Option<Id>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Field,
    Row(usize),
}

impl Open {
    pub fn new(clips: Vec<ClipId>, anchor: Rect) -> Self {
        Self { clips, anchor, typed: String::new(), focus: Some(Stop::Field), from: None }
    }

    /// The popover gives the focus back to `from` when it closes.
    #[must_use]
    pub fn from(mut self, from: Option<Id>) -> Self {
        self.from = from;
        self
    }
}

/// What a frame of the popover asked.
enum Act {
    Toggle(CollectionId, bool),
    Create,
}

fn id() -> Id {
    Id::unique("collections quick add")
}

/// What one frame of the popover shows: its rows, what Create would make, how many rows are
/// recent, the field's hint.
struct Shown {
    suggestions: Vec<Suggestion>,
    create: Option<(Option<CollectionId>, String)>,
    recent: usize,
    hint: String,
}

/// What one frame of the popover drew: the rows the keyboard walks, the field, whether Enter left
/// it, and what the user asked.
#[derive(Default)]
struct Drawn {
    acts: Vec<Act>,
    ids: Vec<Id>,
    field: Option<Id>,
    entered: bool,
}

/// Draws the popover while it is open (module doc).
pub(super) fn show(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(mut open) = page.state.collections.quick.take() else {
        return;
    };
    let ctx = ui.ctx();
    let entries: Vec<&ClipEntry> =
        open.clips.iter().filter_map(|&clip| page.model.entry(clip)).collect();
    if entries.is_empty() || !page.shelf.can_change() {
        return;
    }
    let model = page.model;
    let here = |clip| model.is_here(clip);
    let collections = page.shelf.collections();
    let suggestions = logic::rows(collections, &open.typed, &entries, &here, page.now);
    let shown = Shown {
        create: logic::create_target(collections, &open.typed),
        recent: suggestions.iter().take_while(|row| row.is_recent).count(),
        hint: t!("collections.quick.hint", count = entries.len()),
        suggestions,
    };
    let height = height(&shown.suggestions, shown.recent, shown.create.is_some());
    let frame = place(open.anchor, vec2(WIDTH, height), ctx.content_rect());
    let mut drawn = Drawn::default();
    Area::new(id()).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        draw(ui, frame, &shown, &mut open, &mut drawn);
    });
    keys(ctx, &mut open, (&drawn.ids, drawn.field));
    if drawn.entered {
        match (&shown.create, shown.suggestions.first()) {
            (Some(_), _) => drawn.acts.push(Act::Create),
            (None, Some(first)) => drawn.acts.push(Act::Toggle(first.id, true)),
            (None, None) => {}
        }
    }
    let escaped = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let is_closed = escaped || pointer::closes_popup(ctx, frame, Some(open.anchor));
    let now = ui.input(|input| input.time);
    let is_done = answer(page, view, now, (&open, &shown), drawn.acts) || is_closed;
    if is_done {
        motion::hide(ctx, id().with("reveal"));
        if let Some(from) = open.from {
            ctx.memory_mut(|memory| memory.request_focus(from));
        }
        return;
    }
    page.state.collections.quick = Some(open);
}

/// The field, the rows and Create in `frame`.
fn draw(ui: &mut Ui, frame: Rect, shown: &Shown, open: &mut Open, drawn: &mut Drawn) {
    let ctx = ui.ctx().clone();
    ui.multiply_opacity(motion::progress(&ctx, id().with("reveal"), true, motion::REVEAL));
    let (frame, _) = ui.allocate_exact_size(frame.size(), Sense::hover());
    ui.painter().add(style::popup_shape(&theme::palette(&ctx), frame));
    let inner = frame.shrink(PAD);
    let at = |top: f32, height: f32| {
        Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), height))
    };
    let field_rect = at(inner.top(), tokens::HEAD_CONTROL);
    let response = ui_widgets::within(ui, field_rect, |ui| {
        let look = (shown.hint.as_str(), SearchLook::Header);
        field::search_field(ui, &mut open.typed, look, field_rect.width())
    });
    if open.focus == Some(Stop::Field) {
        response.request_focus();
        open.focus = None;
    }
    drawn.entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    drawn.field = Some(response.id);
    let mut top = field_rect.bottom() + FIELD_GAP;
    let recent = shown.recent;
    for (place, row) in shown.suggestions.iter().enumerate() {
        if place == 0 && recent > 0 {
            rows::heading(ui, at(top, HEADING), t!("collections.quick.recent"));
            top += HEADING;
        }
        if place == recent && recent > 0 {
            rows::line(ui, at(top, LINE));
            top += LINE;
        }
        if let Some(act) = suggestion_row(ui, at(top, ROW), row, (open, &mut drawn.ids)) {
            drawn.acts.push(act);
        }
        top += ROW;
    }
    let Some((_, name)) = &shown.create else {
        return;
    };
    if !shown.suggestions.is_empty() {
        rows::line(ui, at(top, LINE));
        top += LINE;
    }
    let label = t!("collections.quick.create", name);
    let look = Look { lead: Lead::Icon(icons::PLUS), ..Look::plain(&label) };
    let response = rows::row(ui, (id().with("create"), at(top, ROW)), &look);
    let response = response.on_hover_text(t!("collections.quick.create_tip"));
    if open.focus == Some(Stop::Row(drawn.ids.len())) {
        response.request_focus();
        open.focus = None;
    }
    drawn.ids.push(response.id);
    if response.clicked() {
        drawn.acts.push(Act::Create);
    }
}

/// Carries out the frame's asks; `true` when one closes the popover.
fn answer(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    (open, shown): (&Open, &Shown),
    acts: Vec<Act>,
) -> bool {
    let mut is_done = false;
    for act in acts {
        match act {
            Act::Toggle(collection, closes) => {
                toggle(page, view, now, (collection, &open.clips));
                is_done |= closes;
            }
            Act::Create => {
                let made = shown
                    .create
                    .as_ref()
                    .and_then(|(parent, name)| super::create(page, view, now, (*parent, name)));
                if let Some(made) = made {
                    super::add_clips(page, view, now, (made, &open.clips));
                }
                is_done = true;
            }
        }
    }
    is_done
}

/// The popover's height for its rows (module doc).
fn height(suggestions: &[Suggestion], recent: usize, has_create: bool) -> f32 {
    let rows = crate::ui::layout::float(suggestions.len() + usize::from(has_create)) * ROW;
    let heading = if recent > 0 { HEADING } else { 0.0 };
    let lines = usize::from(recent > 0 && recent < suggestions.len())
        + usize::from(has_create && !suggestions.is_empty());
    2.0 * PAD
        + tokens::HEAD_CONTROL
        + FIELD_GAP
        + rows
        + heading
        + crate::ui::layout::float(lines) * LINE
}

/// Below `anchor`, its left edge at the anchor's, inside the window; above it without room
/// (the tag add of a selection too, `crate::ui::select::tagging`).
pub(in crate::ui) fn place(anchor: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(tokens::SPACE_S);
    let below = anchor.bottom() + 4.0;
    let y = if below + size.y <= room.bottom() { below } else { anchor.top() - 4.0 - size.y };
    let x = anchor.left().min(room.right() - size.x).max(room.left());
    Rect::from_min_size(
        pos2(x, y.clamp(room.top(), (room.bottom() - size.y).max(room.top()))),
        size,
    )
}

/// One collection's row: its tick, its path, "1 of 3" while mixed.
fn suggestion_row(
    ui: &Ui,
    rect: Rect,
    row: &Suggestion,
    (open, ids): (&mut Open, &mut Vec<Id>),
) -> Option<Act> {
    let tail = if row.tick == Tri::Mixed {
        t!("collections.quick.held", held = row.held, count = open.clips.len())
    } else {
        String::new()
    };
    let look = Look {
        lead: Lead::Check(row.tick),
        muted: &row.parents,
        label: &row.name,
        tail: &tail,
        is_danger: false,
    };
    let mut response = rows::row(ui, (id().with(("row", row.id)), rect), &look);
    if row.by_rule {
        response = response.on_hover_text(t!("collections.quick.by_rule"));
    }
    if open.focus == Some(Stop::Row(ids.len())) {
        response.request_focus();
        open.focus = None;
    }
    ids.push(response.id);
    let has_focus = response.has_focus();
    let spaced = has_focus && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Space));
    let entered = has_focus && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    if entered {
        return Some(Act::Toggle(row.id, true));
    }
    (spaced || response.clicked()).then_some(Act::Toggle(row.id, false))
}

/// Down from the field, Up back to it, Up and Down among the rows.
fn keys(ctx: &egui::Context, open: &mut Open, (ids, field): (&[Id], Option<Id>)) {
    let in_field = field.is_some_and(|field| ctx.memory(|memory| memory.has_focus(field)));
    if in_field {
        if !ids.is_empty()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown))
        {
            open.focus = Some(Stop::Row(0));
            ui_widgets::focus::use_keyboard(ctx);
        }
        return;
    }
    let first_has_focus =
        ids.first().is_some_and(|first| ctx.memory(|memory| memory.has_focus(*first)));
    if first_has_focus && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp)) {
        open.focus = Some(Stop::Field);
        return;
    }
    if let Some(next) = rows::arrows(ctx, ids) {
        open.focus = Some(Stop::Row(next));
        ui_widgets::focus::use_keyboard(ctx);
    }
}

/// A tick on the row of `collection` for `clips` (`logic::edits`): adds the clips not in it by
/// hand, or takes them all out when all are.
fn toggle(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    (collection, clips): (CollectionId, &[ClipId]),
) {
    let entries: Vec<&ClipEntry> =
        clips.iter().filter_map(|&clip| page.model.entry(clip)).collect();
    let edits = logic::edits(collection, &entries);
    let adds = edits.iter().any(|(_, edit)| matches!(edit, Edit::Add(_)));
    if adds {
        let added: Vec<ClipId> = edits.iter().map(|(clip, _)| *clip).collect();
        super::add_clips(page, view, now, (collection, &added));
        return;
    }
    for (clip, edit) in edits {
        page.changes.push((clip, Change::Membership(edit)));
    }
}
