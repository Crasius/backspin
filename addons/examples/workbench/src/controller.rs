//! A game pad drawn by hand, to say what each button does.
//! Shows `area`s of a `drawing` that are picked, `point` for the sticks and a `walk` of buttons.

use backspin::prelude::*;

use crate::page_intro;

/// What a button of the pad does. A button without one is not assigned.
#[derive(Clone, Copy, Debug)]
pub struct Assignment {
    button_id: &'static str,
    action: &'static str,
}

fn first_assignments() -> Vec<Assignment> {
    vec![
        Assignment { button_id: "a", action: "Save clip" },
        Assignment { button_id: "lb", action: "Toggle mic" },
    ]
}

const UNASSIGNED: &str = "Unassigned";
const ACTIONS: [&str; 5] = [UNASSIGNED, "Save clip", "Drop bookmark", "Toggle mic", "Push to talk"];

const PAD_WIDTH: f32 = 520.0;
const PAD_HEIGHT: f32 = 300.0;

struct PadButton {
    id: &'static str,
    label: &'static str,
    /// Its top left corner on the pad.
    corner: [f32; 2],
    size: [f32; 2],
    is_round: bool,
}

impl PadButton {
    const fn rectangular(
        id: &'static str,
        label: &'static str,
        corner: [f32; 2],
        size: [f32; 2],
    ) -> Self {
        Self { id, label, corner, size, is_round: false }
    }

    const fn round(id: &'static str, label: &'static str, corner: [f32; 2]) -> Self {
        Self { id, label, corner, size: [30.0, 30.0], is_round: true }
    }
}

/// In the order the arrow keys walk them.
static BUTTONS: [PadButton; 12] = [
    PadButton::rectangular("lb", "LB", [74.0, 26.0], [84.0, 24.0]),
    PadButton::rectangular("rb", "RB", [362.0, 26.0], [84.0, 24.0]),
    PadButton::rectangular("d-up", "U", [148.0, 152.0], [24.0, 24.0]),
    PadButton::rectangular("d-left", "L", [124.0, 176.0], [24.0, 24.0]),
    PadButton::rectangular("d-right", "R", [172.0, 176.0], [24.0, 24.0]),
    PadButton::rectangular("d-down", "D", [148.0, 200.0], [24.0, 24.0]),
    PadButton::rectangular("view", "View", [216.0, 114.0], [34.0, 20.0]),
    PadButton::rectangular("menu", "Menu", [270.0, 114.0], [34.0, 20.0]),
    PadButton::round("y", "Y", [396.0, 82.0]),
    PadButton::round("x", "X", [364.0, 114.0]),
    PadButton::round("b", "B", [428.0, 114.0]),
    PadButton::round("a", "A", [396.0, 146.0]),
];

/// A pad whose buttons each get something to do.
#[component]
pub struct ControllerMapper {
    /// The id of the button that is picked.
    #[default("a")]
    picked_button: State<&'static str>,
    #[default(first_assignments())]
    assignments: State<Vec<Assignment>>,
    left_stick: State<[f64; 2]>,
    right_stick: State<[f64; 2]>,
}

impl Component for ControllerMapper {
    fn view(&self) -> View {
        let intro = page_intro(
            "Controller Mapper",
            "Hover or click any shape, walk buttons with arrow keys, drag the two analog sticks.",
        );
        let pad_with_sticks = stack((
            self.pad(),
            stick("Left stick", &self.left_stick).at(0.17, 0.34),
            stick("Right stick", &self.right_stick).at(0.65, 0.62),
        ))
        .width(share(1.0))
        .max_width(PAD_WIDTH)
        .ratio(PAD_WIDTH / PAD_HEIGHT);
        let pad_and_strip =
            column((pad_with_sticks, self.button_strip())).gap(Space::Medium).grow();
        let content = column((pad_and_strip, self.assignment_card()))
            .gap(Space::Large)
            .when(wide(840.0), Roomed::across);
        scroll(column((intro, content)).gap(Space::Medium).pad(Space::Large))
    }
}

