//! A game pad drawn by hand, to say what each button does.
//! Shows `area`s of a `drawing` that are picked, `point` for the sticks and a `walk` of buttons.

use backspin::prelude::*;

use crate::Workbench;

#[derive(Clone, Copy, Debug)]
struct PadButton {
    id: &'static str,
    label: &'static str,
    pos: [f32; 2],
    size: [f32; 2],
    round: bool,
}

const BUTTONS: &[PadButton] = &[
    PadButton { id: "lb", label: "LB", pos: [74.0, 26.0], size: [84.0, 24.0], round: false },
    PadButton { id: "rb", label: "RB", pos: [362.0, 26.0], size: [84.0, 24.0], round: false },
    PadButton { id: "d-up", label: "U", pos: [148.0, 152.0], size: [24.0, 24.0], round: false },
    PadButton { id: "d-left", label: "L", pos: [124.0, 176.0], size: [24.0, 24.0], round: false },
    PadButton { id: "d-right", label: "R", pos: [172.0, 176.0], size: [24.0, 24.0], round: false },
    PadButton { id: "d-down", label: "D", pos: [148.0, 200.0], size: [24.0, 24.0], round: false },
    PadButton { id: "view", label: "View", pos: [216.0, 114.0], size: [34.0, 20.0], round: false },
    PadButton { id: "menu", label: "Menu", pos: [270.0, 114.0], size: [34.0, 20.0], round: false },
    PadButton { id: "y", label: "Y", pos: [396.0, 82.0], size: [30.0, 30.0], round: true },
    PadButton { id: "x", label: "X", pos: [364.0, 114.0], size: [30.0, 30.0], round: true },
    PadButton { id: "b", label: "B", pos: [428.0, 114.0], size: [30.0, 30.0], round: true },
    PadButton { id: "a", label: "A", pos: [396.0, 146.0], size: [30.0, 30.0], round: true },
];

const ACTIONS: &[&str] =
    &["Unassigned", "Save clip", "Drop bookmark", "Toggle mic", "Push to talk"];

/// The outline of the pad itself.
fn shell(pad: View) -> View {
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
    pad.area("body", |own| own.path(outline).fill(Color::Surface).edge(2.0, Color::EDGE))
}

/// A stick of the pad: a ring with a thumb, moved by hand or arrow keys.
fn stick(name: &'static str, state: &State<[f64; 2]>) -> View<[f64; 2]> {
    point(name, state, [-1.0..=1.0, -1.0..=1.0]).step([0.1, 0.1]).face(|x, y| {
        let ring = column(())
            .size(56.0)
            .corners(Corners::Round)
            .fill(Color::GROUND)
            .edge(1.5, Color::EDGE);
        let thumb = column(())
            .size(20.0)
            .corners(Corners::Round)
            .fill(Tone::Accent)
            .edge(2.0, Color::ON_ACCENT)
            .raised()
            .at(x.over(0.0, 1.0), y.over(0.0, 1.0));
        stack((ring, thumb)).size(56.0)
    })
}

