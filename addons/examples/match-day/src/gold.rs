//! Both teams' gold over the match, as the kit's `chart`.
//! `on_pick` brings the step that was clicked.

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

/// Gold in thousands, a number every two minutes.
pub const TIDE: [u16; 13] = [2, 6, 9, 12, 19, 21, 24, 34, 39, 43, 46, 56, 61];
const KILN: [u16; 13] = [2, 4, 8, 15, 17, 24, 30, 31, 33, 37, 45, 47, 51];
const MINUTES_PER_STEP: usize = 2;

/// Both teams' gold. A click on the chart picks a time.
#[component]
pub struct TeamGold {
    replay_minute: State<Option<usize>>,
}

impl Component for TeamGold {
    fn view(&self) -> View {
        let minutes = (0..TIDE.len()).map(|step| format!("Minute {}", step * MINUTES_PER_STEP));
        let chart = kit::chart("Team gold in thousands")
            .names(minutes)
            .line_in(BLUE, "Tide", TIDE.map(f32::from))
            .line_in(GOLD, "Kiln", KILN.map(f32::from))
            .height(300.0)
            .on_pick(Self::pick_replay_time);
        let replay_words = match self.replay_minute.get() {
            Some(minute) => format!("Jump to minute {minute}"),
            None => "Click the chart to choose a replay time".to_owned(),
        };
        let replay_line = row((icon(Icon::PLAY).ink(BLUE), label(replay_words)));
        page("Team gold", "Harbour   ·   Gold in thousands", (card(chart), replay_line))
    }
}

impl TeamGold {
    fn pick_replay_time(&self, step: usize) {
        self.replay_minute.set(Some(step * MINUTES_PER_STEP));
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn inspect_the_plot_and_seek_to_the_nearest_sample() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("gold");
        let plot = "Team gold in thousands";
        page.hovers_at(plot, [0.74, 0.5]).by_hand(plot, Click);
        assert!(page.sees("Jump to minute 18"));
        shots(&mut page, "gold");
        page.hovers_at(plot, [0.03, 0.5]).by_hand(plot, Click);
        assert!(page.sees("Jump to minute 0"));
    }
}