impl ControllerMapper {
    /// The pad as a drawing whose buttons are clicked. The arrow keys pick the next one.
    fn pad(&self) -> View {
        let mut pad = drawing(Drawing::new(PAD_WIDTH, PAD_HEIGHT)).area("body", pad_body);
        for button in &BUTTONS {
            pad = pad.area(button.id, |area| self.pad_button(area, button));
        }
        pad.named("Controller pad")
            .width(share(1.0))
            .height(share(1.0))
            .on(Key::RIGHT, Self::pick_next_button)
            .on(Key::DOWN, Self::pick_next_button)
            .on(Key::LEFT, Self::pick_previous_button)
            .on(Key::UP, Self::pick_previous_button)
    }

    fn pad_button(&self, area: Area, button: &'static PadButton) -> Area {
        let [left, top] = button.corner;
        let [width, height] = button.size;
        let center = [left + width * 0.5, top + height * 0.5];
        let shape = if button.is_round {
            area.circle(center, width * 0.5)
        } else {
            area.rect(button.corner, button.size).corners(6.0)
        };
        let is_assigned = self.action_of(button.id) != UNASSIGNED;
        let fill = if is_assigned { Color::Tone(Tone::Good).faded(0.28) } else { Color::CONTROL };
        let label = Shape::Word {
            center,
            text: button.label.into(),
            size: 11.0,
            most: width - 4.0,
            color: Color::Text,
            face: Face::default(),
            is_bold: true,
            is_number: false,
        };
        shape
            .fill(fill)
            .edge(1.5, Color::EDGE)
            .when(Hover, |look| look.fill(Tone::Accent).edge(2.0, Color::ON_ACCENT))
            .when(Selected, |look| {
                look.fill(Color::Tone(Tone::Accent).faded(0.45)).edge(2.5, Tone::Accent)
            })
            .selected(self.picked_button.get() == button.id)
            .named(button.label)
            .draws(Drawing::new(PAD_WIDTH, PAD_HEIGHT).shape(label))
            .on_click(Self::pick_button.with(button.id))
    }

    /// The same buttons as a row, so that Tab and the arrows reach every one.
    fn button_strip(&self) -> View {
        let buttons = BUTTONS.iter().map(|button| self.strip_button(button));
        walk(Walk::Both, wrap(buttons).gap(6.0))
    }

    fn strip_button(&self, button: &'static PadButton) -> View {
        let is_picked = self.picked_button.get() == button.id;
        let face = small(button.label)
            .pad(Pads::of(8.0, 4.0))
            .corners(Corners::Control)
            .fill(Color::CONTROL)
            .edge(1.0, Color::Line)
            .when(Hover, |look| look.fill(Color::HOVER))
            .when(Checked, |look| {
                look.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.16))
            });
        pickable(format!("Select {}", button.label), is_picked, face)
            .on_click(Self::pick_button.with(button.id))
            .key(button.id)
    }

    /// What the picked button does, what else it could do, and where the sticks stand.
    fn assignment_card(&self) -> View {
        let picked_button = &BUTTONS[self.picked_button_index()];
        let current_action = self.action_of(picked_button.id);
        let tone = if current_action == UNASSIGNED { Tone::Neutral } else { Tone::Good };
        let header = row((
            icon(Icon::GAME_CONTROLLER).size(18.0).ink(Tone::Accent),
            heading(format!("Map button {}", picked_button.label)).grow(),
            chip(current_action).tone(tone),
        ))
        .gap(Space::Small)
        .align(Align::Center);
        let actions = ACTIONS.map(|action| {
            action_line(action, action == current_action)
                .on_click(Self::assign_to_picked_button.with(action))
        });
        let sticks = row((
            stick_readout("L-Stick", self.left_stick.get()).grow(),
            stick_readout("R-Stick", self.right_stick.get()),
        ));
        card((
            header,
            small("Choose what Backspin does when this button is pressed:").muted(),
            column(actions).gap(4.0),
            divider(),
            sticks,
        ))
        .gap(Space::Small)
        .min_width(260.0)
        .grow()
    }

    fn action_of(&self, button_id: &str) -> &'static str {
        let assignments = self.assignments.get();
        let assignment = assignments.iter().find(|assignment| assignment.button_id == button_id);
        assignment.map_or(UNASSIGNED, |assignment| assignment.action)
    }

    fn picked_button_index(&self) -> usize {
        let picked_id = self.picked_button.get();
        BUTTONS.iter().position(|button| button.id == picked_id).unwrap_or(0)
    }

    fn pick_button(&self, button_id: &'static str) {
        self.picked_button.set(button_id);
    }

    fn pick_next_button(&self) {
        let next_index = (self.picked_button_index() + 1) % BUTTONS.len();
        self.pick_button(BUTTONS[next_index].id);
    }

    fn pick_previous_button(&self) {
        let last_index = BUTTONS.len() - 1;
        let previous_index = self.picked_button_index().checked_sub(1).unwrap_or(last_index);
        self.pick_button(BUTTONS[previous_index].id);
    }

    fn assign_to_picked_button(&self, action: &'static str) {
        let button_id = BUTTONS[self.picked_button_index()].id;
        self.assignments.update(|assignments| {
            assignments.retain(|assignment| assignment.button_id != button_id);
            assignments.push(Assignment { button_id, action });
        });
    }
}

