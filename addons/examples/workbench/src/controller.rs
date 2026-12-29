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

const ACTIONS: &[&str] = &["Unassigned", "Save clip", "Drop bookmark", "Toggle mic", "Push to talk"];

impl Workbench {
    pub fn controller_page(&self) -> View {
        let picked = self.ctrl_picked.get();
        let mappings = self.ctrl_map.get();
        let left = self.ctrl_left.get();
        let right = self.ctrl_right.get();

        let body_path = path([105.0, 56.0])
            .line([415.0, 56.0])
            .curve([476.0, 56.0], [496.0, 150.0], [472.0, 250.0])
            .curve([458.0, 290.0], [412.0, 290.0], [386.0, 240.0])
            .line([354.0, 198.0])
            .line([166.0, 198.0])
            .line([134.0, 240.0])
            .curve([108.0, 290.0], [62.0, 290.0], [48.0, 250.0])
            .curve([24.0, 150.0], [44.0, 56.0], [105.0, 56.0])
            .close();

        let mut pad = drawing(Drawing::new(520.0, 300.0))
            .area("body", |own| {
                own.path(body_path)
                    .fill(Color::Surface)
                    .edge(2.0, Color::EDGE)
            });

        for btn in BUTTONS {
            let is_picked = picked == btn.id;
            let mapped = mappings.iter().find(|(k, _)| k == btn.id).map(|(_, v)| v.as_str());
            let has_binding = mapped.is_some_and(|v| v != "Unassigned");
            let base_fill = if has_binding {
                Color::Tone(Tone::Good).faded(0.28)
            } else {
                Color::CONTROL
            };
            let cx = btn.pos[0] + btn.size[0] * 0.5;
            let cy = btn.pos[1] + btn.size[1] * 0.5;
            pad = pad.area(btn.id, |own| {
                let shaped = if btn.round {
                    own.circle([cx, cy], btn.size[0] * 0.5)
                } else {
                    own.rect(btn.pos, btn.size).corners(Corners::Points([6.0; 4]))
                };
                shaped
                    .fill(base_fill)
                    .edge(1.5, Color::EDGE)
                    .when(Hover, |s| s.fill(Tone::Accent).edge(2.0, Color::ON_ACCENT))
                    .when(Selected, |s| s.fill(Color::Tone(Tone::Accent).faded(0.45)).edge(2.5, Tone::Accent))
                    .selected(is_picked)
                    .named(btn.label)
                    .draws(Drawing::new(520.0, 300.0).shape(Shape::Word {
                        center: [cx, cy],
                        text: btn.label.into(),
                        size: 11.0,
                        most: btn.size[0] - 4.0,
                        color: Color::Text,
                        face: Face::default(),
                        is_bold: true,
                        is_number: false,
                    }))
                    .on_click(Self::ctrl_pick.with(btn.id))
                    .on(Key::RIGHT, Self::ctrl_walk.with(1))
                    .on(Key::DOWN, Self::ctrl_walk.with(1))
                    .on(Key::LEFT, Self::ctrl_walk.with(-1))
                    .on(Key::UP, Self::ctrl_walk.with(-1))
            });
        }

        let pad_view = pad
            .named("Controller pad")
            .width(share(1.0))
            .height(share(1.0))
            .on(Key::RIGHT, Self::ctrl_walk.with(1))
            .on(Key::DOWN, Self::ctrl_walk.with(1))
            .on(Key::LEFT, Self::ctrl_walk.with(-1))
            .on(Key::UP, Self::ctrl_walk.with(-1));

        let stick = |name: &'static str, state: &State<[f64; 2]>| {
            point(name, state, [-1.0..=1.0, -1.0..=1.0])
                .step([0.1, 0.1])
                .face(|x, y| {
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
        };

        let controller_canvas = stack((
            pad_view,
            stick("Left stick", &self.ctrl_left).at(0.17, 0.34),
            stick("Right stick", &self.ctrl_right).at(0.65, 0.62),
        ))
        .width(share(1.0))
        .max_width(520.0)
        .ratio(520.0 / 300.0);

        // Keyboard-walkable button strip mirroring the shapes for Tab + arrow accessibility.
        let button_walk = walk(
            Walk::Both,
            wrap(
                BUTTONS
                    .iter()
                    .map(|b| {
                        let is_picked = picked == b.id;
                        pickable(
                            format!("Select {}", b.label),
                            is_picked,
                            small(b.label)
                                .pad(Pads::of(8.0, 4.0))
                                .corners(Corners::Control)
                                .fill(Color::CONTROL)
                                .edge(1.0, Color::Line)
                                .when(Hover, |s| s.fill(Color::HOVER))
                                .when(Checked, |s| s.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.16))),
                        )
                        .on_click(Self::ctrl_pick.with(b.id))
                        .key(b.id)
                    })
                    .collect::<Vec<_>>(),
            )
            .gap(6.0),
        );

