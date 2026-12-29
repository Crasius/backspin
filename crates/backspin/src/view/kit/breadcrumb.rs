use backspin_contract::drawing::Color;
use backspin_contract::view::{Icon, Space};

use super::{Example, example};
use crate::view::{Alive, Children, FocusSeen, Hover, Painted, View, icon, label, pressable, row};

/// The way to where the user is, a caret between two of its parts:
/// `breadcrumb((crumb("Games").on_click(Self::games), label("Counter-Strike 2")))`.
#[track_caller]
pub fn breadcrumb(own: impl Children) -> View {
    let mut all: Vec<View> = Vec::new();
    for own in own.into_views() {
        if !all.is_empty() {
            all.push(icon(Icon::CARET_RIGHT).size(12.0).ink(Color::Faint));
        }
        all.push(own);
    }
    row(all).gap(Space::Tiny)
}

/// A part of a [`breadcrumb`] the user can go back to.
#[track_caller]
pub fn crumb(name: impl Into<String>) -> View {
    let name = name.into();
    pressable(name.clone(), label(name))
        .ink(Color::Muted)
        .when(Hover | FocusSeen, |own| own.ink(Color::Text))
}

pub(super) fn examples() -> Vec<Example> {
    let to = |name: &str| crumb(name).on_click(|| ());
    let way = (to("Games"), to("Counter-Strike 2"), label("Mirage"));
    vec![example("two levels up", breadcrumb(way))]
}
