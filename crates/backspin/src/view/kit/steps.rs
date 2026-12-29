use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Icon, Space, Tone};

use super::{Example, example};
use crate::view::{Alive, Painted, Roomed, View, column, icon, label, narrow, row, small, stack};

/// The steps of something that takes a few, and at which of them the user is, the first at 0:
/// `steps(["Folder", "Quality", "Done"], 1)`. Where it is narrow only the current one keeps its
/// name.
#[track_caller]
pub fn steps(names: impl IntoIterator<Item = impl Into<String>>, now: usize) -> View {
    const SIDE: f32 = 24.0;
    let mut all: Vec<View> = Vec::new();
    for (at, name) in names.into_iter().enumerate() {
        if at > 0 {
            let color = if at <= now { Color::Tone(Tone::Accent) } else { Color::Line };
            all.push(column(()).height(2.0).min_width(12.0).grow().fill(color));
        }
        let (is_done, is_now) = (at < now, at == now);
        let sign = if is_done {
            icon(Icon::CHECK).size(14.0)
        } else {
            small(format!("{}", at + 1)).number()
        };
        let mark = stack(sign.align(Align::Center)).size(SIDE).corners(Corners::Round);
        let mark = if is_done {
            mark.fill(Tone::Accent).ink(Color::ON_ACCENT)
        } else if is_now {
            mark.edge(2.0, Tone::Accent).ink(Color::Text)
        } else {
            mark.edge(1.0, Color::EDGE).ink(Color::Muted)
        };
        let words = label(name.into()).one_line();
        let words = if is_now { words } else { words.muted().when(narrow(420.0), Roomed::gone) };
        all.push(row((mark, words)).gap(Space::Small));
    }
    row(all).gap(Space::Small)
}

pub(super) fn examples() -> Vec<Example> {
    let names = ["Folder", "Quality", "Done"];
    vec![example("the second of three", steps(names, 1)), example("all done", steps(names, 3))]
}
