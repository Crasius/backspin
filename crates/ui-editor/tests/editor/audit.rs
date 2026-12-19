//! Trim's buttons, and the clip audit over the stage's states.

use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::epaint::{ClippedShape, Shape};
use egui::{Color32, Key, Rect};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::Labels;
use ui_theme::test_support::clip_audit::{self, WINDOWS};

use crate::DEADLINE;
use crate::rig::Rig;

/// Every filled rect of the last frame, with its fill.
fn fills(shapes: &[ClippedShape]) -> Vec<(Rect, Color32)> {
    fn walk(shape: &Shape, found: &mut Vec<(Rect, Color32)>) {
        match shape {
            Shape::Rect(rect) => found.push((rect.rect, rect.fill)),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut found);
    }
    found
}

/// The buttons drawn on the primary fill (the inverse colour, the white button).
fn primary_buttons(rig: &Rig) -> Vec<String> {
    let primary = ui_theme::theme::palette(&rig.harness.ctx).inverse;
    let filled = fills(&rig.harness.output().shapes);
    let on_primary = |button: Rect| {
        filled.iter().any(|(rect, fill)| {
            *fill == primary
                && (rect.min - button.min).length() < 1.0
                && (rect.max - button.max).length() < 1.0
        })
    };
    let buttons = rig.harness.query_all_by_role(Role::Button);
    buttons
        .filter(|button| on_primary(button.rect()))
        .map(|button| button.accesskit_node().label().unwrap_or_default())
        .collect()
}

#[test]
fn save_as_new_clip_is_the_one_primary_button_after_cancel_and_trim_this_clip() {
    let _watchdog = Watchdog::new("one primary", DEADLINE);
    let mut rig = Rig::trim("primary", Labels::Off);
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.press(Key::I);
    rig.harness.remove_cursor();
    rig.harness.run_steps(12);
    assert_eq!(primary_buttons(&rig), ["Save as new clip"]);
    let right = |name: &str| rig.harness.get_by_role_and_label(Role::Button, name).rect();
    let (cancel, cut, save) = (right("Cancel"), right("Trim this clip"), right("Save as new clip"));
    assert!(cancel.right() < cut.left() && cut.right() < save.left(), "in that order");
    let controls = rig.places().controls;
    assert!((save.right() - controls.right()).abs() < 1.0, "the save ends the control row");
    // The editor before the shots, and the save that only wrote a sidecar.
    let gone = ["In", "Out", "Save", "Save trim", "Save smaller copy", "More actions", "Keys"];
    for label in gone {
        assert!(rig.harness.query_by_label(label).is_none(), "{label} is gone");
    }
}

#[test]
fn the_stages_states_fit_every_window() {
    let _watchdog = Watchdog::new("clip audit", DEADLINE);
    let mut rig = Rig::open("audit", Labels::Off);
    let mut found = clip_audit::audit(&mut rig.harness, "viewer", &WINDOWS);

    rig.press(Key::F2);
    rig.harness.run_steps(2);
    found.extend(clip_audit::audit(&mut rig.harness, "viewer renaming", &WINDOWS));
    rig.press(Key::Escape);
    rig.harness.run_steps(2);

    rig.press(Key::C);
    rig.harness.run_steps(3);
    found.extend(clip_audit::audit(&mut rig.harness, "viewer collections", &WINDOWS));
    rig.press(Key::Escape);
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.press(Key::I);
    rig.harness.run_steps(2);
    found.extend(clip_audit::audit(&mut rig.harness, "viewer cutting", &WINDOWS));
    rig.press(Key::Escape);
    rig.press(Key::Delete);
    rig.harness.run_steps(2);
    found.extend(clip_audit::audit(&mut rig.harness, "viewer asking to delete", &WINDOWS));
    rig.press(Key::Escape);
    rig.harness.run_steps(2);

    rig.press(Key::E);
    rig.press(Key::I);
    rig.harness.run_steps(2);
    found.extend(clip_audit::audit(&mut rig.harness, "trim", &WINDOWS));
    assert!(found.is_empty(), "{found:#?}");
}