/// The outline of the pad itself.
fn pad_body(area: Area) -> Area {
    let outline = path([105.0, 56.0])
        .line([415.0, 56.0])
        .curve([476.0, 56.0], [496.0, 150.0], [472.0, 250.0])
        .curve([458.0, 290.0], [412.0, 290.0], [386.0, 240.0])
        .line([354.0, 198.0])
        .line([166.0, 198.0])
        .line([134.0, 240.0])
        .curve([108.0, 290.0], [62.0, 290.0], [48.0, 250.0])
        .curve([24.0, 150.0], [44.0, 56.0], [105.0, 56.0])
        .close();
    area.path(outline).fill(Color::Surface).edge(2.0, Color::EDGE)
}

/// A stick of the pad: a ring with a thumb, moved by hand or arrow keys.
fn stick(name: &str, position: &State<[f64; 2]>) -> View<[f64; 2]> {
    let ring =
        column(()).size(56.0).corners(Corners::Round).fill(Color::GROUND).edge(1.5, Color::EDGE);
    let thumb = column(())
        .size(20.0)
        .corners(Corners::Round)
        .fill(Tone::Accent)
        .edge(2.0, Color::ON_ACCENT)
        .raised();
    point(name, position, [-1.0..=1.0, -1.0..=1.0]).step([0.1, 0.1]).face(|across, down| {
        stack((ring, thumb.at(across.over(0.0, 1.0), down.over(0.0, 1.0)))).size(56.0)
    })
}

fn stick_readout(name: &str, [across, down]: [f64; 2]) -> View {
    small(format!("{name} ({across:.2}, {down:.2})")).muted().number()
}

fn action_line(action: &str, is_current: bool) -> View {
    let mark = if is_current {
        icon(Icon::CHECK_CIRCLE).ink(Tone::Accent)
    } else {
        icon(Icon::CIRCLE).ink(Color::Faint)
    };
    let face = row((mark.size(15.0), label(action).grow()))
        .gap(Space::Small)
        .pad(Pads::of(10.0, 6.0))
        .corners(Corners::Control)
        .when(is_current, |look| look.fill(Color::Tone(Tone::Accent).faded(0.14)))
        .when(Hover, |look| look.fill(Color::HOVER));
    pressable(action, face)
}

#[cfg(test)]
mod tests {
    use backspin::prelude::Key;
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn controller_pick_walk_map_and_move_sticks() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("controller");
        assert!(page.sees("Controller Mapper"));
        page.hovers("Y").shot("controller");
        page.sized(380.0, 760.0).shot("controller-narrow");

        page.sized(1100.0, 760.0);
        page.click("X");
        assert!(page.sees("Map button X"));

        page.click("Drop bookmark");
        assert!(page.sees("Drop bookmark"));

        page.by_hand("X", Key::RIGHT);
        assert!(page.sees("Map button B"));

        page.points("Left stick", [0.65, -0.45]).points("Right stick", [-0.30, 0.80]);
        assert!(page.sees("L-Stick (0.65, -0.45)"));
        assert!(page.sees("R-Stick (-0.30, 0.80)"));
    }
}
