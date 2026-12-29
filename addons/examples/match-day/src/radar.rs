use super::*;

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
    // A short round stroke stays in drawing units at every zoom.
    v.area(format!("player{i}"), |a| {
        a.path(route())
            .edge(15.0, team)
            .round_ends()
            .trim(beat.over(0., 0.998), beat.over(0.002, 1.))
            .hint(format!("{} {}", if i < 5 { "Tide" } else { "Kiln" }, lane + 1))
    })
}

impl MatchDay {
    pub fn radar(&self) -> View {
        let playing = self.playing.get();
        // Alternate two clock names so seeking back to the same point also restarts time.
        let (position, alternate) = self.scrub.get();
        let time = clock(if alternate { "seek" } else { "round" }, secs(30))
            .starts_at(position)
            .runs(playing)
            .repeats();
        let trails = !self.no_trails.get();
        let map = (0..10)
            .fold(drawing(heat::Camera::default().arena()), |v, i| trail(v, i, &time, trails));
        let progress = column(()).height(5.0).width(share(time.over(0.0, 1.0))).fill(BLUE);
        let thumb =
            column(()).size(14.0).fill(BLUE).corners(Corners::Round).at(time.over(0.0, 1.0), 0.5);
        let track = column(()).height(5.0).width(share(1.0)).fill(Color::Line);
        let scrub = stack((track.at(0.0, 0.5), progress.at(0.0, 0.5), thumb))
            .height(32.0)
            .grow()
            .named("Replay position")
            .on(Drag, Self::seek)
            .on(Click, Self::seek);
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
    fn seek(&self, hand: HandAt) {
        self.scrub.update(|s| *s = (hand.part[0].clamp(0.0, 1.0), !s.1));
    }
}

#[test]
fn pause_scrub_and_remove_trails() {
    let mut app = TestApp::<MatchDay>::new();
    let mut p = app.page("radar");
    p.click("Play").passes(std::time::Duration::from_secs(12)).shot("running");
    assert!(p.sees("Pause"));
    p.click("Pause").passes(std::time::Duration::from_secs(5)).shot("paused");
    assert!(p.sees("Play"));
    p.by_hand_at(
        "Replay position",
        Drag,
        HandAt { part: [0.67, 0.5], phase: Phase::End, ..Default::default() },
    );
    shots(&mut p, "radar");
    p.click("Hide trails");
    assert!(p.sees("Show trails"));
    p.shot("no-trails");
    p.click("Play").passes(std::time::Duration::from_secs(3)).shot("resumed");
    p.click("Pause")
        .by_hand_at("Replay position", Click, HandAt { part: [0.67, 0.5], ..Default::default() })
        .shot("revisited");
    assert!(p.sees("Play") && p.sees("Show trails"));
}
