//! A round played back from above. A `clock` moves the players `along` their ways, `trim`
//! draws the trails behind them, and a `range` over the clock winds it.
#![expect(clippy::cast_precision_loss, reason = "ten players in five lanes")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, heat, page};

fn trail(mut v: View, i: usize, beat: &Clock, trails: bool) -> View {
    let team = if i < 5 { BLUE } else { GOLD };
    let lane = i % 5;
    let y = [46., 104., 150., 195., 254.][lane];
    let start = 114.0 + lane as f32 * 18.0;
    let route =
        [[44., start], [104., 150.], [104., y], [205. + lane as f32 * 18., y], [235., 150.]];
    let points = route.map(|[a, b]| if i < 5 { [a, b] } else { [540.0 - a, 300.0 - b] });
    let route = || path(points[0]).lines(points[1..].iter().copied());
    if trails {
        v = v.area(format!("path{i}"), |a| {
            a.path(route())
                .trim(beat.over(-0.25, 0.75), beat.over(0.0, 1.0))
                .edge(3.5, team.faded(0.55))
                .round_ends()
        });
    }
    // Where it is after so much of its way: the trail is trimmed by the same measure.
    let mut far = vec![0.0];
    for [a, b] in points.array_windows() {
        far.push(far[far.len() - 1] + (b[0] - a[0]).hypot(b[1] - a[1]));
    }
    let along = |axis: usize| {
        let at = far.iter().zip(points).map(|(own, at)| (own / far[points.len() - 1], at[axis]));
        beat.along(at)
    };
    v.area(format!("player{i}"), |a| {
        a.circle([0.0, 0.0], 7.5).fill(team).shift(along(0), along(1)).hint(format!(
            "{} {}",
            if i < 5 { "Tide" } else { "Kiln" },
            lane + 1
        ))
    })
}

impl MatchDay {
    pub fn radar(&self) -> View {
        let playing = self.playing.get();
        let time = clock("round", secs(30)).runs(playing).repeats();
        let trails = !self.no_trails.get();
        let map = (0..10)
            .fold(drawing(heat::Camera::default().arena()), |v, i| trail(v, i, &time, trails));
        let scrub = range("Replay position", &time, 0.0..=1.0)
            .face(|at| {
                let track = column(()).height(5.0).width(share(1.0)).fill(Color::Line);
                let progress = column(()).height(5.0).width(share(at.over(0.0, 1.0))).fill(BLUE);
                let thumb = column(()).size(14.0).fill(BLUE).corners(Corners::Round);
                stack((track.at(0.0, 0.5), progress.at(0.0, 0.5), thumb.at(at.over(0.0, 1.0), 0.5)))
                    .height(32.0)
            })
            .grow();
        let (word, icon) = if playing { ("Pause", Icon::PAUSE) } else { ("Play", Icon::PLAY) };
        let toggle = button(word).icon(icon).room_for(["Pause"]).on_click(Self::run);
        let switch = button(if trails { "Hide trails" } else { "Show trails" })
            .quiet()
            .on_click(Self::trails);
        let legend = row((label("Tide").ink(BLUE), label("Kiln").ink(GOLD), spacer(), switch));
        page(
            "Round replay",
            format!("{}   ·   Opening 30 seconds", self.replay.get().unwrap_or("Harbour")),
            (
                legend,
                map.ratio(1.8).width(share(1.0)).max_width(880.0),
                row((toggle, small("0:00"), scrub, small("0:30"))),
            ),
        )
        .max_width(912.)
    }

    fn run(&self) {
        self.playing.update(|v| *v = !*v);
    }
    fn trails(&self) {
        self.no_trails.update(|v| *v = !*v);
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn pause_scrub_and_remove_trails() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("radar");
        p.click("Play").passes(secs(12)).shot("running");
        assert!(p.sees("Pause"));
        p.click("Pause").passes(secs(5)).shot("paused");
        assert!(p.sees("Play"));
        p.turns("Replay position", 0.67);
        shots(&mut p, "radar");
        p.click("Hide trails");
        assert!(p.sees("Show trails"));
        p.shot("no-trails");
        p.click("Play").passes(secs(3)).shot("resumed");
        p.click("Pause").turns("Replay position", 0.67).shot("revisited");
        assert!(p.sees("Play") && p.sees("Show trails"));
    }
}
