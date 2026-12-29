//! Both teams' gold over the match, as the kit's `chart`.
//! `on_pick` brings the step that was clicked.

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, page};

pub const TIDE: [u16; 13] = [2, 6, 9, 12, 19, 21, 24, 34, 39, 43, 46, 56, 61];
const KILN: [u16; 13] = [2, 4, 8, 15, 17, 24, 30, 31, 33, 37, 45, 47, 51];

impl MatchDay {
    pub fn gold(&self) -> View {
        let chart = kit::chart("Team gold in thousands")
            .names((0..13).map(|at| format!("Minute {}", at * 2)))
            .line_in(BLUE, "Tide", TIDE.map(f32::from))
            .line_in(GOLD, "Kiln", KILN.map(f32::from))
            .height(300.0)
            .on_pick(Self::jump_to);
        let action = self.jump.get().map_or_else(
            || "Click the chart to choose a replay time".into(),
            |m| format!("Jump to minute {m}"),
        );
        let action = row((icon(Icon::PLAY).ink(BLUE), label(action)));
        page("Team gold", "Harbour   ·   Gold in thousands", (card(chart), action))
    }

    fn jump_to(&self, at: usize) {
        self.jump.set(Some(at * 2));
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
        let mut p = app.page("gold");
        let plot = "Team gold in thousands";
        p.hovers_at(plot, [0.74, 0.5]).by_hand(plot, Click);
        assert!(p.sees("Jump to minute 18"));
        shots(&mut p, "gold");
        p.hovers_at(plot, [0.03, 0.5]).by_hand(plot, Click);
        assert!(p.sees("Jump to minute 0"));
    }
}
