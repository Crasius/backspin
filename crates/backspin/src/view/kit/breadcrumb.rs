use backspin_contract::drawing::Color;
use backspin_contract::view::{Icon, Space};

use crate::view::{Alive, Children, FocusSeen, Hover, Painted, View, icon, label, pressable, row};

/// The way to where the user is, a caret between two of its parts:
/// `breadcrumb((crumb("Games").on_click(Self::games), label("Counter-Strike 2")))`.
#[track_caller]
pub fn breadcrumb(crumbs: impl Children) -> View {
    let mut line: Vec<View> = Vec::new();
    for crumb in crumbs.into_views() {
        if !line.is_empty() {
            line.push(icon(Icon::CARET_RIGHT).size(12.0).ink(Color::Faint));
        }
        line.push(crumb);
    }
    row(line).gap(Space::Tiny)
}

/// A part of a [`breadcrumb`] the user can go back to.
#[track_caller]
pub fn crumb(name: impl Into<String>) -> View {
    let name = name.into();
    pressable(name.clone(), label(name))
        .ink(Color::Muted)
        .when(Hover | FocusSeen, |look| look.ink(Color::Text))
}
