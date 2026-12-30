//! The keys of what add-ons have in the clip's details are for what the user can see there.

use backspin_contract::place::{Content, Contribution};
use backspin_contract::view::{Kind, Node, Room};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_editor::Mode;

use crate::added::{Host, column, open, switch_on, tags, with_a_layer};
use crate::arranged::{is_heard, notes, pick};
use crate::rig::Rig;

/// The tags with all of them inside what `wrap` makes.
fn tags_in(wrap: impl FnOnce(Node) -> Node) -> Vec<(Contribution, Content)> {
    let (own, content) = tags(false).remove(0);
    let Content::View(view) = content else { unreachable!("the tags are a view") };
    vec![(own, Content::View(column(vec![wrap(view)])))]
}

fn click(rig: &mut Rig, role: Role, name: &str) {
    rig.harness.get_by_role_and_label(role, name).click();
    rig.harness.run_steps(3);
}

/// Regression: the keys of a part whose condition says no were taken all the same.
#[test]
fn a_part_that_is_not_there_has_no_key() {
    let host = Host::with(tags_in(|mut view| {
        view.look.room = Some(Box::new(Room { is_gone: Some(true), ..Room::default() }));
        view
    }));
    let (mut rig, _dir) = open("details-gone", Mode::Viewer, &host);
    assert!(rig.harness.query_by_label("Tags").is_none());
    assert!(!is_heard(&mut rig, &host));
}

/// Regression: so were those behind a line the user had closed, and what a line opened lay over what
/// stands below.
#[test]
fn a_part_behind_a_closed_line_has_no_key() {
    let host = Host::with(tags_in(|view| {
        let (label, trailing) = ("All tags".to_owned(), String::new());
        let line = Kind::Item { label, icon: None, trailing, starts_closed: true };
        Node { children: vec![view], ..line.into() }
    }));
    let (mut rig, _dir) = open("details-closed", Mode::Viewer, &host);
    assert!(!is_heard(&mut rig, &host));
    rig.harness.get_by_label("All tags").click();
    rig.harness.run_steps(3);
    let edge = |name: &str| rig.harness.get_by_label(name).rect();
    assert!(edge("Find a tag").bottom() < edge("Moments").top(), "the line is open and has room");
    assert!(is_heard(&mut rig, &host));
    click(&mut rig, Role::Button, "Full screen");
    assert!(is_heard(&mut rig, &host), "from full screen as the user left them");
}

/// Regression: the parts kept their keys while a panel or the settings of a layer stood over them.
#[test]
fn what_stands_over_the_details_takes_their_keys_away() {
    let mut beside = tags(false);
    beside.push(notes());
    let host = with_a_layer(beside);
    let (mut rig, _dir) = open("details-covered", Mode::Viewer, &host);
    assert!(is_heard(&mut rig, &host));
    pick(&mut rig, "Notes");
    assert!(!is_heard(&mut rig, &host), "the panel stands there");
    pick(&mut rig, "Details");
    assert!(is_heard(&mut rig, &host));

    switch_on(&mut rig);
    click(&mut rig, Role::Button, "Customize the score");
    assert!(rig.harness.query_by_label("Back to clip details").is_some());
    assert!(!is_heard(&mut rig, &host), "the settings of the layer stand there");
    rig.press(Key::Escape);
    rig.harness.run_steps(3);
    assert!(is_heard(&mut rig, &host));
}
