//! Colours, edges, letters: how anything looks beyond what it is.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(fill, "Fill"),
    specimen!(fill_along, "From one side to the other").of("Fill::along"),
    specimen!(fill_around, "From a point outwards").of("Fill::around"),
    specimen!(fill_turning, "Around a point").of("Fill::turning"),
    specimen!(fill_picture, "A picture as the ground").of("Fill::picture"),
    specimen!(fill_over, "One over the other").of("fill"),
    specimen!(tone, "Tones").of("Tone"),
    specimen!(color, "Colours of the theme").of("Color").room(520.0, 300.0),
    specimen!(faded, "Faded"),
    specimen!(own_colors, "Colours of your own").of("Color::Pair"),
    specimen!(edge, "Edge"),
    specimen!(sides, "One side alone").of("Sides"),
    specimen!(corners, "Corners"),
    specimen!(shadow, "Raised and floating").of("raised"),
    specimen!(ink, "Ink"),
    specimen!(muted, "Muted and strong"),
    specimen!(letters_of, "Letters").of("Letters"),
    specimen!(face, "Faces of letters").of("Face"),
    specimen!(most_lines, "At most so many lines").of("most_lines"),
    specimen!(one_line, "One line"),
    specimen!(number_of, "Digits of one width").of("number"),
    specimen!(opacity, "Opacity"),
    specimen!(turn, "Turn"),
    specimen!(scale, "Scale"),
    specimen!(shift, "Shift"),
    specimen!(cuts, "Cuts"),
    specimen!(part, "Part"),
    specimen!(styled, "A look with a name"),
    specimen!(space, "Spaces").of("Space"),
];

/// A look with a name: a function that puts it on.
fn tile(look: Style) -> Style {
    look.pad(Space::Medium).corners(Corners::Card).fill(Color::Surface).edge(1.0, Color::EDGE)
}

/// Grounds and colours.
impl Gallery {
    fn fill(&self) -> View {
        label("Victory").pad(Space::Large).fill(Tone::Good).ink(Color::ON_ACCENT)
    }

    fn fill_along(&self) -> View {
        let night = [Color::Rgba(74, 58, 255, 255), Color::Rgba(214, 72, 190, 255)];
        column(()).height(80.0).corners(Corners::Card).fill(Fill::along(30.0, night))
    }

    fn fill_around(&self) -> View {
        let glow = [Color::Tone(Tone::Accent), Color::Surface];
        column(()).height(80.0).corners(Corners::Card).fill(Fill::around([0.2, 0.0], 0.7, glow))
    }

    fn fill_turning(&self) -> View {
        let wheel = [Tone::Good, Tone::Warning, Tone::Bad, Tone::Good];
        column(()).size(96.0).corners(Corners::Round).fill(Fill::turning([0.5, 0.5], wheel))
    }

    fn fill_picture(&self) -> View {
        let sun = Fill::picture(asset("pictures/dusk.png"), [0.7, 0.6]);
        column(()).height(80.0).corners(Corners::Card).fill(sun)
    }

    fn fill_over(&self) -> View {
        let shade = Fill::along(90.0, [Color::Rgba(0, 0, 0, 0), Color::Rgba(0, 0, 0, 200)]);
        stack(title("Harbor").ink(Color::ON_PICTURE).at(0.0, 1.0).shift(16.0, -12.0))
            .ratio(16.0 / 9.0)
            .corners(Corners::Card)
            .fill([Fill::from(asset("pictures/dusk.png")), shade])
    }

    fn tone(&self) -> View {
        let tones = [Tone::Accent, Tone::Good, Tone::Warning, Tone::Bad, Tone::Neutral];
        row(tones.map(|tone| column(()).size(40.0).corners(Corners::Control).fill(tone)))
    }

    fn color(&self) -> View {
        let swatch = |(name, color): (&str, Color)| {
            let field = column(()).height(40.0).corners(Corners::Control);
            column((field.fill(color).edge(1.0, Color::Line), small(name)))
        };
        let colors = [
            ("Surface", Color::Surface),
            ("GROUND", Color::GROUND),
            ("CONTROL", Color::CONTROL),
            ("FIELD", Color::FIELD),
            ("HOVER", Color::HOVER),
            ("PRESSED", Color::PRESSED),
            ("Line", Color::Line),
            ("EDGE", Color::EDGE),
            ("INK", Color::INK),
            ("Text", Color::Text),
            ("Muted", Color::Muted),
            ("Faint", Color::Faint),
        ];
        grid(4, colors.map(swatch))
    }

