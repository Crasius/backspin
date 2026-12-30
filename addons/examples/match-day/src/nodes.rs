//! A patch bay: boxes to move and cables to pull from an output to an input.
//! Shows `Drag` on an `area`, a `path` with a `curve`, and `found_within` to hit a thin line.
#![expect(clippy::cast_precision_loss, reason = "the dots of the ground are a few dozen")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

const BAY_SIZE: [f32; 2] = [548.0, 300.0];
const BOX_SIZE: [f32; 2] = [106.0, 54.0];

/// The boxes. Everywhere else a box is its place in this list.
const NAMES: [&str; 4] = ["Game", "Mic", "Mix", "Output"];

const fn has_input(box_index: usize) -> bool {
    box_index >= 2
}

const fn has_output(box_index: usize) -> bool {
    box_index < 3
}

/// Runs from the output of one box to the input of another.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cable {
    from: usize,
    to: usize,
}

/// A cable in the hand: it hangs on an output and ends under the pointer.
#[derive(Clone, Copy)]
struct LooseCable {
    from: usize,
    end: [f32; 2],
}

#[derive(Clone)]
pub struct Patch {
    /// The top left corner of each box.
    corners: [[f32; 2]; 4],
    cables: Vec<Cable>,
    picked_cable: Option<Cable>,
    loose_cable: Option<LooseCable>,
    /// Where the box in the hand stood before.
    corner_before_drag: Option<[f32; 2]>,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            corners: [[24.0, 48.0], [24.0, 202.0], [221.0, 124.0], [418.0, 124.0]],
            cables: vec![Cable { from: 0, to: 2 }, Cable { from: 2, to: 3 }],
            picked_cable: None,
            loose_cable: None,
            corner_before_drag: None,
        }
    }
}

impl Patch {
    /// Where cables go in: the middle of the left side.
    fn input_of(&self, box_index: usize) -> [f32; 2] {
        let [left, top] = self.corners[box_index];
        let [_, height] = BOX_SIZE;
        [left, top + height / 2.0]
    }

    /// Where cables come out: the middle of the right side.
    fn output_of(&self, box_index: usize) -> [f32; 2] {
        let [left, top] = self.corners[box_index];
        let [width, height] = BOX_SIZE;
        [left + width, top + height / 2.0]
    }
}

/// Boxes that the user moves, and the cables between them.
#[component]
pub struct AudioRouting {
    patch: State<Patch>,
}

impl Component for AudioRouting {
    fn view(&self) -> View {
        let patch = self.patch.get();
        let mut bay = drawing(dotted_ground());
        for cable in &patch.cables {
            bay = bay.area(format!("{}-{}", cable.from, cable.to), |area| {
                plugged_cable(area, *cable, &patch)
            });
        }
        if let Some(cable) = patch.loose_cable {
            bay = bay.area("drag", |area| {
                cable_line(area, patch.output_of(cable.from), cable.end, GOLD).dashes(7.0, 4.0)
            });
        }
        for (box_index, name) in NAMES.into_iter().enumerate() {
            bay = bay.area(name, |area| node_box(area, box_index, patch.corners[box_index]));
            if has_input(box_index) {
                let key = format!("in{box_index}");
                bay = bay.area(key, |area| input_port(area, box_index, &patch));
            }
            if has_output(box_index) {
                let key = format!("out{box_index}");
                bay = bay.area(key, |area| output_port(area, box_index, &patch));
            }
        }
        let [width, height] = BAY_SIZE;
        let bay = bay
            .named("Patch bay")
            .ratio(width / height)
            .width(share(1.0))
            .on(Key::DELETE, Self::remove_picked_cable);
        page(
            "Audio routing",
            "Drag an output to an input. Select a cable and press Delete to disconnect.",
            (bay, status_line(&patch)),
        )
    }
}

impl AudioRouting {
    fn move_box(&self, box_index: usize, hand: HandAt) {
        self.patch.update(|patch| {
            let corner = &mut patch.corners[box_index];
            let [left, top] = *patch.corner_before_drag.get_or_insert(*corner);
            let [across, down] = hand.total();
            *corner = if hand.phase == Phase::Cancel {
                [left, top]
            } else {
                [(left + across).clamp(10.0, 432.0), (top + down).clamp(8.0, 238.0)]
            };
            if matches!(hand.phase, Phase::End | Phase::Cancel) {
                patch.corner_before_drag = None;
            }
        });
    }

    fn pull_cable(&self, from: usize, hand: HandAt) {
        self.patch.update(|patch| {
            let is_held = matches!(hand.phase, Phase::Start | Phase::Move);
            patch.loose_cable = is_held.then_some(LooseCable { from, end: hand.at });
            if hand.phase != Phase::End {
                return;
            }
            let Some(to) = input_at(&hand.over) else { return };
            let cable = Cable { from, to };
            if from != to && !patch.cables.contains(&cable) {
                patch.cables.push(cable);
                patch.picked_cable = Some(cable);
            }
        });
    }

