//! The list of a select with many choices: a field that narrows it over one row for each, in a
//! popup of one height, so nothing moves while the user types.

use backspin_contract::view::Choice;
use bsp_i18n::t;
use egui::{Area, Id, Key, Modifiers, Order, Response, ScrollArea, Sense, Ui, vec2};
use ui_theme::pointer;
use ui_theme::theme::style;
use ui_theme::theme::tokens;
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::controls::options::{self, Lead, Look, ROW};

use super::picker::fitting;
use crate::look;

/// The most rows shown at once; more scroll.
const MOST: f32 = 9.0;
const FIELD_GAP: f32 = tokens::SPACE_XS;

/// What a select's open list with a field holds.
#[derive(Clone, Default)]
struct Open {
    typed: String,
    is_new: bool,
}

/// The list of a select with many choices, below `owner`: a field to narrow it and one row for
/// each. The place of the choice the user made.
pub(super) fn choose(
    ui: &Ui,
    owner: &Response,
    choices: &[Choice],
    chosen: usize,
) -> Option<usize> {
    let id = owner.id.with("choices");
    let open = ui.data(|data| data.get_temp::<Open>(id));
    if owner.clicked() {
        ui.data_mut(|data| {
            if open.is_some() {
                data.remove::<Open>(id);
            } else {
                data.insert_temp(id, Open { is_new: true, ..Open::default() });
            }
        });
        ui.ctx().request_repaint();
        return None;
    }
    let mut open = open?;
    let ctx = ui.ctx();
    let pad = 1.0 + tokens::MENU_PAD;
    let high = tokens::HEAD_CONTROL + FIELD_GAP + MOST * ROW + 2.0 * pad;
    let size = vec2(owner.rect.width().max(tokens::MENU_WIDTH), high);
    let frame = crate::controls::field::below(owner.rect, size, ctx.content_rect());
    let mut picked = None;
    Area::new(id).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        let (frame, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().add(style::popup_shape(&ui_theme::theme::palette(ui.ctx()), frame));
        let inner = frame.shrink(pad);
        ui_widgets::within(ui, inner, |ui| {
            picked = choices_in(ui, id, &mut open, (choices, chosen));
        });
    });
    let is_escaped = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let is_closed =
        picked.is_some() || is_escaped || pointer::closes_popup(ctx, frame, Some(owner.rect));
    ui.data_mut(|data| {
        if is_closed {
            data.remove::<Open>(id);
        } else {
            data.insert_temp(id, open);
        }
    });
    if is_closed {
        owner.request_focus();
    }
    picked
}

fn choices_in(
    ui: &mut Ui,
    id: Id,
    open: &mut Open,
    (choices, chosen): (&[Choice], usize),
) -> Option<usize> {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let look = (t!("picker.search"), SearchLook::Header);
    let field = field::search_field(ui, &mut open.typed, look, ui.available_width());
    let is_new = std::mem::take(&mut open.is_new);
    if is_new {
        field.request_focus();
    }
    let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let fitting = fitting(&open.typed, choices.iter().map(|choice| choice.label.as_str()));
    ui.add_space(FIELD_GAP);
    let mut picked = is_entered.then(|| fitting.first().copied()).flatten();
    let mut ids = Vec::new();
    let area = ScrollArea::vertical().id_salt("choices").auto_shrink(false);
    area.show(ui, |ui| {
        for at in &fitting {
            let Some(choice) = choices.get(*at) else { continue };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let row = Look {
                lead: Lead::Chosen(*at == chosen),
                icon: choice.icon.as_ref().map(look::icon),
                tail: &choice.hint,
                ..Look::plain(&choice.label)
            };
            let response = options::row(ui, (id.with(at), rect), &row);
            if response.clicked() {
                picked = Some(*at);
            }
            if (is_new && *at == chosen) || response.gained_focus() {
                response.scroll_to_me(None);
            }
            ids.push(response.id);
        }
    });
    crate::controls::field::walk(ui, &field, &ids);
    picked
}
