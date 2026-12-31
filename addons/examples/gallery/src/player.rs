//! The parts of a clip's player, and what follows its time.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(picture_alone, "Its picture alone").of("Player::picture").room(480.0, 310.0),
    specimen!(picture_row, "Its row of pictures").of("Player::strip").room(620.0, 120.0),
    specimen!(app_controls, "Its controls").of("Player::controls").room(620.0, 120.0),
    specimen!(play_button, "Its play button and its time").of("Player::play_button"),
    specimen!(own_player, "A player of your own").of("player").room(480.0, 392.0),
    specimen!(timeline, "A timeline of your own").of("Player::time").room(480.0, 120.0),
    specimen!(scenes, "Scenes that light up").of("Player::is_between").room(480.0, 160.0),
    specimen!(set_start, "The time for a handler").of("Player::with_time"),
];

/// What the app draws of it.
impl Gallery {
    fn picture_alone(&self) -> View {
        let player = player(ClipId(1));
        player.picture().height(250.0).named("Play or pause").on_click(player.play_or_pause())
    }

    fn picture_row(&self) -> View {
        player(ClipId(1)).starts_at(secs(12)).strip()
    }

    fn app_controls(&self) -> View {
        player(ClipId(1)).starts_at(secs(12)).controls()
    }

    fn play_button(&self) -> View {
        let player = player(ClipId(1)).starts_at(millis(12_400));
        row((player.play_button(), text(player.time_text().decimals(2)).number()))
    }

    /// The parts of one player, put together in another way than the app does.
    fn own_player(&self) -> View {
        let player = player(ClipId(1)).starts_at(secs(9));
        column((
            player.picture().named("Play or pause").on_click(player.play_or_pause()),
            player.strip(),
            row((player.play_button(), text(player.time_text()).number())),
        ))
    }
}

/// What goes with its time.
impl Gallery {
    /// A drag goes through the clip, and the line grows while it plays.
    fn timeline(&self) -> View {
        let player = player(ClipId(1)).starts_at(secs(12));
        let timeline = range("Time", &player, 0.0..=30.0).face(|time| {
            let elapsed = column(()).width(share(time.over(0.0, 1.0))).height(6.0);
            stack(elapsed.fill(Tone::Accent)).width(share(1.0)).fill(Color::Line)
        });
        row((player.play_button(), timeline.grow())).align(Align::Center)
    }

    /// The line of the scene that plays has a bright edge. A click on one plays it.
    fn scenes(&self) -> View {
        let player = player(ClipId(1)).starts_at(secs(4));
        let scene = |name: &str, start: Span, end: Span| {
            let line = row((text(name).grow(), small(start.to_string()).number()));
            pressable(name, card(line))
                .when(player.is_between(start, end), |look| look.edge(2.0, Tone::Accent))
                .on_click((player.go_to(start), player.play()))
        };
        column((
            scene("Smoke", secs(4), secs(9)),
            scene("Push", secs(9), secs(11)),
            scene("Clutch", secs(11), secs(16)),
        ))
    }

    fn set_start(&self) -> View {
        let player = player(ClipId(1)).starts_at(secs(12));
        let start = small(format!("Starts at {}", self.start.get()));
        row((button("Set start").on_click(player.with_time(Self::start_here)), start))
    }

    fn start_here(&self, time: Span) {
        self.start.set(time);
    }
}
