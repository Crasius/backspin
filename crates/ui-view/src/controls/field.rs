//! A line or an area to type in, and what is offered while typing.
//!
//! The words are the user's while they type ([`Draft`]): the add-on hears each change and answers
//! whenever it does. Enter submits, in an area with Ctrl held. What is offered opens below the
//! field while words stand in it: Down goes into it, Enter and a click take one, which changes the
//! field and submits it.

use backspin_contract::view::{Kind, Node, On, State, Value};
use bsp_view::Id;
use bsp_view::state::Draft;
use egui::{Area, Key, Modifiers, Order, Rect, Response, Ui, Vec2, pos2, vec2};
use ui_theme::theme::style;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::{pointer, text};
use ui_widgets::controls::field;
use ui_widgets::controls::options::{self, Look, ROW, Step};

use crate::painter::Drawer;
use crate::stage::eid;
use crate::{controls, look};

/// The most rows offered at once.
const MOST: usize = 8;

/// The size of a field with this many lines where nobody gives it another.
pub(crate) fn size(ui: &Ui, lines: u16) -> Vec2 {
    let height = if lines > 1 {
        let words = text::rows_height(ui.ctx(), &TypeRole::Field.font(), usize::from(lines));
        words.ceil() + 2.0 * tokens::SPACE_S
    } else {
        tokens::ROW_CONTROL
    };
    vec2(tokens::ROW_FIELD_WIDTH, height)
}

/// The parts of [`Kind::Field`].
struct Own<'d> {
    text: &'d str,
    placeholder: &'d str,
    is_secret: bool,
    lines: u16,
    suggestions: &'d [String],
    takes_focus: bool,
    icon: Option<ui_theme::theme::icons::Icon>,
}

fn own(node: &Node) -> Option<Own<'_>> {
    let Kind::Field { text, placeholder, is_secret, lines, suggestions, takes_focus, icon } =
        &node.kind
    else {
        return None;
    };
    Some(Own {
        text,
        placeholder,
        is_secret: *is_secret,
        lines: *lines,
        suggestions,
        takes_focus: *takes_focus,
        icon: icon.as_ref().map(look::icon),
    })
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id) -> Response {
    let Some(own) = own(node) else { return ui.response() };
    let draft_id = eid(id.with("draft"));
    let pass = ui.ctx().cumulative_pass_nr();
    let known = ui.data(|data| data.get_temp::<Draft>(draft_id));
    let known = known.and_then(|mut draft| draft.stays(pass).then_some(draft));
    let is_new = known.is_none();
    let mut draft = known.unwrap_or_else(|| Draft::new(own.text));
    draft.stays(pass);
    draft.follow(own.text, d.answers);
    let before = draft.text.clone();
    let response = editor(d, ui, node, &own, &mut draft.text);
    if own.takes_focus && is_new {
        response.request_focus();
    }
    if draft.text != before {
        changes(d, node, &mut draft);
    }
    let mut is_submitted = is_entered(ui, &response, own.lines > 1);
    if !own.suggestions.is_empty()
        && let Some(taken) = offer(ui, &response, id, (&draft.text, own.suggestions))
    {
        draft.text = taken;
        changes(d, node, &mut draft);
        response.request_focus();
        is_submitted = true;
    }
    if is_submitted && d.act(node, On::Submit, Value::Text(draft.text.clone())) {
        draft.submitted(d.answers);
        // Enter leaves a line; one that takes several things after each other keeps the keyboard.
        response.request_focus();
    }
    d.is_in(node, State::Empty, draft.text.is_empty());
    d.is_in(node, State::Unsent, draft.is_on_its_way());
    ui.data_mut(|data| data.insert_temp(draft_id, draft));
    response
}

/// Tells the add-on what stands in the field now, if it wants to know: only then it says it back.
pub(crate) fn changes(d: &mut Drawer<'_, '_>, node: &Node, draft: &mut Draft) {
    if d.act(node, On::Change, Value::Text(draft.text.clone())) {
        draft.sent();
    }
}

/// Whether Enter was pressed in the field; in an area it takes Ctrl too.
fn is_entered(ui: &Ui, response: &Response, is_area: bool) -> bool {
    if is_area {
        return response.has_focus()
            && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
    }
    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

fn editor<'d>(
    d: &Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    own: &Own<'d>,
    words: &mut String,
) -> Response {
    let name = controls::name(d, node);
    let name = if name.is_empty() { own.placeholder } else { name };
    let named = (own.placeholder, name);
    let size = room(ui, node, own.lines);
    if own.lines > 1 {
        return field::text_area(ui, words, named, size);
    }
    match (own.icon, own.is_secret) {
        (_, true) => field::secret_field(ui, words, named, size),
        (Some(icon), false) => field::icon_field(ui, words, named, (icon, size)),
        (None, false) => field::text_field(ui, words, named, size),
    }
}