    fn pick_cable(&self, cable: Cable) {
        self.patch.update(|patch| patch.picked_cable = Some(cable));
    }

    fn remove_picked_cable(&self) {
        self.patch.update(|patch| {
            if let Some(picked) = patch.picked_cable.take() {
                patch.cables.retain(|cable| *cable != picked);
            }
        });
    }
}

/// The box whose input has this key: `in2` is that of the third one.
fn input_at(area_key: &str) -> Option<usize> {
    area_key.strip_prefix("in")?.parse().ok()
}

fn dotted_ground() -> Drawing {
    let [width, height] = BAY_SIZE;
    let mut ground = Drawing::new(width, height).rect([0.0, 0.0], BAY_SIZE, 8.0, Color::Surface);
    for column in 1..28 {
        for row in 1..15 {
            ground = ground.circle([column as f32 * 19.5, row as f32 * 20.0], 1.0, Color::Line);
        }
    }
    ground
}

fn node_box(area: Area, box_index: usize, corner: [f32; 2]) -> Area {
    let name = NAMES[box_index];
    let [left, top] = corner;
    let title = Drawing::default().text([left + 17.0, top + 15.0], name, 19.0, Color::Text);
    area.rect(corner, BOX_SIZE)
        .corners(Corners::Control)
        .fill(Color::CONTROL)
        .edge(1.0, Color::EDGE)
        .draws(title)
        .named(name)
        .on(Drag, AudioRouting::move_box.with(box_index))
}

fn input_port(area: Area, box_index: usize, patch: &Patch) -> Area {
    area.circle(patch.input_of(box_index), 8.0)
        .fill(Color::Surface)
        .edge(2.0, BLUE)
        .hint(format!("{} input", NAMES[box_index]))
}

/// A cable is pulled out of it.
fn output_port(area: Area, box_index: usize, patch: &Patch) -> Area {
    area.circle(patch.output_of(box_index), 8.0)
        .fill(BLUE)
        .named(format!("{} output", NAMES[box_index]))
        .on(Drag, AudioRouting::pull_cable.with(box_index))
}

fn plugged_cable(area: Area, cable: Cable, patch: &Patch) -> Area {
    let color = if patch.picked_cable == Some(cable) { GOLD } else { BLUE };
    cable_line(area, patch.output_of(cable.from), patch.input_of(cable.to), color)
        .named(cable_name(cable))
        .when(Hover, |look| look.edge(5.0, GOLD))
        .on_click(AudioRouting::pick_cable.with(cable))
}

/// A line that leaves to the right and arrives from the left.
fn cable_line(area: Area, start: [f32; 2], end: [f32; 2], color: Color) -> Area {
    let leaves_towards = [start[0] + 54.0, start[1]];
    let arrives_from = [end[0] - 54.0, end[1]];
    area.path(path(start).curve(leaves_towards, arrives_from, end))
        .found_within(9.0)
        .edge(3.5, color)
        .round_ends()
}

fn status_line(patch: &Patch) -> View {
    let cable_count = label(format!("{} cables", patch.cables.len()));
    let picked = patch.picked_cable.map(|cable| small(format!("{} selected", cable_name(cable))));
    row((cable_count, spacer(), picked))
}

fn cable_name(cable: Cable) -> String {
    format!("{} to {}", NAMES[cable.from], NAMES[cable.to])
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn move_mix_wire_mic_then_remove_the_wire() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("nodes");
        page.by_hand_at(
            "Mix",
            Drag,
            HandAt { at: [20., -22.], phase: Phase::End, ..Default::default() },
        );
        let pull = HandAt { at: [185., 183.], phase: Phase::Move, ..Default::default() };
        page.by_hand_at("out1", Drag, pull.clone()).shot("wiring");
        let gone = HandAt { over: "in2".into(), phase: Phase::Cancel, ..pull };
        page.by_hand_at("out1", Drag, gone);
        assert!(page.sees("2 cables"), "nothing comes of a drag that is cancelled");
        let drop = HandAt { over: "in2".into(), phase: Phase::End, ..Default::default() };
        page.by_hand_at("out1", Drag, drop);
        assert!(page.sees("3 cables"));
        page.by_hand("0-2", Click);
        assert!(page.sees("Game to Mix selected"));
        shots(&mut page, "routing");
        page.focuses("Patch bay").by_hand("Patch bay", Key::DELETE);
        assert!(page.sees("2 cables"));
    }
}