    fn faded(&self) -> View {
        let good = Color::Tone(Tone::Good);
        row([1.0, 0.6, 0.3, 0.1].map(|share| column(()).size(40.0).fill(good.faded(share))))
    }

    fn own_colors(&self) -> View {
        let team = Color::Pair([120, 200, 255, 255], [0, 92, 160, 255]);
        heading("Team Harbor").ink(team)
    }

    fn space(&self) -> View {
        let spaces = [Space::Tiny, Space::Small, Space::Medium, Space::Large];
        row(spaces.map(|space| card("Ace").pad(space))).align(Align::Start)
    }
}

/// Edges, corners and shade.
impl Gallery {
    fn edge(&self) -> View {
        row((
            label("Quiet").pad(Space::Medium).edge(1.0, Color::EDGE),
            label("Picked").pad(Space::Medium).edge(2.0, Tone::Accent),
        ))
    }

    fn sides(&self) -> View {
        label("Saturday").pad(Space::Medium).edge(Sides::bottom(2.0), Tone::Accent)
    }

    fn corners(&self) -> View {
        let square = |corners: Corners| {
            column(()).size(64.0).fill(Color::Surface).edge(1.0, Color::EDGE).corners(corners)
        };
        let ticket = Corners::Points([24.0, 4.0, 24.0, 4.0]);
        row([Corners::Control, Corners::Card, Corners::Round, ticket].map(square))
    }

    fn shadow(&self) -> View {
        row((card("Raised").raised(), card("Floating").floating())).gap(Space::Large)
    }

    fn cuts(&self) -> View {
        let sign = label("New").pad(Pads::of(40.0, 4.0)).fill(Tone::Accent).ink(Color::ON_ACCENT);
        stack((
            card("A match with a sign over its corner"),
            sign.at(1.0, 0.0).shift(30.0, 8.0).turn(40.0),
        ))
        .corners(Corners::Card)
        .cuts()
    }

    fn part(&self) -> View {
        picture(asset("pictures/dusk.png")).width(240.0).ratio(16.0 / 9.0).part(0.0, 0.0, 0.6, 1.0)
    }

    fn styled(&self) -> View {
        row((label("Saturday").styled(tile), label("Sunday").styled(tile)))
    }
}

/// Words.
impl Gallery {
    fn ink(&self) -> View {
        row((icon(Icon::TROPHY), label("Won by three"))).ink(Tone::Good)
    }

    fn muted(&self) -> View {
        row((text("As it is"), text("One step back").muted(), text("Bolder").strong()))
    }

    /// How words are set: their size, their weight, the room between the letters.
    fn letters_of(&self) -> View {
        text("ACE").letters(Letters::default().size(48.0).weight(800).spacing(0.1))
    }

    /// The letters themselves. A PC without them draws the app's own.
    fn face(&self) -> View {
        let letters = Letters::default().size(24.0);
        let faces = [Face::App, Face::Narrow, Face::Plain];
        column(faces.map(|face| text("Round 24").letters(letters.face(face))))
    }

    fn most_lines(&self) -> View {
        text("The last round began with two against five, and nobody thought it could be won any more.")
            .letters(Letters::default().most_lines(1))
    }

    fn one_line(&self) -> View {
        label("A long name that has no room and ends in three dots").one_line().width(220.0)
    }

    /// Digits of equal width, so that numbers stand below each other.
    fn number_of(&self) -> View {
        column((text("1,111").number(), text("9,090").number())).align(Align::End)
    }
}

/// The whole of it, and nothing around it moves.
impl Gallery {
    fn opacity(&self) -> View {
        row([1.0, 0.6, 0.3].map(|opacity| card("Ace").opacity(opacity)))
    }

    fn turn(&self) -> View {
        row([0.0, 15.0, 90.0].map(|degrees| icon(Icon::ARROW_UP).size(32.0).turn(degrees)))
    }

    fn scale(&self) -> View {
        row([0.7, 1.0, 1.3].map(|scale| card("Ace").scale(scale))).gap(Space::Large)
    }

    fn shift(&self) -> View {
        row((card("Here"), card("Lifted").shift(0.0, -8.0), card("Here")))
    }
}
