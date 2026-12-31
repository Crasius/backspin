//! What the Viewer stands on and beside (`layout::Places::overlay`), in the frame it shares with the
//! stage of an add-on ([`ui_widgets::layout::stage`]): the scrim over the library, the cards' ground,
//! the arrows to the previous and the next clip, and the key hint line under the card.
//!
//! - **A click on the scrim** closes the Viewer as Escape and the panel's Close do.
//! - **The arrows** stand centred on the card: one click to the clip before or after in the library's
//!   order (Left, Right). Each tooltip names the clip it opens and its key, which is also its spoken
//!   name; at either end of the library it says why there is none.
//! - **The second card's edge** towards the player is dragged to make the card wider or narrower
//!   (`layout`).
//! - **The hint line** shows navigation, playback and cut keys below the player.

use bsp_i18n::t;
use egui::{Id, Rect, Stroke, StrokeKind, Ui};
use ui_theme::theme;
use ui_theme::theme::tokens;
use ui_widgets::controls::splitter::on_line;
use ui_widgets::layout::stage::{self as frame, Hint, Way};

use super::super::Stage;
use super::super::act::Intent;
use super::super::layout::Places;
use crate::logic::keys::Command;
use crate::logic::words::Step;

/// The hint line's parts: words, and key caps named by their key's words (`key_face`).
fn hints(editing: bool) -> [Hint<'static>; 10] {
    [
        Hint::Key("Left"),
        Hint::Key("Right"),
        Hint::Words(t!("hint.switch"), true),
        Hint::Key(t!("keys.space")),
        Hint::Words(t!("hint.play"), true),
        Hint::Key("I"),
        Hint::Key("O"),
        Hint::Words(t!("hint.ends"), true),
        Hint::Key("Esc"),
        Hint::Words(if editing { t!("hint.back") } else { t!("hint.back_to_clips") }, false),
    ]
}

/// The scrim over `rect` and its click (module doc).
pub(super) fn scrim(ui: &Ui, stage: &mut Stage<'_>, rect: Rect) {
    if frame::scrim(ui, rect, ui.scope_id().with("viewer scrim")) {
        stage.intents.push(Intent::Back);
    }
}

/// The card's and the details card's grounds, which keep their clicks.
pub(super) fn cards(ui: &Ui, places: &Places) {
    for (rect, id) in [(places.around.card, "viewer card"), (places.aside, "viewer panel")] {
        frame::card(ui, rect, ui.scope_id().with(id));
    }
}

/// The bar over the second card's edge (module doc).
pub(super) fn panel_line(ui: &Ui, stage: &mut Stage<'_>, places: &Places) {
    let Some(line) = places.panel_line() else { return };
    let (response, to) = on_line(ui, line, t!("viewer.panel_width"));
    // Focused, the arrows are its own.
    stage.sliders.push(response.id);
    if let Some(to) = to {
        *stage.panel_width = places.around.panel_at(to);
    }
}

/// The ground of what add-ons have around or instead of the player.
pub(super) fn ground(ui: &Ui, rect: Rect) -> frame::Ground {
    frame::Ground::new(ui, rect, ui.scope_id().with("viewer ground"))
}

/// The ground of the picture.
pub(super) fn picture(ui: &Ui, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let edge = Stroke::new(1.0, palette.line);
    ui.painter().rect(rect, tokens::RADIUS_MEDIUM, palette.frame, edge, StrokeKind::Inside);
}

/// The arrow to `step`'s clip in `rect` (module doc).
pub(super) fn arrow(ui: &Ui, stage: &mut Stage<'_>, rect: Rect, step: Step) {
    let (way, command) = match step {
        Step::Previous => (Way::Previous, Command::Previous),
        Step::Next => (Way::Next, Command::Next),
    };
    let words = stage.session.neighbour_tips[step.slot()].as_str();
    let leads = stage.session.neighbours[step.slot()].is_some();
    // The same whoever draws the player around it.
    let id = Id::unique(("viewer chevron", step.slot()));
    if frame::arrow(ui, rect, id, (way, words, leads)) {
        stage.intents.push(Intent::Command(command));
    }
}

/// The key hint line in `rect` (module doc); nothing in a narrow window.
pub(super) fn hint(ui: &Ui, rect: Rect, editing: bool) {
    let said = if editing { t!("hint.said_editing") } else { t!("hint.said") };
    frame::hints(ui, rect, ui.scope_id().with("viewer hint"), (&hints(editing), said));
}
