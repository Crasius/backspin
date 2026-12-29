use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Pads, Sides, Space, Tone};

use super::{Example, example};
use crate::view::{IntoView, Painted, View, column, label, row, small, stack};

/// What happened one after the other, along a line: `feed([happened("1:05", "Ace").tone(Tone::Good)])`.
#[track_caller]
pub fn feed(own: impl IntoIterator<Item = Happened>) -> View {
    let all: Vec<Happened> = own.into_iter().collect();
    let times: Vec<String> = all.iter().map(|own| own.time.clone()).collect();
    let last = all.len().saturating_sub(1);
    let one = |(at, own): (usize, Happened)| {
        let dot = column(()).size(10.0).corners(Corners::Round).fill(own.tone);
        let words = column((label(own.title), own.line.map(|own| small(own).muted()), own.more));
        let words =
            words.gap(2.0).pad(Pads { bottom: Space::Medium.into(), ..Pads::of(16.0, 0.0) });
        // The line runs from its dot to the next one.
        let line =
            if at < last { Sides { left: 2.0, ..Sides::default() } } else { Sides::default() };
        let words =
            stack((words.edge(line, Color::Line), dot.at(0.0, 0.0).shift(-4.0, 4.0))).grow();
        let time = small(own.time).number().muted().room_for(times.iter().cloned());
        row((time, words)).gap(Space::Medium).align(backspin_contract::view::Align::Start)
    };
    column(all.into_iter().enumerate().map(one).collect::<Vec<_>>()).gap(0.0)
}

/// One line of a [`feed`]: when, and what.
pub fn happened(time: impl Into<String>, title: impl Into<String>) -> Happened {
    let (time, title) = (time.into(), title.into());
    Happened { time, title, line: None, more: None, tone: Tone::Neutral }
}

/// See [`happened`].
#[must_use = "it stands in a `feed(..)`"]
pub struct Happened {
    time: String,
    title: String,
    line: Option<String>,
    more: Option<View>,
    tone: Tone,
}

impl Happened {
    /// More about it, in quiet words.
    pub fn line(mut self, own: impl Into<String>) -> Self {
        self.line = Some(own.into());
        self
    }

    /// Anything else under its words: a clip, a button.
    pub fn more(mut self, own: impl IntoView) -> Self {
        self.more = Some(own.into_view());
        self
    }

    pub const fn tone(mut self, own: Tone) -> Self {
        self.tone = own;
        self
    }
}

pub(super) fn examples() -> Vec<Example> {
    let round = [
        happened("0:12", "First blood").line("with the Desert Eagle").tone(Tone::Accent),
        happened("0:48", "Bomb planted").line("on A"),
        happened("1:05", "Ace").line("five in eleven seconds").tone(Tone::Good),
    ];
    vec![example("a round", feed(round))]
}
