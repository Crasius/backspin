//! What moves: looks that run to their new one, and clocks. The app does it, and the add-on sleeps.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(eases, "Runs to its new look"),
    specimen!(spring, "With a swing").of("Ease::spring"),
    specimen!(appears, "Comes in"),
    specimen!(appears_after, "One after the other"),
    specimen!(folds, "Folds away").of("gone"),
    specimen!(pulse, "Pulse").of("clock"),
    specimen!(spinner, "Spinner").of("clock"),
    specimen!(along, "Along points").of("along"),
    specimen!(countdown, "Countdown").of("clock"),
    specimen!(drawn, "A line that is drawn").of("trim"),
];

/// From one look to the next.
impl Gallery {
    fn eases(&self) -> View {
        card("Harbor")
            .width(160.0)
            .when(Hover, |look| look.fill(Tone::Accent).ink(Color::ON_ACCENT))
            .eases(240)
    }

    fn spring(&self) -> View {
        card("Harbor").width(160.0).when(Hover, |look| look.scale(1.15)).eases(Ease::spring(400))
    }

    fn appears(&self) -> View {
        card("A new clip").appears(300, |look| look.opacity(0.0).shift(0.0, 24.0))
    }

    /// As the one above, so many milliseconds later: `.appears_after(30 * at, ..)` for row after row.
    fn appears_after(&self) -> View {
        let map = |name: &str, wait: u16| {
            card(name).appears_after(wait, 240, |look| look.opacity(0.0).shift(-24.0, 0.0))
        };
        column((map("Harbor", 0), map("Old Mill", 120), map("Skyline", 240), map("Quarry", 360)))
    }

    fn folds(&self) -> View {
        let is_open = flag("details");
        column((
            button("Details").on_click(is_open.flip()),
            text("Kills 14, assists 6").when(is_open.is_off(), Roomed::gone).eases(300),
            divider(),
        ))
    }
}

/// By a clock.
impl Gallery {
    fn pulse(&self) -> View {
        let beat = clock("beat", millis(1200)).repeats();
        let opacity = beat.along([(0.0, 1.0), (0.5, 0.2), (1.0, 1.0)]);
        icon(Icon::RECORD).size(32.0).ink(Tone::Bad).opacity(opacity)
    }

    fn spinner(&self) -> View {
        let turning = clock("turning", secs(1)).repeats();
        icon(Icon::CIRCLE_NOTCH).size(32.0).turn(turning.over(0.0, 360.0))
    }

    fn along(&self) -> View {
        let time = clock("time", secs(2)).repeats().starts_at(0.5);
        let opacity = time.along([(0.0, 0.0), (0.15, 1.0), (0.85, 1.0), (1.0, 0.0)]);
        display("ACE").opacity(opacity).scale(time.over(0.9, 1.1))
    }

    fn countdown(&self) -> View {
        let countdown = clock("countdown", secs(3));
        let seconds = countdown.says("{}").one_of(["3", "2", "1"]);
        let bar = column(()).height(6.0).fill(Tone::Accent);
        column((text(seconds), bar.width(share(countdown.over(1.0, 0.0)))))
    }

    fn drawn(&self) -> View {
        let time = clock("time", millis(1500)).repeats().starts_at(0.6);
        let score =
            path([4.0, 60.0]).lines([[60.0, 40.0], [120.0, 48.0], [180.0, 12.0], [236.0, 4.0]]);
        drawing(Drawing::new(240.0, 64.0)).area("score", |area| {
            area.path(score).edge(3.0, Tone::Accent).round_ends().trim(0.0, time.over(0.0, 1.0))
        })
    }
}
