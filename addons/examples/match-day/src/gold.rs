use super::*;

pub const TIDE: [u16; 13] = [2, 6, 9, 12, 19, 21, 24, 34, 39, 43, 46, 56, 61];
const KILN: [u16; 13] = [2, 4, 8, 15, 17, 24, 30, 31, 33, 37, 45, 47, 51];

fn plot(index: usize) -> View {
    let x = index as f32 / 12.0;
    let y = |v: u16| 1.0 - f32::from(v) / 65.0;
    let mut chart = Drawing::new(1.0, 1.0);
    for amount in [0, 20, 40, 60] {
        chart = chart.line(vec![[0.0, y(amount)], [1.0, y(amount)]], 1.0, Color::Line);
    }
    chart = chart.line(vec![[x, 0.0], [x, 1.0]], 1.0, Color::Muted);
    for (values, tone) in [(TIDE, BLUE), (KILN, GOLD)] {
        let points = (0..=12).map(|j| [j as f32 / 12.0, y(values[j])]).collect();
        chart = chart.line(points, 2.5, tone).circle([x, y(values[index])], 5.0, tone);
    }
    let mut lines = drawing(chart).spread_out().width(share(1.0)).height(share(1.0));
    // The first and last samples have half a band on the time axis.
    for i in 0..=12 {
        let left = ((i as f32 - 0.5) / 12.).max(0.);
        let right = ((i as f32 + 0.5) / 12.).min(1.);
        lines = lines.area(format!("minute{}", 2 * i), |a| {
            a.rect([left, 0.0], [right - left, 1.0])
                .named(format!("Minute {}", i * 2))
                .on(PointerOver, MatchDay::hover_gold.with(i))
        });
    }
    let tip = column((
        small(format!("Minute {}", index * 2)).muted(),
        label(format!("Tide   {}k", TIDE[index])).ink(BLUE),
        label(format!("Kiln    {}k", KILN[index])).ink(GOLD),
    ))
    .gap(4.0)
    .pad(10.0)
    .fill(Color::Surface)
    .edge(1.0, Color::EDGE)
    .corners(Corners::Control)
    .raised()
    .at(x, if index <= 6 { 0. } else { 1. });
    stack((lines, tip))
        .height(300.0)
        .named("Gold plot")
        .on(Click, MatchDay::jump_to)
        .on(Key::LEFT, MatchDay::step_gold.with(-1))
        .on(Key::RIGHT, MatchDay::step_gold.with(1))
}

impl MatchDay {
    pub fn gold(&self) -> View {
        let axis =
            row((0..=4).map(|i| small(format!("{} min", i * 6)).muted()).collect::<Vec<_>>())
                .spread(Spread::Between);
        let action = self.jump.get().map_or_else(
            || "Click the chart to choose a replay time".into(),
            |m| format!("Jump to minute {m}"),
        );
        page(
            "Team gold",
            "Harbour   ·   Gold in thousands",
            (
                card((plot(self.cursor.get()), axis)).gap(10.0),
                row((icon(Icon::PLAY).ink(BLUE), label(action))),
            ),
        )
    }

    fn hover_gold(&self, i: usize, inside: bool) {
        if inside {
            self.cursor.set(i);
        }
    }
    fn step_gold(&self, d: isize) {
        self.cursor.update(|i| *i = i.saturating_add_signed(d).min(12));
    }
    fn jump_to(&self, hand: HandAt) {
        let index = (hand.part[0].clamp(0.0, 1.0) * 12.0).round() as usize;
        self.cursor.set(index);
        self.jump.set(Some(index * 2));
    }
}

#[test]
fn inspect_the_plot_and_seek_to_the_nearest_sample() {
    let mut app = TestApp::<MatchDay>::new();
    let mut p = app.page("gold");
    let at = |x| HandAt { part: [x, 0.5], ..HandAt::default() };
    // by_hand sends a HandAt even for PointerOver, which delivers bool in the app.
    p.hovers("Minute 12").outside(|app| app.addon(|a| a.hover_gold(6, true)));
    assert!(p.sees("Tide   24k"));
    p.hovers("Minute 18").focuses("Gold plot").by_hand_at("Gold plot", Click, at(0.74));
    assert!(p.sees("Jump to minute 18") && p.sees("Tide   43k") && p.sees("Kiln    37k"));
    p.by_hand("Gold plot", Key::RIGHT);
    assert!(p.sees("Minute 20") && p.sees("Tide   46k"));
    p.by_hand("Gold plot", Key::LEFT);
    shots(&mut p, "gold");
    p.by_hand_at("Gold plot", Click, at(0.03));
    assert!(p.sees("Jump to minute 0"));
}
