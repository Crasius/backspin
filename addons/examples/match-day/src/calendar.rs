//! A month of clips: a `grid` of days that are `pickable`, with dots for what a day has.
//! A `walk` with its own keys lets the arrows go by day and by week.

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, page};

// June 2026 starts on a Monday. The marks follow the order of the day's clips.
const CLIPS: [(&str, &str); 3] =
    [("First pick", "0:18"), ("Bridge defence", "0:42"), ("Final push", "0:26")];

fn count(day: u8) -> usize {
    usize::from((day * 7 + 1) % 4)
}

impl MatchDay {
    pub fn calendar(&self) -> View {
        let selected = self.day.get().max(1);
        let days = (1..=30).map(|d| {
            let marks = (0..count(d))
                .map(|i| {
                    column(()).size(5.0).corners(Corners::Round).fill(if i == 2 {
                        GOLD
                    } else {
                        BLUE
                    })
                })
                .collect::<Vec<_>>();
            let dots = row(marks).height(7.0).gap(3.0);
            let face = column((text(d.to_string()).number(), dots))
                .pad(7.0)
                .height(52.0)
                .align(Align::Center)
                .gap(5.0)
                .fill(Color::Surface)
                .corners(Corners::Control);
            pickable(format!("June {d}"), selected == d, face)
                .key(d)
                .when(Hover, |v| v.fill(Color::HOVER))
                .when(Checked, |v| v.fill(BLUE.faded(0.2)).edge(1.0, BLUE))
                .on_click(Self::choose_day.with(d))
        });
        let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .map(|s| column(small(s).muted()).align(Align::Center));
        let dates = grid(7, (labels, days.collect::<Vec<_>>())).gap(5.0);
        let calendar = walk(Walk::Both, dates)
            .named("June calendar")
            .on(Key::RIGHT, Self::advance.with(1))
            .on(Key::LEFT, Self::advance.with(-1))
            .on(Key::UP, Self::advance.with(-7))
            .on(Key::DOWN, Self::advance.with(7));
        let clips = CLIPS[..count(selected)]
            .iter()
            .map(|(name, length)| {
                row((
                    icon(Icon::FILM_STRIP).ink(BLUE),
                    label(*name).grow(),
                    small(*length).number(),
                ))
                .pad(8.0)
            })
            .collect::<Vec<_>>();
        let detail = card((
            heading(format!("June {selected}")),
            clips.is_empty().then(|| small("No clips saved").muted()),
            clips,
        ))
        .when(wide(760.0), |v| v.stands(Align::Start));
        let area = column((calendar.grow(), detail)).gap(16.0).when(wide(760.0), Roomed::across);
        page("June 2026", "Clip calendar   ·   Use the arrow keys to move between days", area)
    }

    fn choose_day(&self, d: u8) {
        self.day.set(d);
    }
    fn advance(&self, n: i8) {
        self.day.update(|d| *d = (*d).max(1).saturating_add_signed(n).clamp(1, 30));
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn open_a_day_then_walk_by_week_and_day() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("calendar");
        p.click("June 9").focuses("June 9");
        assert!(p.sees("No clips saved"));
        p.by_hand("June calendar", Key::DOWN).by_hand("June calendar", Key::LEFT);
        assert!(p.sees("June 15") && p.sees("Bridge defence"));
        p.by_hand("June calendar", Key::RIGHT).by_hand("June calendar", Key::UP);
        assert!(p.sees("June 9"));
        p.click("June 18").focuses("June 18");
        assert!(p.sees("Final push"));
        shots(&mut p, "calendar");
    }
}