        let picked_btn = BUTTONS.iter().find(|b| b.id == picked).unwrap_or(&BUTTONS[0]);
        let current_action = mappings
            .iter()
            .find(|(k, _)| k == picked_btn.id)
            .map(|(_, v)| v.as_str())
            .unwrap_or("Unassigned");

        let map_panel = card((
            row((
                icon(Icon::GAME_CONTROLLER).size(18.0).ink(Tone::Accent),
                heading(format!("Map button {}", picked_btn.label)).grow(),
                chip(current_action).tone(if current_action == "Unassigned" {
                    Tone::Neutral
                } else {
                    Tone::Good
                }),
            ))
            .gap(Space::Small)
            .align(Align::Center),
            small("Choose what Backspin does when this button is pressed:").muted(),
            column(
                ACTIONS
                    .iter()
                    .map(|&act| {
                        let is_cur = act == current_action;
                        pressable(
                            act,
                            row((
                                icon(if is_cur { Icon::CHECK_CIRCLE } else { Icon::CIRCLE })
                                    .size(15.0)
                                    .ink(if is_cur { Color::Tone(Tone::Accent) } else { Color::Faint }),
                                label(act).grow(),
                            ))
                            .gap(Space::Small)
                            .pad(Pads::of(10.0, 6.0))
                            .corners(Corners::Control)
                            .when(is_cur, |s| s.fill(Color::Tone(Tone::Accent).faded(0.14)))
                            .when(Hover, |s| s.fill(Color::HOVER)),
                        )
                        .on_click(Self::ctrl_assign.with((picked_btn.id, act)))
                    })
                    .collect::<Vec<_>>(),
            )
            .gap(4.0),
            divider(),
            row((
                small(format!("L-Stick ({:.2}, {:.2})", left[0], left[1])).muted().number().grow(),
                small(format!("R-Stick ({:.2}, {:.2})", right[0], right[1])).muted().number(),
            )),
        ))
        .gap(Space::Small)
        .min_width(260.0)
        .grow();

        scroll(
            column((
                column((
                    title("Controller Mapper"),
                    small("Hover or click any shape, walk buttons with arrow keys, drag the two analog sticks.")
                        .muted(),
                ))
                .gap(2.0),
                column((
                    column((controller_canvas, button_walk)).gap(Space::Medium).grow(),
                    map_panel,
                ))
                .gap(Space::Large)
                .when(wide(840.0), Roomed::across),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    fn ctrl_pick(&self, id: &'static str) {
        self.ctrl_picked.set(id.to_owned());
    }

    fn ctrl_walk(&self, delta: i32) {
        let cur = self.ctrl_picked.get();
        let idx = BUTTONS.iter().position(|b| b.id == cur).unwrap_or(0) as i32;
        let next = (idx + delta).rem_euclid(BUTTONS.len() as i32) as usize;
        self.ctrl_picked.set(BUTTONS[next].id.to_owned());
    }

    fn ctrl_assign(&self, (id, action): (&'static str, &'static str)) {
        self.ctrl_map.update(|all| {
            if let Some(entry) = all.iter_mut().find(|(k, _)| k == id) {
                entry.1 = action.to_owned();
            } else {
                all.push((id.to_owned(), action.to_owned()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::{On, Value};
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

        page.does("Left stick", On::Change, Value::Point([0.65, -0.45]));
        page.does("Right stick", On::Change, Value::Point([-0.30, 0.80]));
        assert!(page.sees("L-Stick (0.65, -0.45)"));
        assert!(page.sees("R-Stick (-0.30, 0.80)"));
    }
}
