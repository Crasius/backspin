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
//! - **No room**: the words "Own look" give way to the reset, which says the same with the dot beside it.
//! - **Who does not follow** the look of all games says [`keep`]: the games with one of their own.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, Vec2, WidgetInfo, pos2};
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

/// Which games keep a look of their own when the one for all games changes, by their `names`; `None` without
/// one.
pub fn keep(names: &[String]) -> Option<String> {
    Some(match names {
        [] => return None,
        [name] => t!("whose.keeps", name = name.as_str()),
        [one, other] => t!("whose.both_keep", one = one.as_str(), other = other.as_str()),
        many => t!("whose.many_keep", count = many.len()),
    })
}

/// The line in `rect`, its words centred on the rect's middle; whether its reset was clicked.
pub fn line(ui: &mut Ui, rect: Rect, line: Line<'_>) -> bool {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let ink = palette.text_secondary;
    let middle = rect.center().y;
    let dot = Rect::from_min_size(
        pos2(rect.left(), middle - tokens::STATUS_DOT / 2.0),
        Vec2::splat(tokens::STATUS_DOT),
    );
    let (words, left, action) = match line {
        Line::Follows(words) => (words, rect.left(), 0.0),
        Line::Own { reset, .. } => {
            ui.painter().circle_filled(dot.center(), dot.width() / 2.0, palette.accent);
            let action = tokens::SPACE_S + buttons::inline_action_width(ui, reset);
            (OWN.get(), dot.right() + tokens::GAP_6, action)
        }
        Line::BuiltIn => (BUILT_IN.get(), rect.left(), 0.0),
    };
    let galley = text::line(ui, words, font, ink, (rect.right() - left - action).max(0.0));
    let gives_way = galley.elided && action > 0.0;
    let label = if gives_way {
        dot
    } else {
        Rect::from_min_size(pos2(left, middle - galley.size().y / 2.0), galley.size())
    };
    let told = ui.interact(
        label,
        Id::unique(("overlay whose line", std::mem::discriminant(&line))),
        Sense::hover(),
    );
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    if !gives_way {
        ui.painter().galley(label.min, galley, ink);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_to_two_games_are_named_and_more_are_counted() {
        let names = ["Counter-Strike 2", "VALORANT", "Apex Legends"].map(str::to_owned);
        let said: Vec<_> = (0..=3).map(|count| keep(&names[..count])).collect();
        let said: Vec<_> = said.iter().map(Option::as_deref).collect();
        let two = "Counter-Strike 2 and VALORANT keep their own look.";
        let one = "Counter-Strike 2 keeps its own look.";
        assert_eq!(said, [None, Some(one), Some(two), Some("3 games keep their own look.")]);
    }
}
