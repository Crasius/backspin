//! Typing over a line's name ([`super`], module doc).

use backspin_contract::view::{Node, On, Value};
use bsp_i18n::t;
use bsp_view::Id;
use egui::text::{CCursor, CCursorRange};
use egui::{Key, Rect, Response, TextEdit, Ui};
use ui_widgets::controls::field;

use super::{focus_line, own};
use crate::painter::Drawer;
use crate::stage::eid;

/// What a user types over a line's name.
#[derive(Clone, Debug)]
pub(super) struct Naming {
    pub text: String,
    /// The field takes the keyboard and selects its words when it is drawn next.
    is_new: bool,
    /// The name went to the add-on: the line shows it until the add-on has answered.
    pub sent: Option<Sent>,
}

#[derive(Clone, Debug)]
pub(super) struct Sent {
    /// `Places::answers` then.
    answers: u64,
    /// The name the line had.
    before: String,
    /// The add-on asked for it, and says itself when it is done.
    is_asked: bool,
}

fn kept_id(id: Id) -> egui::Id {
    eid(id.with("naming"))
}

/// Opens the name of the line `id` for typing.
pub(super) fn start(ui: &Ui, id: Id, label: &str) {
    keep(ui, id, Some(Naming { text: label.to_owned(), is_new: true, sent: None }));
}

fn keep(ui: &Ui, id: Id, naming: Option<Naming>) {
    ui.data_mut(|data| match naming {
        Some(naming) => {
            data.insert_temp(kept_id(id), naming);
        }
        None => data.remove::<Naming>(kept_id(id)),
    });
}

/// What is typed over the name of `node`, when it is: by the user's wish or the add-on's.
pub(super) fn naming(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id) -> Option<Naming> {
    let label = own(node).label;
    let is_asked = node.look.is_renaming;
    let Some(mut naming) = ui.data(|data| data.get_temp::<Naming>(kept_id(id))) else {
        let asked = Naming { text: label.to_owned(), is_new: true, sent: None };
        return is_asked.then_some(asked);
    };
    let Some(sent) = &naming.sent else { return Some(naming) };
    let is_taken = if sent.is_asked { !is_asked } else { label != sent.before };
    if is_taken {
        keep(ui, id, None);
        return None;
    }
    if sent.answers < d.answers {
        // The name was refused: the field takes the keyboard back.
        naming.is_new = true;
        naming.sent = None;
    }
    Some(naming)
}

/// The field over a line's name.
pub(super) fn type_name(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (mut naming, place): (Naming, Rect),
) {
    let words = (t!("item.name_hint"), d.stage.naming.unwrap_or(t!("item.name")));
    let response = ui_widgets::within(ui, place, |ui| {
        field::text_field(ui, &mut naming.text, words, place.size())
    });
    if std::mem::take(&mut naming.is_new) {
        response.request_focus();
        response.scroll_to_me(None);
        select_all(ui, &response, naming.text.chars().count());
    }
    if response.lost_focus() {
        let theirs = own(node).label;
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            theirs.clone_into(&mut naming.text);
        }
        focus_line(ui, id);
        if naming.text.trim() == theirs && !node.look.is_renaming {
            keep(ui, id, None);
            return;
        }
        d.act(node, On::Rename, Value::Text(naming.text.trim().to_owned()));
        let is_asked = node.look.is_renaming;
        naming.sent = Some(Sent { answers: d.answers, before: theirs.to_owned(), is_asked });
    }
    keep(ui, id, Some(naming));
}

fn select_all(ui: &Ui, response: &Response, chars: usize) {
    let mut state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(chars));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), response.id);
}
