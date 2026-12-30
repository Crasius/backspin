use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Pads, Sides, Space, Tone};

use crate::view::{IntoView, Painted, View, column, label, row, small, stack};

/// What happened one after the other, along a line: `feed([happened("1:05", "Ace").tone(Tone::Good)])`.
#[track_caller]
pub fn feed(events: impl IntoIterator<Item = Happened>) -> View {
    let events: Vec<Happened> = events.into_iter().collect();
    let times: Vec<String> = events.iter().map(|event| event.time.clone()).collect();
    let last = events.len().saturating_sub(1);
    let entry = |(at, event): (usize, Happened)| {
        let dot = column(()).size(10.0).corners(Corners::Round).fill(event.tone);
        let line = event.line.map(|words| small(words).muted());
        let words = column((label(event.title), line, event.more));
        let words =
            words.gap(2.0).pad(Pads { bottom: Space::Medium.into(), ..Pads::of(16.0, 0.0) });
        // The line runs from its dot to the next one.
        let line =
            if at < last { Sides { left: 2.0, ..Sides::default() } } else { Sides::default() };
        let words =
            stack((words.edge(line, Color::Line), dot.at(0.0, 0.0).shift(-4.0, 4.0))).grow();
        let time = small(event.time).number().muted().room_for(times.iter().cloned());
        row((time, words)).gap(Space::Medium).align(backspin_contract::view::Align::Start)
    };
    column(events.into_iter().enumerate().map(entry).collect::<Vec<_>>()).gap(0.0)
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
    pub fn line(mut self, words: impl Into<String>) -> Self {
        self.line = Some(words.into());
        self
    }

    /// Anything else under its words: a clip, a button.
    pub fn more(mut self, view: impl IntoView) -> Self {
        self.more = Some(view.into_view());
        self
    }

    pub const fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}
