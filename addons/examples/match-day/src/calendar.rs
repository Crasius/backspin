//! A month of clips: a `grid` of days that are `pickable`, with dots for what a day has.
//! A `walk` with its own keys lets the arrows go by day and by week.

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

// The month is June 2026, which starts on a Monday.
const DAYS_IN_MONTH: u8 = 30;
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

struct SavedClip {
    title: &'static str,
    length: &'static str,
}

/// A day has the first few of these.
const CLIPS: [SavedClip; 3] = [
    SavedClip { title: "First pick", length: "0:18" },
    SavedClip { title: "Bridge defence", length: "0:42" },
    SavedClip { title: "Final push", length: "0:26" },
];

/// The month, and the clips of the day the user picked.
#[component]
pub struct ClipCalendar {
    #[default(1)]
    picked_day: State<u8>,
}

impl Component for ClipCalendar {
    fn view(&self) -> View {
        let month = self.month().grow();
        let clips =
            day_card(self.picked_day.get()).when(wide(760.0), |look| look.stands(Align::Start));
        page(
            "June 2026",
            "Clip calendar   ·   Use the arrow keys to move between days",
            column((month, clips)).gap(16.0).when(wide(760.0), Roomed::across),
        )
    }
}

impl ClipCalendar {
    fn month(&self) -> View {
        let weekdays = WEEKDAYS.map(|weekday| column(small(weekday).muted()).align(Align::Center));
        let days = (1..=DAYS_IN_MONTH).map(|day| self.day_button(day));
        walk(Walk::Both, grid(7, (weekdays, days)).gap(5.0))
            .named("June calendar")
            .on(Key::RIGHT, Self::move_by_days.with(1))
            .on(Key::LEFT, Self::move_by_days.with(-1))
            .on(Key::UP, Self::move_by_days.with(-7))
            .on(Key::DOWN, Self::move_by_days.with(7))
    }

    fn day_button(&self, day: u8) -> View {
        let face = column((text(day.to_string()).number(), clip_dots(day)))
            .pad(7.0)
            .height(52.0)
            .align(Align::Center)
            .gap(5.0)
            .fill(Color::Surface)
            .corners(Corners::Control);
        pickable(format!("June {day}"), day == self.picked_day.get(), face)
            .key(day)
            .when(Hover, |look| look.fill(Color::HOVER))
            .when(Checked, |look| look.fill(BLUE.faded(0.2)).edge(1.0, BLUE))
            .on_click(Self::pick_day.with(day))
    }

    fn pick_day(&self, day: u8) {
        self.picked_day.set(day);
    }

    fn move_by_days(&self, days: i8) {
        let day = self.picked_day.get().saturating_add_signed(days);
        self.pick_day(day.clamp(1, DAYS_IN_MONTH));
    }
}

fn clip_dots(day: u8) -> View {
    let dots = clips_of(day).iter().enumerate().map(|(index, _)| {
        let is_third = index == 2;
        let color = if is_third { GOLD } else { BLUE };
        column(()).size(5.0).corners(Corners::Round).fill(color)
    });
    row(dots).height(7.0).gap(3.0)
}

fn day_card(day: u8) -> View {
    let clips = clips_of(day);
    let clip_lines = clips.iter().map(|clip| {
        let film = icon(Icon::FILM_STRIP).ink(BLUE);
        row((film, label(clip.title).grow(), small(clip.length).number())).pad(8.0)
    });
    card((
        heading(format!("June {day}")),
        clips.is_empty().then(|| small("No clips saved").muted()),
        clip_lines,
    ))
}

/// None to three clips, spread over the month as if by chance.
fn clips_of(day: u8) -> &'static [SavedClip] {
    let count = usize::from((day * 7 + 1) % 4);
    &CLIPS[..count]
}

#[cfg(test)]
mod tests {
    use backspin::contract::place::Place;
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn open_a_day_then_walk_by_week_and_day() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("calendar");
        page.click("June 9").focuses("June 9");
        assert!(page.sees("No clips saved"));
        page.by_hand("June calendar", Key::DOWN).by_hand("June calendar", Key::LEFT);
        assert!(page.sees("June 15") && page.sees("Bridge defence"));
        page.by_hand("June calendar", Key::RIGHT).by_hand("June calendar", Key::UP);
        assert!(page.sees("June 9"));
        page.click("June 18").focuses("June 18");
        assert!(page.sees("Final push"));
        shots(&mut page, "calendar");
    }

    #[test]
    fn the_day_is_still_picked_when_the_user_comes_back_to_the_page() {
        let mut app = TestApp::<MatchDay>::new();
        app.page("calendar").click("June 18");
        app.leaves(&Place::Page);
        assert!(app.page("calendar").sees("Final push"));
    }
}
