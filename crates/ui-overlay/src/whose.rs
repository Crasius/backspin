//! The line beside "Overlay for" in the settings' page and under "Look of" in the editor's
//! inspector: whether the overlay shown follows another look or has one of its own, in the same
//! words in both places.
//!
//! - **Follows**: "Follows All games" (a game without its own look), "Follows Counter-Strike 2"
//!   (a clip without its own look of a game with one). Nothing to click: the first change makes
//!   the look its own, and the line turns at that moment.
//! - **Own look**: the settings' own-value dot in the accent, "Own look", and the reset at the
//!   line's end, the app's inline action (`ui_widgets::controls::buttons::inline_action`), which
//!   makes the look follow again ("Reset", or in the editor's narrower grammar "Reset to
//!   Counter-Strike 2"). Ctrl+Z on the page brings it back.
//! - **Built-in look**: the overlay for all games while it is the look the app ships.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, WidgetInfo, pos2};
use ui_theme::text;
use ui_theme::theme::{
    self,
    tokens::{self, TypeRole},
};
use ui_widgets::controls::buttons;

/// The words of an own look.
pub const OWN: Text = text!("whose.own");
/// The words of the overlay for all games while it is the shipped one.
pub const BUILT_IN: Text = text!("whose.built_in");
/// The reset of the overlay for all games, as screen readers name it.
pub const RESET_BUILT_IN: Text = text!("whose.reset_built_in");

/// What the line says (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line<'a> {
    /// "Follows " and the look's name, already joined.
    Follows(&'a str),
    /// A look of its own: the reset's visible words and its name for screen readers.
    Own { reset: &'a str, name: &'a str },
    /// The overlay for all games as shipped.
    BuiltIn,
}

/// "Follows `name`".
pub fn follows(name: &str) -> String {
    t!("whose.follows", name)
}

/// "Reset to `name`".
pub fn reset_to(name: &str) -> String {
    t!("whose.reset_to", name)
}

/// The line in `rect`, its words centred on the rect's middle; whether its reset was clicked.
pub fn line(ui: &mut Ui, rect: Rect, line: Line<'_>) -> bool {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let ink = palette.text_secondary;
    let middle = rect.center().y;
    let mut left = rect.left();
    let words = match line {
        Line::Follows(words) => words,
        Line::Own { .. } => {
            let dot = tokens::STATUS_DOT;
            ui.painter().circle_filled(pos2(left + dot / 2.0, middle), dot / 2.0, palette.accent);
            left += dot + tokens::GAP_6;
            OWN.get()
        }
        Line::BuiltIn => BUILT_IN.get(),
    };
    let galley = text::line(ui, words, font, ink, (rect.right() - left).max(0.0));
    let label = Rect::from_min_size(pos2(left, middle - galley.size().y / 2.0), galley.size());
    let told = ui.interact(
        label,
        Id::unique(("overlay whose line", std::mem::discriminant(&line))),
        Sense::hover(),
    );
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(label.min, galley, ink);
    let Line::Own { reset, name } = line else { return false };
    // The app's one inline action (`buttons::inline_action`).
    let right = label.right() + tokens::SPACE_S + buttons::inline_action_width(ui, reset);
    buttons::inline_action(ui, pos2(right, middle), (reset, name), true)
        .on_hover_text(name)
        .clicked()
}

/// The width [`line()`] takes for `line`, for a head that plans its room.
pub fn width(ui: &Ui, line: Line<'_>) -> f32 {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let measure = |words: &str| {
        text::line(ui, words, font.clone(), palette.text_secondary, f32::INFINITY).size().x
    };
    match line {
        Line::Follows(words) => measure(words),
        Line::BuiltIn => measure(BUILT_IN.get()),
        Line::Own { reset, .. } => {
            let action = buttons::inline_action_width(ui, reset);
            tokens::STATUS_DOT + tokens::GAP_6 + measure(OWN.get()) + tokens::SPACE_S + action
        }
    }
}
