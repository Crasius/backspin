//! Where things stand, and how much room they take.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(row, "Row"),
    specimen!(column, "Column"),
    specimen!(wrap, "Wrap"),
    specimen!(grid, "Grid"),
    specimen!(cells_from, "As many columns as fit").room(520.0, 300.0),
    specimen!(span, "One cell over two columns"),
    specimen!(table, "Table"),
    specimen!(columns, "Widths of columns"),
    specimen!(two_halves, "Two halves of a page").of("columns").room(560.0, 300.0),
    specimen!(stack, "Stack").room(300.0, 300.0),
    specimen!(by, "Which point stands there"),
    specimen!(split, "Split").room(480.0, 140.0),
    specimen!(scroll, "Scroll").room(380.0, 120.0),
    specimen!(scrolls, "Scroll across").room(380.0, 120.0),
    specimen!(sticks, "A head that stays").room(380.0, 130.0),
    specimen!(spacer, "Spacer"),
    specimen!(gap, "Gap"),
    specimen!(gaps, "Gaps across and down").room(200.0, 300.0),
    specimen!(pad, "Pad"),
    specimen!(align, "Align"),
    specimen!(stands, "One stands elsewhere"),
    specimen!(spread, "Spread"),
    specimen!(grow, "Grow"),
    specimen!(grow_by, "Shares of what is left"),
    specimen!(share, "Share of the room"),
    specimen!(ratio, "Ratio").room(240.0, 300.0),
    specimen!(least_and_most, "At least and at most").of("min_width"),
    specimen!(goes_first, "What goes first").room(200.0, 100.0),
    specimen!(when_wide, "Beside where there is room").of("wide").room(480.0, 300.0),
    specimen!(when_narrow, "Below where there is none").of("narrow").room(240.0, 300.0),
];

/// Side by side, below each other, over each other.
impl Gallery {
    fn row(&self) -> View {
        row((card("First"), card("Second"), card("Third")))
    }

    fn column(&self) -> View {
        column((card("First"), card("Second"), card("Third")))
    }

    fn wrap(&self) -> View {
        wrap(
            ["Ace", "Clutch", "Wallbang", "No scope", "Flick", "Last bullet", "Jump shot"]
                .map(chip),
        )
    }

    fn grid(&self) -> View {
        grid(3, ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(card))
    }

    fn cells_from(&self) -> View {
        grid(1, ["Mon", "Tue", "Wed", "Thu", "Fri"].map(card)).cells_from(140.0)
    }

    fn span(&self) -> View {
        grid(2, (card("The best of the week").span(2), card("Saturday"), card("Sunday")))
    }

    fn table(&self) -> View {
        table(
            [("Nova Quill", 21), ("Juno Pike", 9), ("Wren", 14)].map(|(name, kills)| {
                row((label(name), text(kills).number(), small("Harbor").muted()))
            }),
        )
    }

    /// How wide each column of a grid or a table is: in points, a share of the rest, or as it needs.
    fn columns(&self) -> View {
        grid(3, (card("80"), card("What is left"), card("As it needs"))).columns([
            Column::Points(80.0),
            Column::Share(1.0),
            Column::Fit,
        ])
    }

    fn two_halves(&self) -> View {
        columns(240.0, section("Picture", card("60 fps")), section("Sound", card("Two tracks")))
    }

    fn stack(&self) -> View {
        stack((
            picture(asset("pictures/dusk.png")).width(share(1.0)).ratio(16.0 / 9.0),
            chip("Ace").at(1.0, 0.0).shift(-8.0, 8.0),
            button("Play").icon(Icon::PLAY).primary().at(0.5, 0.5),
        ))
    }

    fn by(&self) -> View {
        let line = column(()).width(share(1.0)).height(2.0).fill(Color::Line);
        let at = |time: f32, words: &str| chip(words).at(time, 0.5).by(0.5, 0.5);
        stack((line.at(0.0, 0.5), at(0.25, "0:15"), at(0.75, "0:45"))).height(32.0)
    }

    fn split(&self) -> View {
        split(0.4, card("The list"), card("What is picked")).grow()
    }

    fn scroll(&self) -> View {
        scroll((1..=20).map(|at| card(format!("Match {at}"))).collect::<Vec<_>>())
    }

    fn scrolls(&self) -> View {
        scroll((1..=20).map(|at| card(format!("Match {at}"))).collect::<Vec<_>>())
            .scrolls(Scrolls::across())
            .height(64.0)
    }

    fn sticks(&self) -> View {
        let day = |name: &str| column((heading(name).sticks(), card("Match 1"), card("Match 2")));
        scroll((day("Saturday"), day("Sunday")))
    }

    fn spacer(&self) -> View {
        row((title("Matches"), spacer(), button("Reload").quiet()))
    }
}

/// The room between and around things.
impl Gallery {
    fn gap(&self) -> View {
        column((
            row((card("Close"), card("together"))).gap(Space::Tiny),
            row((card("Far"), card("apart"))).gap(40.0),
        ))
    }

    fn gaps(&self) -> View {
        wrap(["Ace", "Clutch", "Flick", "Wallbang", "No scope"].map(chip)).gaps(4.0, 16.0)
    }

    fn pad(&self) -> View {
        row((
            label("Even").pad(Space::Medium).fill(Color::Surface),
            label("Wide").pad(Pads::of(32.0, 8.0)).fill(Color::Surface),
            label("Below").pad(Pads::bottom(24.0)).fill(Color::Surface),
        ))
        .align(Align::Start)
    }

    fn align(&self) -> View {
        let pair = |align| row((card(display("7")), small("wins"))).align(align);
        row((pair(Align::Start), pair(Align::Center), pair(Align::End))).gap(Space::Large)
    }

    fn stands(&self) -> View {
        column((
            card("Nice round!").stands(Align::Start),
            card("Thanks").stands(Align::End),
            small("Today 21:40").stands(Align::Center),
        ))
    }

    fn spread(&self) -> View {
        let three = || ["1", "2", "3"].map(chip);
        column((
            row(three()).spread(Spread::Start),
            row(three()).spread(Spread::Center),
            row(three()).spread(Spread::End),
            row(three()).spread(Spread::Between),
        ))
    }

    fn grow(&self) -> View {
        row((card("Takes the rest").grow(), card("Fits")))
    }

    fn grow_by(&self) -> View {
        row((card("Two shares").grow_by(2.0), card("One").grow_by(1.0)))
    }

    fn share(&self) -> View {
        column((card("Half").width(share(0.5)), card("240 points").width(240.0)))
    }

    fn ratio(&self) -> View {
        column(()).ratio(16.0 / 9.0).fill(Color::Surface)
    }

    fn least_and_most(&self) -> View {
        row((card("OK").min_width(100.0), card("No wider than this").max_width(100.0)))
    }

    fn goes_first(&self) -> View {
        row((
            button("Play"),
            button("Export").goes_first(1),
            button("Share").goes_first(2),
            button("Delete").goes_first(3),
        ))
    }

    fn when_wide(&self) -> View {
        column((card("The list").grow(), card("What is picked").grow()))
            .when(wide(400.0), Roomed::across)
    }

    fn when_narrow(&self) -> View {
        row((card("The list").grow(), card("What is picked").grow()))
            .when(narrow(400.0), Roomed::down)
    }
}
