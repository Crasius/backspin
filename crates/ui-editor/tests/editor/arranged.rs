//! The details beside the player as an add-on arranges them: the app's own and what the others have
//! there, each behind a tab.

use backspin_contract::link::ToHost;
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Arrange, Arranged, Kind, Node, TextStyle};
use egui::Event;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_editor::Mode;
use ui_theme::test_support::shots;

use crate::added::{Host, acted, column, contribution, open, tags, text};
use crate::areas::stands;
use crate::rig::Rig;

/// `added().with(original().titled("Clip")).arrange(Arrange::Tabs)`
fn in_tabs() -> (Contribution, Content) {
    let title = "Clip".to_owned();
    let clip = Node { children: vec![Kind::Original.into()], ..Kind::Titled { title }.into() };
    let how = Arranged { how: Arrange::Tabs, ..Arranged::default() };
    let children = vec![clip, Kind::Arranged(how).into()];
    let view = Node { children, ..Kind::Added.into() };
    stands("Details as tabs", Stands::Instead, "/details", view)
}

pub fn notes() -> (Contribution, Content) {
    let lines = ["0:17 Reloaded too early", "0:26 Good flash, take the kill"];
    let lines = lines.map(|own| text(own, TextStyle::Body)).to_vec();
    (contribution("notes", &Place::PlayerPanel, "Notes"), Content::View(column(lines)))
}

fn says(rig: &Rig, words: &str) -> bool {
    rig.harness.query_by_label(words).is_some()
}

fn has_mix(rig: &Rig) -> bool {
    rig.harness.query_by_role_and_label(Role::Heading, "Listening mix").is_some()
}

pub fn pick(rig: &mut Rig, tab: &str) {
    rig.harness.get_by_role_and_label(Role::Tab, tab).click();
    rig.harness.run_steps(3);
}

/// Whether the user's hand reached the tags.
pub fn is_heard(rig: &mut Rig, host: &Host) -> bool {
    acted(host);
    rig.harness.event(Event::Text("#".into()));
    rig.harness.run_steps(2);
    !acted(host).is_empty()
}

#[test]
fn the_details_of_the_player_become_tabs_with_the_older_parts_of_the_others() {
    let mut tags = tags(false);
    tags.push(notes());
    let host = Host::of(vec![("Coach", vec![in_tabs()]), ("Matches", tags)]);
    let (mut rig, _dir) = open("arranged-details", Mode::Viewer, &host);
    let places = rig.shell().added.as_ref().expect("the add-on's places");
    places.switch("coach", true);
    rig.harness.run_steps(4);

    assert!(has_mix(&rig), "the app's own part is the first");
    assert!(rig.harness.query_by_role_and_label(Role::Tab, "Details").is_none(), "no second row");
    shots::save(&rig.harness, "arranged-details-clip").unwrap();
    assert!(!says(&rig, "Find a tag"), "the tags are behind their tab");
    assert!(!is_heard(&mut rig, &host), "with their keys");
    rig.harness.run_steps(3);
    let is_shown = |message: &ToHost| matches!(message, ToHost::Show { .. });
    assert!(!host.sent(is_shown), "and nobody asks for them meanwhile");

    pick(&mut rig, "Tags");
    assert!(says(&rig, "Find a tag") && !has_mix(&rig));
    assert!(is_heard(&mut rig, &host));
    shots::save(&rig.harness, "arranged-details-tags").unwrap();
    pick(&mut rig, "Notes");
    assert!(says(&rig, "0:17 Reloaded too early"));
    shots::save(&rig.harness, "arranged-details-notes").unwrap();

    // Without the coach everything is where it was.
    let places = rig.shell().added.as_ref().expect("the add-on's places");
    places.switch("coach", false);
    rig.harness.run_steps(4);
    assert!(has_mix(&rig));
    assert!(rig.harness.query_by_role_and_label(Role::Tab, "Details").is_some());
}
