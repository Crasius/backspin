//! Detection in the gallery's head: the settings of auto clips that hold for every game, one click
//! away behind a head button at the right end. A game's page keeps only what is its own
//! (`crate::ui::game`, How clips are made).
//!
//! - **The integration port**: where the push games (CS2, Dota 2) send their events, checked when
//!   the user leaves its field, with the fix of a port another program holds. While the port has a
//!   message, the button wears the warning sign in place of the gear, so the warning shows without
//!   colour alone and without opening it.
//!
//! The verdict notes have no switch here or anywhere.

use bsp_i18n::{Text, t, text};
use egui::{Popup, PopupCloseBehavior, Ui, UiBuilder};
use ui_theme::theme::{self, icons, style};
use ui_widgets::controls::buttons::Button;

use crate::logic::fields::{Field, FieldMessage};
use crate::logic::limits;
use crate::page::SettingsPage;
use crate::save::When;
use crate::ui::bind;
use crate::ui::card::{self, Card, Words};

/// The head button's name and its popover's head (module doc).
pub(crate) const DETECTION: Text = text!("group.detection");
/// What the popover's head says: these hold for every game.
const HEAD: Text = text!("detection.head");
/// The popover's width (our own number: a row's label and hint beside the port field).
const WIDTH: f32 = 440.0;
/// The port field's width (our own number: five digits).
const PORT_WIDTH: f32 = 80.0;
pub(crate) const PORT: Text = text!("row.port");

/// The head button at the right end of the head row `ui` and its popover (module doc).
pub(crate) fn head_button(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let palette = theme::palette(ui.ctx());
    let rect = ui.max_rect();
    let mut row = ui.new_child(
        UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let icon = if page.message(Field::GsiPort).is_some() { icons::WARNING } else { icons::GEAR };
    let button = Button::secondary(DETECTION.get()).with_icon(icon).head().show(&mut row);
    Popup::from_toggle_button_response(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(style::popup_frame(&palette).inner_margin(0))
        .width(WIDTH)
        .accessible_name(DETECTION.get())
        .show(|ui| {
            ui.set_width(WIDTH);
            card::inside(ui, Some(HEAD.get()), |ui, card| port(ui, page, card, now));
        });
}

/// The integration port, checked when the user leaves its field.
fn port(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card, now: f64) {
    let field = Field::GsiPort;
    let words = Words::new(PORT.get(), Some(t!("row.port_hint"))).about(t!("explain.port"));
    let mut typed = std::mem::take(&mut page.view.port);
    let left = card.row(ui, words, ui_theme::theme::tokens::SETTINGS_ROW, |ui, label| {
        let edit = egui::TextEdit::singleline(&mut typed).desired_width(PORT_WIDTH);
        ui.add(edit).labelled_by(label).lost_focus()
    });
    page.view.port = typed;
    if left {
        match limits::parse_port(&page.view.port) {
            Ok(port) if port == page.draft.integrations.gsi_port => page.messages.accepted(field),
            Ok(port) => {
                page.draft.integrations.gsi_port = port;
                page.commit(field, When::Now, now);
            }
            Err(refusal) => {
                page.messages.refuse(field, move || FieldMessage::warning(refusal.message()));
            }
        }
    }
    bind::message(ui, page, card, field, now);
}