/// The size of a field with this many lines at the cursor of `ui`; in a settings row the label
/// keeps its place beside it.
pub(crate) fn room(ui: &Ui, node: &Node, lines: u16) -> Vec2 {
    let is_settings_row = ui.layout().prefer_right_to_left();
    let high = node.look.height.unwrap_or(size(ui, lines).y);
    let room = ui.available_width();
    let wide = match node.look.width {
        Some(width) => width.min(room),
        None if is_settings_row => tokens::ROW_FIELD_WIDTH
            .min(room - tokens::ROW_LABEL_KEEP)
            .max(tokens::ROW_STEPPER_WIDTH),
        None => room,
    };
    vec2(wide, high)
}

/// What the words so far could become: those that start with them first, then those that hold them.
fn fitting<'n>(typed: &str, suggestions: &'n [String]) -> Vec<&'n str> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let all = || suggestions.iter().map(|own| (own.as_str(), own.to_lowercase()));
    let first = all().filter(|(_, low)| low.starts_with(&typed));
    let then = all().filter(|(_, low)| !low.starts_with(&typed) && low.contains(&typed));
    let mut rows: Vec<&str> = first.chain(then).map(|(own, _)| own).take(MOST).collect();
    if rows.len() == 1 && rows.first().is_some_and(|own| own.to_lowercase() == typed) {
        rows.clear();
    }
    rows
}

/// The rows below the field; the one the user took.
fn offer(
    ui: &Ui,
    field: &Response,
    id: Id,
    (typed, suggestions): (&str, &[String]),
) -> Option<String> {
    let rows = fitting(typed, suggestions);
    let ids: Vec<egui::Id> = rows.iter().map(|row| eid(id.with(("offer", row)))).collect();
    let ctx = ui.ctx();
    let in_rows = ids.iter().any(|id| ctx.memory(|memory| memory.has_focus(*id)));
    let away_id = eid(id.with("offer away"));
    // Escape puts the rows away until something else is typed.
    let is_away =
        ui.data(|data| data.get_temp::<String>(away_id)).is_some_and(|away| away == typed);
    let is_open = (field.has_focus() || in_rows) && !rows.is_empty() && !is_away;
    if !is_open {
        return None;
    }
    let high = f32::from(u16::try_from(rows.len()).unwrap_or(u16::MAX)) * ROW;
    let pad = 1.0 + tokens::MENU_PAD;
    let frame = below(field.rect, vec2(field.rect.width(), high + 2.0 * pad), ctx.content_rect());
    let mut taken = None;
    Area::new(eid(id.with("offers"))).order(Order::Foreground).fixed_pos(frame.min).show(
        ctx,
        |ui| {
            let (frame, _) = ui.allocate_exact_size(frame.size(), egui::Sense::hover());
            let palette = ui_theme::theme::palette(ui.ctx());
            ui.painter().add(style::popup_shape(&palette, frame));
            let mut at = Rect::from_min_size(
                frame.min + vec2(pad, pad),
                vec2(frame.width() - 2.0 * pad, ROW),
            );
            for (row, id) in rows.iter().zip(&ids) {
                let look = Look::plain(row);
                if options::row(ui, (*id, at), &look).clicked() {
                    taken = Some((*row).to_owned());
                }
                at = at.translate(vec2(0.0, ROW));
            }
        },
    );
    walk(ui, field, &ids);
    let escaped = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if escaped || pointer::closes_popup(ctx, frame, Some(field.rect)) {
        ui.data_mut(|data| data.insert_temp(away_id, typed.to_owned()));
        field.request_focus();
    }
    taken
}

/// Down from the field into the rows, Up and Down among them, Up from the first back.
pub(crate) fn walk(ui: &Ui, field: &Response, ids: &[egui::Id]) {
    let ctx = ui.ctx();
    let focus = |id: egui::Id| {
        ctx.memory_mut(|memory| memory.request_focus(id));
        ui_widgets::focus::use_keyboard(ctx);
    };
    if field.has_focus() {
        let is_down = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
        if let (true, Some(first)) = (is_down, ids.first()) {
            focus(*first);
        }
        return;
    }
    match options::arrows(ctx, ids, true) {
        Some(Step::Field) => focus(field.id),
        Some(Step::Row(at)) => {
            if let Some(id) = ids.get(at) {
                focus(*id);
            }
        }
        None => {}
    }
}

/// Below `anchor`, its left edge at the anchor's, inside the window; above it without room.
pub(crate) fn below(anchor: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(tokens::SPACE_S);
    let under = anchor.bottom() + tokens::SPACE_XS;
    let over = anchor.top() - tokens::SPACE_XS - size.y;
    let y = if under + size.y <= room.bottom() { under } else { over };
    let x = anchor.left().min(room.right() - size.x).max(room.left());
    let y = y.clamp(room.top(), (room.bottom() - size.y).max(room.top()));
    Rect::from_min_size(pos2(x, y), size)
}