impl Workbench {
    pub fn controller_page(&self) -> View {
        let picked = self.ctrl_picked.get();
        let mappings = self.ctrl_map.get();

        let canvas = stack((
            Self::pad_view(&picked, &mappings),
            stick("Left stick", &self.ctrl_left).at(0.17, 0.34),
            stick("Right stick", &self.ctrl_right).at(0.65, 0.62),
        ))
        .width(share(1.0))
        .max_width(520.0)
        .ratio(520.0 / 300.0);

        let intro = column((
            title("Controller Mapper"),
            small("Hover or click any shape, walk buttons with arrow keys, drag the two analog sticks.")
                .muted(),
        ))
        .gap(2.0);
        let pad_and_strip = column((canvas, Self::button_strip(&picked))).gap(Space::Medium).grow();
        scroll(
            column((
                intro,
                column((pad_and_strip, self.map_panel(&picked, &mappings)))
                    .gap(Space::Large)
                    .when(wide(840.0), Roomed::across),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    /// The pad as a drawing whose buttons are clicked.
    fn pad_view(picked: &str, mappings: &[(String, String)]) -> View {
        let mut pad = shell(drawing(Drawing::new(520.0, 300.0)));
        for button in BUTTONS {
            let is_bound = mappings.iter().any(|(k, v)| k == button.id && v != "Unassigned");
            pad = Self::button_area(pad, button, picked == button.id, is_bound);
        }
        pad.named("Controller pad")
            .width(share(1.0))
            .height(share(1.0))
            .on(Key::RIGHT, Self::ctrl_walk.with(1))
            .on(Key::DOWN, Self::ctrl_walk.with(1))
            .on(Key::LEFT, Self::ctrl_walk.with(-1))
            .on(Key::UP, Self::ctrl_walk.with(-1))
    }

    fn button_area(pad: View, button: &'static PadButton, is_picked: bool, is_bound: bool) -> View {
        let base_fill = if is_bound { Color::Tone(Tone::Good).faded(0.28) } else { Color::CONTROL };
        let centre_x = button.pos[0] + button.size[0] * 0.5;
        let centre_y = button.pos[1] + button.size[1] * 0.5;
        pad.area(button.id, |own| {
            let shaped = if button.round {
                own.circle([centre_x, centre_y], button.size[0] * 0.5)
            } else {
                own.rect(button.pos, button.size).corners(6.0)
            };
            shaped
                .fill(base_fill)
                .edge(1.5, Color::EDGE)
                .when(Hover, |s| s.fill(Tone::Accent).edge(2.0, Color::ON_ACCENT))
                .when(Selected, |s| {
                    s.fill(Color::Tone(Tone::Accent).faded(0.45)).edge(2.5, Tone::Accent)
                })
                .selected(is_picked)
                .named(button.label)
                .draws(Drawing::new(520.0, 300.0).shape(Shape::Word {
                    center: [centre_x, centre_y],
                    text: button.label.into(),
                    size: 11.0,
                    most: button.size[0] - 4.0,
                    color: Color::Text,
                    face: Face::default(),
                    is_bold: true,
                    is_number: false,
                }))
                .on_click(Self::ctrl_pick.with(button.id))
        })
    }

    /// The same buttons as a row, so that Tab and the arrows reach every one.
    fn button_strip(picked: &str) -> View {
        let buttons = BUTTONS
            .iter()
            .map(|button| Self::strip_button(button, picked == button.id))
            .collect::<Vec<_>>();
        walk(Walk::Both, wrap(buttons).gap(6.0))
    }

    fn strip_button(button: &'static PadButton, is_picked: bool) -> View {
        let face = small(button.label)
            .pad(Pads::of(8.0, 4.0))
            .corners(Corners::Control)
            .fill(Color::CONTROL)
            .edge(1.0, Color::Line)
            .when(Hover, |s| s.fill(Color::HOVER))
            .when(Checked, |s| {
                s.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.16))
            });
        pickable(format!("Select {}", button.label), is_picked, face)
            .on_click(Self::ctrl_pick.with(button.id))
            .key(button.id)
    }

    /// What the picked button does, and what else it could do.
    fn map_panel(&self, picked: &str, mappings: &[(String, String)]) -> View {
        let button = BUTTONS.iter().find(|own| own.id == picked).unwrap_or(&BUTTONS[0]);
        let current =
            mappings.iter().find(|(k, _)| k == button.id).map_or("Unassigned", |(_, v)| v.as_str());
        let tone = if current == "Unassigned" { Tone::Neutral } else { Tone::Good };
        let actions = ACTIONS
            .iter()
            .map(|&action| Self::action_line(button.id, action, action == current))
            .collect::<Vec<_>>();
        let [left, right] = [self.ctrl_left.get(), self.ctrl_right.get()];

        card((
            row((
                icon(Icon::GAME_CONTROLLER).size(18.0).ink(Tone::Accent),
                heading(format!("Map button {}", button.label)).grow(),
                chip(current).tone(tone),
            ))
            .gap(Space::Small)
            .align(Align::Center),
            small("Choose what Backspin does when this button is pressed:").muted(),
            column(actions).gap(4.0),
            divider(),
            row((
                small(format!("L-Stick ({:.2}, {:.2})", left[0], left[1])).muted().number().grow(),
                small(format!("R-Stick ({:.2}, {:.2})", right[0], right[1])).muted().number(),
            )),
        ))
        .gap(Space::Small)
        .min_width(260.0)
        .grow()
    }

    fn action_line(button: &'static str, action: &'static str, is_current: bool) -> View {
        let mark = icon(if is_current { Icon::CHECK_CIRCLE } else { Icon::CIRCLE })
            .size(15.0)
            .ink(if is_current { Color::Tone(Tone::Accent) } else { Color::Faint });
        let face = row((mark, label(action).grow()))
            .gap(Space::Small)
            .pad(Pads::of(10.0, 6.0))
            .corners(Corners::Control)
            .when(is_current, |s| s.fill(Color::Tone(Tone::Accent).faded(0.14)))
            .when(Hover, |s| s.fill(Color::HOVER));
        pressable(action, face).on_click(Self::ctrl_assign.with((button, action)))
    }

    fn ctrl_pick(&self, id: &'static str) {
        self.ctrl_picked.set(id.to_owned());
    }

    fn ctrl_walk(&self, by: isize) {
        let cur = self.ctrl_picked.get();
        let at = BUTTONS.iter().position(|b| b.id == cur).unwrap_or(0);
        let next = (at + BUTTONS.len()).saturating_add_signed(by) % BUTTONS.len();
        self.ctrl_picked.set(BUTTONS[next].id.to_owned());
    }

    fn ctrl_assign(&self, (id, action): (&'static str, &'static str)) {
        self.ctrl_map.update(|all| {
            if let Some(entry) = all.iter_mut().find(|(k, _)| k == id) {
                action.clone_into(&mut entry.1);
            } else {
                all.push((id.to_owned(), action.to_owned()));
            }
        });
    }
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
