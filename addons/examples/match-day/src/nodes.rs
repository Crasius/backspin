//! A patch bay: boxes to move and cables to pull from an output to an input.
//! Shows `Drag` on an `area`, a `path` with a `curve`, and `found_within` to hit a thin line.
#![expect(clippy::cast_precision_loss, reason = "the dots of the ground are a few dozen")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, page};

type Point = [f32; 2];
const NAMES: [&str; 4] = ["Game", "Mic", "Mix", "Output"];
const WIDTH: f32 = 106.;
const HEIGHT: f32 = 54.;

#[derive(Clone)]
pub struct Patch {
    boxes: [Point; 4],
    links: Vec<(usize, usize)>,
    selected: Option<(usize, usize)>,
    /// Where the box in the hand stood before.
    origin: Option<Point>,
    cable: Option<(usize, Point)>,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            boxes: [[24., 48.], [24., 202.], [221., 124.], [418., 124.]],
            links: vec![(0, 2), (2, 3)],
            selected: None,
            origin: None,
            cable: None,
        }
    }
}

fn wire(v: View, from: Point, to: Point, link: Option<(usize, usize)>, chosen: bool) -> View {
    let key = link.map_or_else(|| "drag".to_string(), |(i, j)| format!("{i}-{j}"));
    let curve = path(from).curve([from[0] + 54., from[1]], [to[0] - 54., to[1]], to);
    v.area(key, |a| {
        let cable =
            a.path(curve).found_within(9.).edge(3.5, if chosen { GOLD } else { BLUE }).round_ends();
        let Some((i, j)) = link else { return cable.dashes(7., 4.) };
        cable
            .named(format!("{} to {}", NAMES[i], NAMES[j]))
            .when(Hover, |v| v.edge(5., GOLD))
            .on_click(MatchDay::select_link.with((i, j)))
    })
}

impl MatchDay {
    pub fn nodes(&self) -> View {
        let patch = self.patch.get();
        let mut bg = Drawing::new(548., 300.).rect([0., 0.], [548., 300.], 8., Color::Surface);
        for x in 1..28 {
            for y in 1..15 {
                bg = bg.circle([x as f32 * 19.5, y as f32 * 20.], 1., Color::Line);
            }
        }
        let mut scene = drawing(bg);
        let port = |i: usize, dx: f32| [patch.boxes[i][0] + dx, patch.boxes[i][1] + HEIGHT / 2.];
        for &(i, j) in &patch.links {
            let link = Some((i, j));
            scene = wire(scene, port(i, WIDTH), port(j, 0.), link, patch.selected == link);
        }
        if let Some((i, at)) = patch.cable {
            scene = wire(scene, port(i, WIDTH), at, None, true);
        }
        for (i, [x, y]) in patch.boxes.into_iter().enumerate() {
            let name = NAMES[i];
            let title = Drawing::default().text([x + 17., y + 15.], name, 19., Color::Text);
            scene = scene.area(name, |a| {
                a.rect([x, y], [WIDTH, HEIGHT])
                    .corners(Corners::Control)
                    .fill(Color::CONTROL)
                    .edge(1., Color::EDGE)
                    .draws(title)
                    .named(name)
                    .on(Drag, Self::move_box.with(i))
            });
            if i >= 2 {
                scene = scene.area(format!("in{i}"), |a| {
                    a.circle(port(i, 0.), 8.)
                        .fill(Color::Surface)
                        .edge(2., BLUE)
                        .hint(format!("{name} input"))
                });
            }
            if i < 3 {
                scene = scene.area(format!("out{i}"), |a| {
                    a.circle(port(i, WIDTH), 8.)
                        .fill(BLUE)
                        .named(format!("{name} output"))
                        .on(Drag, Self::connect.with(i))
                });
            }
        }
        let scene =
            scene.named("Patch bay").ratio(548. / 300.).width(share(1.)).on(Key::DELETE, Self::cut);
        let selection =
            patch.selected.map(|(i, j)| format!("{} to {} selected", NAMES[i], NAMES[j]));
        let tip = "Drag an output to an input. Select a cable and press Delete to disconnect.";
        let total = label(format!("{} cables", patch.links.len()));
        page("Audio routing", tip, (scene, row((total, spacer(), selection.map(small)))))
    }

    fn move_box(&self, i: usize, hand: HandAt) {
        self.patch.update(|p| {
            let [x, y] = *p.origin.get_or_insert(p.boxes[i]);
            let [across, down] = hand.total();
            p.boxes[i] = [(x + across).clamp(10., 432.), (y + down).clamp(8., 238.)];
            if hand.phase == Phase::Cancel {
                p.boxes[i] = [x, y];
            }
            if matches!(hand.phase, Phase::End | Phase::Cancel) {
                p.origin = None;
            }
        });
    }
    fn select_link(&self, link: (usize, usize)) {
        self.patch.update(|p| p.selected = Some(link));
    }
    fn cut(&self) {
        self.patch.update(|p| {
            if let Some(link) = p.selected.take() {
                p.links.retain(|l| *l != link);
            }
        });
    }
    fn connect(&self, i: usize, hand: HandAt) {
        self.patch.update(|p| {
            let is_held = matches!(hand.phase, Phase::Start | Phase::Move);
            p.cable = is_held.then_some((i, hand.at));
            if hand.phase != Phase::End {
                return;
            }
            let port = hand.over.strip_prefix("in").and_then(|own| own.parse().ok());
            if let Some(j) = port.filter(|&j| i != j && !p.links.contains(&(i, j))) {
                p.links.push((i, j));
                p.selected = Some((i, j));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn move_mix_wire_mic_then_remove_the_wire() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("nodes");
        p.by_hand_at(
            "Mix",
            Drag,
            HandAt { at: [20., -22.], phase: Phase::End, ..Default::default() },
        );
        let pull = HandAt { at: [185., 183.], phase: Phase::Move, ..Default::default() };
        p.by_hand_at("out1", Drag, pull.clone()).shot("wiring");
        let gone = HandAt { over: "in2".into(), phase: Phase::Cancel, ..pull };
        p.by_hand_at("out1", Drag, gone);
        assert!(p.sees("2 cables"), "nothing comes of a drag that is cancelled");
        let drop = HandAt { over: "in2".into(), phase: Phase::End, ..Default::default() };
        p.by_hand_at("out1", Drag, drop);
        assert!(p.sees("3 cables"));
        p.by_hand("0-2", Click);
        assert!(p.sees("Game to Mix selected"));
        shots(&mut p, "routing");
        p.focuses("Patch bay").by_hand("Patch bay", Key::DELETE);
        assert!(p.sees("2 cables"));
    }
}
