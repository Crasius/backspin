//! Another look while something is so.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(hover, "Under the pointer").of("Hover"),
    specimen!(pressed, "Pressed").of("Pressed"),
    specimen!(focus, "With the keyboard").of("FocusSeen"),
    specimen!(focus_within, "With the keyboard in it").of("FocusWithin"),
    specimen!(checked, "Checked").of("Checked"),
    specimen!(open, "Open").of("Open"),
    specimen!(empty_field, "Empty").of("Empty"),
    specimen!(unsent, "Not sent yet").of("Unsent"),
    specimen!(renaming, "Renaming").of("Renaming"),
    specimen!(selected, "Selected").of("Selected"),
    specimen!(disabled, "Disabled").of("Disabled"),
    specimen!(busy, "Busy").of("Busy"),
    specimen!(invalid, "Invalid").of("Invalid"),
    specimen!(read_only, "Read only").of("ReadOnly"),
    specimen!(of_your_data, "Your own data").of("when"),
    specimen!(joined, "Joined states").of("when"),
    specimen!(within_card, "Of the card around it").of("within"),
    specimen!(anywhere_else, "Of something elsewhere").of("anywhere"),
    specimen!(light_and_dark, "Light and dark").of("Dark"),
    specimen!(high_place, "In a high place").of("high").room(380.0, 200.0),
    specimen!(low_place, "In a low place").of("low").room(380.0, 200.0),
    specimen!(less_motion, "Less motion").of("LessMotion"),
    specimen!(window_behind, "Window behind another").of("WindowBehind"),
    specimen!(game_runs, "While a game runs").of("GameRuns"),
];

/// What the hand does.
impl Gallery {
    fn hover(&self) -> View {
        card("Last stand at the harbor").when(Hover, |look| look.edge(1.0, Tone::Accent)).eases(120)
    }

    fn pressed(&self) -> View {
        pressable("Open", card("Last stand at the harbor"))
            .when(Pressed, |look| look.fill(Color::PRESSED).scale(0.97))
            .on_click(Self::save)
    }

    fn focus(&self) -> View {
        pressable("Open", card("Last stand at the harbor"))
            .when(FocusSeen, |look| look.ink(Tone::Accent))
            .on_click(Self::save)
    }

    fn focus_within(&self) -> View {
        card((label("Name"), field(&self.name).named("Name")))
            .when(FocusWithin, |look| look.edge(1.0, Tone::Accent))
    }
}

/// What a control says of itself.
impl Gallery {
    fn checked(&self) -> View<bool> {
        toggleable("Loud", &self.is_off, card(icon(Icon::SPEAKER_HIGH)).width(48.0))
            .when(Checked, |look| look.fill(Tone::Accent).ink(Color::ON_ACCENT))
    }

    fn open(&self) -> View {
        let more = flag("more").starts_on();
        button("Filter")
            .opens(&more, text("Only clips with a kill"))
            .on_click(more.flip())
            .when(Open, |look| look.edge(1.0, Tone::Accent))
    }

    fn empty_field(&self) -> View<String> {
        text_field("").placeholder("A name first").when(Empty, |look| look.edge(1.0, Tone::Warning))
    }

    fn unsent(&self) -> View<String> {
        field(&self.name).named("Name").when(Unsent, |look| look.edge(1.0, Tone::Accent))
    }

    fn renaming(&self) -> View {
        item("Aces", ()).on_rename(Self::typed).renaming(true)
    }

    fn selected(&self) -> View {
        column((card("Harbor").selected(true), card("Old Mill")))
    }

    fn disabled(&self) -> View {
        button("Send").disabled("Type the address first")
    }

    fn busy(&self) -> View {
        card("Sending 3 clips").busy(true).when(Busy, |look| look.opacity(0.6))
    }

    fn invalid(&self) -> View<String> {
        text_field("harbor.example").named("Address").invalid("An address begins with https://")
    }

    fn read_only(&self) -> View<String> {
        text_field("https://example.com/clip/8Jk2").named("Link").read_only()
    }
}

/// What your data and the neighbours say.
impl Gallery {
    /// Any `bool` is a condition: a value of yours, a field of what the row is about.
    fn of_your_data(&self) -> View {
        let result = |score: &str, is_won: bool| {
            card(score)
                .when(is_won, |look| look.edge(1.0, Tone::Good))
                .when(!is_won, Painted::muted)
        };
        row((result("13 : 11", true), result("7 : 13", false), result("13 : 4", true)))
    }

    /// `&` is both, `|` one of them, `!` the opposite.
    fn joined(&self) -> View {
        let map = |name: &str, is_selected: bool| {
            card(name).selected(is_selected).when(Hover & !Selected, |look| look.fill(Color::HOVER))
        };
        column((map("Harbor", true), map("Old Mill", false)))
    }

    fn within_card(&self) -> View {
        let play = button("Play").hidden();
        card(row((
            label("Last stand at the harbor").grow(),
            play.when(within("clip", Hover | FocusWithin), Painted::shown),
        )))
        .group("clip")
    }

    fn anywhere_else(&self) -> View {
        let team = |name: &str| chip(name).group(name);
        let score_line = |name: &str, score: &[f32]| {
            kit::spark(score.iter().copied())
                .opacity(0.3)
                .when(anywhere(name, Hover), |look| look.opacity(1.0))
        };
        column((
            row((team("Tide"), team("Ember"))),
            score_line("Tide", &[1.0, 3.0, 4.0, 8.0, 13.0]),
            score_line("Ember", &[2.0, 4.0, 7.0, 7.0, 9.0]),
        ))
    }
}

/// What is around the view.
impl Gallery {
    fn light_and_dark(&self) -> View {
        card("In the light theme it stands higher")
            .when(Light, |look| look.raised().edge(0.0, Color::Line))
    }

    fn low_place(&self) -> View {
        column((title("Harbor"), text("Won with 13 to 11").when(low(300.0), Roomed::gone)))
    }

    fn high_place(&self) -> View {
        column((title("Harbor"), text("Won with 13 to 11").when(high(300.0), Roomed::strong)))
    }

    fn less_motion(&self) -> View {
        let turning = clock("turning", secs(2)).repeats();
        icon(Icon::CIRCLE_NOTCH)
            .turn(turning.over(0.0, 360.0))
            .when(LessMotion, |look| look.turn(0.0))
    }

    fn window_behind(&self) -> View {
        card("Live: 7 to 5").when(WindowBehind, |look| look.opacity(0.4))
    }

    fn game_runs(&self) -> View {
        card("Your next match").when(GameRuns, |look| look.edge(1.0, Tone::Good))
    }
}
