use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Icon, Space, Tone};

use crate::view::{
    Alive, Children, Number, Painted, Read, Roomed, View, button, column, range, row, share, stack,
    value,
};

/// One thing at a time out of a few, each as wide as the room: `carousel("What is new", pages)`. The
/// carets, the dots and the arrows go through them, without asking the add-on.
#[track_caller]
pub fn carousel(name: impl Into<String>, pages: impl Children) -> View {
    let (name, pages) = (name.into(), pages.into_views());
    let count = u16::try_from(pages.len()).unwrap_or(u16::MAX).max(1);
    let last = f64::from(count - 1);
    let page = value(format!("carousel {name}"), 0.0, 0.0..=last).eases(280);
    let one_wide = |page: View| column(page).width(share(1.0 / f32::from(count)));
    // All of them in one row that is moved along under its window.
    let strip = row(pages.into_iter().map(one_wide).collect::<Vec<_>>());
    let strip = strip.gap(0.0).width(share(f32::from(count)));
    let window = stack(strip.at(page.over(0.0, 1.0), 0.0)).cuts();
    let dots = range(name, &page, 0.0..=last).step(1.0).face(|at| {
        let dot = |page: u16| {
            let near = [-1.0, 0.0, 1.0].map(|by| f32::from(page) + by);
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
    let caret = |at: u16| {
        let to = if is_on { at + 1 } else { at.wrapping_sub(1) };
        let icon = if is_on { Icon::CARET_RIGHT } else { Icon::CARET_LEFT };
        let turn = button("").icon(icon).quiet().named(format!("{} / {count}", to.wrapping_add(1)));
        let turn = if to < count { turn.on_click(page.set(to.into())) } else { turn.hidden() };
        let here = f32::from(at);
        turn.when(!page.between(here - 0.5, here + 0.5), Roomed::gone)
    };
    row((0..count).map(caret).collect::<Vec<_>>()).gap(0.0)
}
