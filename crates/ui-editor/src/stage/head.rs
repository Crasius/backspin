//! Trim's head: the app's one page head (`ui_widgets::layout::panel::page_head_in`: 56 px, the
//! head's side padding and gap, every part centred on the 55 px above the bottom line): the back
//! button, "Trim" as the page's title and the clip's events, which end in an ellipsis with the
//! whole line as their tooltip. The Viewer has no head: it stands over the library
//! ([`super::viewer`]).
//!
//! The head is the window's title bar: its row ends the gap before the caption buttons, and a cut
//! line keeps the pointer for its tooltip (`title_bar::hole`).

use bsp_i18n::t;
use egui::{Rect, Response, Ui};
use ui_base::platform::title_bar;
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::Stage;
use super::act::Intent;

/// Trim's head in `rect`: back to the clip, "Trim" and the clip's events.
pub(super) fn trim(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let events = stage.session.events.clone();
    panel::page_head_in(ui, rect, |ui| {
        if Button::icon(icons::CARET_LEFT, t!("trim.back")).head().show(ui).clicked() {
            stage.intents.push(Intent::Back);
        }
        panel::head_title(ui, t!("trim.title"));
        let room = ui.available_width();
        elided(ui, &events, (TypeRole::Body, palette.text_secondary), room);
    });
}

/// `words` in `role` and `ink`, `room` wide at most; cut with an ellipsis and the whole as the
/// tooltip when it does not fit.
fn elided(ui: &mut Ui, words: &str, (role, ink): (TypeRole, egui::Color32), room: f32) -> Response {
    let galley = text::line(ui, words, role.font(), ink, room.max(0.0));
    let is_cut = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, words));
    ui.painter().galley(rect.min, galley, ink);
    if is_cut {
        title_bar::hole(ui.ctx(), rect);
        response.on_hover_text(words)
    } else {
        response
    }
}
