use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Cursor, Icon};

use super::{Example, example};
use crate::view::{
    Alive, FocusSeen, Hover, IntoView, Painted, Pressed, Read, View, column, icon, letters,
    picture, range, share, stack, value,
};

/// Two of the same size over each other, and a line the user wipes from one to the other:
/// `compare("Before and after", picture(before), picture(after))`.
#[track_caller]
pub fn compare(name: impl Into<String>, before: impl IntoView, after: impl IntoView) -> View {
    let name = name.into();
    let at = value(format!("compare {name}"), 50.0, 0.0..=100.0);
    let [before, after] = [before.into_view(), after.into_view()].map(|own| own.width(share(1.0)));
    let face = range(name, &at, 0.0..=100.0).step(5.0).unit("%").face(|at| {
        let across = at.over(0.0, 1.0);
        let line = column(()).width(2.0).height(share(1.0)).fill(Color::ON_PICTURE);
        let handle = stack(icon(Icon::CARET_RIGHT).size(14.0).align(Align::Center))
            .size(28.0)
            .corners(Corners::Round)
            .fill(Color::ON_PICTURE)
            .ink(Color::Rgba(0, 0, 0, 255))
            .raised()
            .shift(at.over(-14.0, 14.0), 0.0);
        stack((
            after,
            column(before).part(0.0, 0.0, across.clone(), 1.0),
            line.at(across.clone(), 0.0),
            handle.at(across, 0.5),
        ))
        .cursor(Cursor::SizeAcross)
        .when(Hover | Pressed | FocusSeen, |own| own.opacity(1.0))
    });
    face.into_view()
}

pub(super) fn examples() -> Vec<Example> {
    let one = |name: &str| picture(letters(name)).height(140.0);
    vec![example("two pictures", compare("Before and after", one("Before"), one("After")))]
}
