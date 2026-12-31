//! The side panels as wide as the user drags them: the library's details, the panel beside the player
//! and the settings' sidebar. The line stays under the pointer, what stands beside it gives and takes
//! the room, a double-click brings the usual width back, Escape gives a drag up and closes nothing,
//! and the next start has the widths. With `BSP_SHOTS` set each is shot while its line is held.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, vec2};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;
use ui_theme::theme::tokens;

use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World};
use crate::app::nav::{Page, Section};

fn line(stage: &Stage, name: &str) -> Rect {
    stage.harness.get_by_role_and_label(Role::Splitter, name).rect()
}

/// Takes the line `name` and holds it `by` further to the right; where the pointer is.
fn hold(stage: &mut Stage, name: &str, by: f32) -> Pos2 {
    let from = line(stage, name).center();
    stage.move_to(from);
    stage.harness.drag_at(from);
    stage.harness.step();
    let to = from + vec2(by, 0.0);
    stage.harness.hover_at(to);
    stage.harness.step();
    stage.harness.step();
    to
}

/// Drags the line `name` `by` to the right, and checks that it is under the pointer.
fn drag(stage: &mut Stage, name: &str, by: f32) {
    let to = hold(stage, name, by);
    assert!((line(stage, name).center().x - to.x).abs() < 0.5, "{name} is under the pointer");
    shots::save(&stage.harness, &format!("panels {name}")).unwrap();
    stage.harness.drop_at(to);
    stage.settle();
    stage.check_frame();
}

#[test]
fn the_side_panels_take_the_width_the_user_drags_and_have_it_at_the_next_start() {
    const DETAILS: &str = "Width of the clip details";
    const PANEL: &str = "Width of the panel";
    const SIDEBAR: &str = "Width of the settings sidebar";
    let world = World::new("panels");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.harness.state_mut().library.open_details(bsp_model::ids::ClipId::from_u128(1));
    stage.settle();
    drag(&mut stage, DETAILS, -120.0);
    let kept = |stage: &Stage| {
        let own = &stage.harness.state().ui_state;
        [own.library_widths.details, own.panel_width, own.sidebar_width].map(f32::round)
    };
    let usual = [tokens::DETAILS_WIDTH, tokens::viewer::PANEL, tokens::SIDEBAR_WIDTH];
    assert_eq!(kept(&stage), [usual[0] + 120.0, usual[1], usual[2]]);

    // While the details are open, a click on a card shows that clip in them.
    stage.harness.get_by_role_and_label(Role::Button, "Close details").click();
    stage.settle();
    open_viewer(&mut stage, 1);
    let places = |stage: &Stage| stage.harness.get_by_label("Close (Esc)").rect().right();
    let (before, right) = (line(&stage, PANEL).left(), places(&stage));
    let to = hold(&mut stage, PANEL, -60.0);
    assert!((line(&stage, PANEL).center().x - to.x).abs() < 0.5);
    stage.harness.key_press(Key::Escape);
    stage.harness.step();
    stage.harness.drop_at(to);
    stage.settle();
    assert!(stage.harness.state().stage.is_open(), "Escape gave up the drag alone");
    assert_eq!((line(&stage, PANEL).left(), places(&stage)), (before, right));
    drag(&mut stage, PANEL, -60.0);
    let panel = kept(&stage)[1];
    assert!(panel >= usual[1] + 60.0, "{panel}");
    stage.harness.key_press(Key::Escape);
    stage.settle();

    stage.open(Page::Settings(Section::Recording));
    drag(&mut stage, SIDEBAR, 90.0);
    let all = [usual[0] + 120.0, panel, usual[2] + 90.0];
    assert_eq!(kept(&stage), all);

    let mut stage = stage.into_world().start();
    stage.settle();
    assert_eq!(kept(&stage), all, "at the next start");
    stage.open(Page::Settings(Section::Recording));
    let at = line(&stage, SIDEBAR).center();
    stage.move_to(at);
    // In one frame: the harness's clock goes too far between two for a double-click.
    for pressed in [true, false, true, false] {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        let click = Event::PointerButton { pos: at, button, pressed, modifiers };
        stage.harness.input_mut().events.push(click);
    }
    stage.settle();
    assert_eq!(kept(&stage)[2], usual[2], "a double-click");
}
