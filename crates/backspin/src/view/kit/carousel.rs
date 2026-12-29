use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Icon, Space, Tone};

use super::{Example, example};
use crate::view::{
    Alive, Children, Number, Painted, Read, Roomed, View, button, column, heading, range, row,
    share, stack, text, value,
};

/// One thing at a time out of a few, each as wide as the room: `carousel("What is new", pages)`. The
/// carets, the dots and the arrows go through them, without asking the add-on.
#[track_caller]
pub fn carousel(name: impl Into<String>, own: impl Children) -> View {
    let (name, all) = (name.into(), own.into_views());
    let count = u16::try_from(all.len()).unwrap_or(u16::MAX).max(1);
    let last = f64::from(count - 1);
    let page = value(format!("carousel {name}"), 0.0, 0.0..=last).eases(280);
    let one = |own: View| column(own).width(share(1.0 / f32::from(count)));
    // All of them in one row that is moved along under its window.
    let strip = row(all.into_iter().map(one).collect::<Vec<_>>());
    let strip = strip.gap(0.0).width(share(f32::from(count)));
    let window = stack(strip.at(page.over(0.0, 1.0), 0.0)).cuts();
    let dots = range(name, &page, 0.0..=last).step(1.0).face(|at| {
        let dot = |own: u16| {
            let near = [-1.0, 0.0, 1.0].map(|by| f32::from(own) + by);
            let lit = column(()).size(8.0).corners(Corners::Round).fill(Tone::Accent);
            let lit = lit.opacity(at.along([(near[0], 0.0), (near[1], 1.0), (near[2], 0.0)]));
            stack((column(()).size(8.0).corners(Corners::Round).fill(Color::Line), lit)).size(8.0)
        };
        row((0..count).map(dot).collect::<Vec<_>>()).gap(8.0).pad(4.0)
    });
    let foot = row((turns(&page, count, false), dots, turns(&page, count, true)));
    column((window, foot.gap(Space::Small).stands(Align::Center))).gap(Space::Small)
}

/// The caret to the page before or after: one for each page, and only that of the current one is
/// there.
fn turns(page: &Number, count: u16, is_on: bool) -> View {
    let one = |at: u16| {
        let to = if is_on { at + 1 } else { at.wrapping_sub(1) };
        let icon = if is_on { Icon::CARET_RIGHT } else { Icon::CARET_LEFT };
        let own = button("").icon(icon).quiet().named(format!("{} / {count}", to.wrapping_add(1)));
        let own = if to < count { own.on_click(page.set(to.into())) } else { own.hidden() };
        let here = f32::from(at);
        own.when(!page.between(here - 0.5, here + 0.5), Roomed::gone)
    };
    row((0..count).map(one).collect::<Vec<_>>()).gap(0.0)
}

pub(super) fn examples() -> Vec<Example> {
    let page = |title: &'static str, words: &'static str| {
        column((heading(title), text(words))).pad(Space::Large).fill(Color::Surface)
    };
    let pages = (
        page("Clips by themselves", "Every kill of a match is saved while you play."),
        page("A film in two clicks", "Pick clips on the wall and make one video of them."),
        page("Your own layers", "Put your keys, your mouse or your camera over a clip."),
    );
    vec![example("three pages", carousel("What is new", pages))]
}
