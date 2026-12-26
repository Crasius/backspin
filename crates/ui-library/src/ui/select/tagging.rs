//! The tag add of a selection: "Add tag to 3 clips" on a selected clip's menu, or T on its tile,
//! opens a popover at the tile in the quick add's look (`crate::ui::collections`): a field "Add a
//! tag to 3 clips" with the keyboard, and under it the tags used most that not every selected clip
//! has, each with "1 of 3" while some have it. Enter adds the typed tag to every selected clip, a
//! click on a row adds that tag; either closes the popover, as Escape and a press outside it do,
//! and the focus goes back to the tile. A clip that has the tag already, or holds the most tags a
//! clip can, is left as it is (`bsp_model::clip::tags::with_tag`). One clip adds its tags in the
//! details panel.

use bsp_i18n::t;
use bsp_model::clip::tags;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Area, Id, Key, Modifiers, Order, Rect, Sense, Ui, pos2, vec2};
use ui_theme::pointer;
use ui_theme::theme::tokens;
use ui_theme::theme::{self, motion, style};
use ui_widgets::controls::field;

use crate::logic::Change;
use crate::ui::Page;
use crate::ui::collections::{place, rows};

/// The popover's width and its room inside the edge, as the quick add's.
const WIDTH: f32 = 320.0;
const PAD: f32 = 1.0 + tokens::MENU_PAD;
const FIELD_GAP: f32 = tokens::SPACE_XS;
/// How many of the tags used most stand under the field (our own number).
const SUGGESTIONS: usize = 5;

/// The open popover.
pub(crate) struct Open {
    clips: Vec<ClipId>,
    anchor: Rect,
    typed: String,
    /// The field takes the keyboard when drawn next.
    is_new: bool,
    /// The tile the popover came from, for the focus on its way back.
    from: Option<Id>,
}

fn id() -> Id {
    Id::unique("library tag add")
}

/// Opens the popover for `clips` at `anchor`; the focus goes back to `from` when it closes.
pub(in crate::ui) fn open(page: &mut Page<'_>, clips: Vec<ClipId>, anchor: Rect, from: Option<Id>) {
    if !clips.is_empty() {
        let typed = String::new();
        page.state.tagging = Some(Open { clips, anchor, typed, is_new: true, from });
    }
}

/// A tag the popover offers, and how many of the clips have it.
struct Suggestion {
    tag: String,
    held: usize,
}

/// The tags used most that not every clip of `entries` has, at most [`SUGGESTIONS`].
fn suggestions(index: &tags::TagIndex, entries: &[&ClipEntry]) -> Vec<Suggestion> {
    index
        .suggestions(&[], usize::MAX)
        .map(|tag| {
            let held =
                entries.iter().filter(|entry| entry.sidecar.tags.iter().any(|own| own == tag));
            Suggestion { tag: tag.to_owned(), held: held.count() }
        })
        .filter(|suggestion| suggestion.held < entries.len())
        .take(SUGGESTIONS)
        .collect()
}

/// Draws the popover while it is open (module doc).
pub(in crate::ui) fn show(ui: &Ui, page: &mut Page<'_>) {
    let Some(mut open) = page.state.tagging.take() else {
        return;
    };
    let ctx = ui.ctx();
    let model = page.model;
    let entries: Vec<&ClipEntry> =
        open.clips.iter().filter_map(|&clip| model.entry(clip)).collect();
    if entries.is_empty() {
        return;
    }
    let shown = suggestions(page.tags, &entries);
    let hint = t!("select.tag_hint", count = entries.len());
    let rows_height = crate::ui::layout::float(shown.len()) * rows::ROW;
    let height = 2.0 * PAD + tokens::HEAD_CONTROL + FIELD_GAP + rows_height;
    let frame = place(open.anchor, vec2(WIDTH, height), ctx.content_rect());
    let mut picked = None;
    let mut entered = false;
    Area::new(id()).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        ui.multiply_opacity(motion::progress(ctx, id().with("reveal"), true, motion::REVEAL));
        let (frame, _) = ui.allocate_exact_size(frame.size(), Sense::hover());
        ui.painter().add(style::popup_shape(&theme::palette(ctx), frame));
        let inner = frame.shrink(PAD);
        let field_rect = Rect::from_min_size(inner.min, vec2(inner.width(), tokens::HEAD_CONTROL));
        let response = ui_widgets::within(ui, field_rect, |ui| {
            field::text_field(ui, &mut open.typed, (&hint, &hint), field_rect.size())
        });
        if std::mem::take(&mut open.is_new) {
            response.request_focus();
        }
        entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let mut top = field_rect.bottom() + FIELD_GAP;
        for suggestion in &shown {
            let rect = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), rows::ROW));
            let tail = if suggestion.held > 0 {
                t!("select.held", held = suggestion.held, count = entries.len())
            } else {
                String::new()
            };
            let look = rows::Look { tail: &tail, ..rows::Look::plain(&suggestion.tag) };
            let row = rows::row(ui, (id().with(("tag", &suggestion.tag)), rect), &look);
            if row.clicked() {
                picked = Some(suggestion.tag.clone());
            }
            top += rows::ROW;
        }
    });
    let typed = Some(open.typed.trim()).filter(|typed| entered && !typed.is_empty());
    let tag = picked.or_else(|| typed.map(str::to_owned));
    if let Some(tag) = &tag {
        for entry in &entries {
            let next = tags::with_tag(entry.sidecar.tags.clone(), tag);
            if next != entry.sidecar.tags {
                page.changes.push((entry.id, Change::Tags(next)));
            }
        }
    }
    let escaped = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let is_closed = escaped || pointer::closes_popup(ctx, frame, Some(open.anchor));
    if tag.is_some() || is_closed {
        motion::hide(ctx, id().with("reveal"));
        if let Some(from) = open.from {
            ctx.memory_mut(|memory| memory.request_focus(from));
        }
        return;
    }
    page.state.tagging = Some(open);
}
