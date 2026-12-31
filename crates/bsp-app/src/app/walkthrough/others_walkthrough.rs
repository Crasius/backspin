//! Add-ons that need each other, on the settings' Add-ons page against the host in memory: whom one
//! needs comes on with it after a question, one that others need says who rests without it, a row that
//! rests has the way out beside it, and the details say who has to do with whom.

use backspin_contract::link::{AddonState, FromHost, Looks, NewVersion, Step, ToHost, Updates};
use backspin_contract::package::{Permission, Wish};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{Stage, World};
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;

const NOTES: &str = "Match Notes";
const LEAGUE: &str = "League of Legends";

/// Every add-on of the pictures and the notes; those named are off.
pub(super) fn addons(off: &[&str]) -> Vec<AddonState> {
    let mut all = fake::addons();
    all.push(fake::notes());
    for own in &mut all {
        own.is_on &= !off.contains(&own.package.id.as_str());
    }
    all
}

pub(super) fn started(name: &str, addons: Vec<AddonState>) -> (Stage, FakeHost) {
    let host = FakeHost::new(addons);
    let world = World::new(name);
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    stage.open(Page::Addons);
    (stage, host)
}

fn shows(stage: &Stage, text: &str) -> bool {
    stage.harness.query_by_label_contains(text).is_some()
}

pub(super) fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

/// What the host was told to switch since the last look.
fn switched(host: &FakeHost) -> Vec<(String, bool)> {
    let told = host.take_told().into_iter();
    let switched = told.filter_map(|told| match told {
        ToHost::Switch { addon, is_on } => Some((addon, is_on)),
        _ => None,
    });
    switched.collect()
}

/// The host says that these are the versions there are.
pub(super) fn says(stage: &mut Stage, host: &FakeHost, versions: Vec<NewVersion>) {
    host.say(FromHost::Updates(Updates { looks: Looks::Done, versions }));
    stage.settle();
}

#[test]
fn whom_an_add_on_needs_comes_on_with_it_after_a_question() {
    let (mut stage, host) = started("others-on", addons(&["league", "notes"]));
    click(&mut stage, Role::Switch, NOTES);
    assert!(shows(&stage, "Switch on Match Notes?"));
    assert!(shows(&stage, "It needs League of Legends to show your notes beside each match."));
    // What the other one may do, once somebody asks.
    assert!(!shows(&stage, "Know when you get a kill."));
    click(&mut stage, Role::Button, "League of Legends, What it may do");
    assert!(shows(&stage, "Know when you get a kill."));
    stage.audit("the question before a switch that takes another add-on along");
    assert_eq!(switched(&host), [], "nothing before the answer");
    click(&mut stage, Role::Button, "Cancel");
    assert!(!shows(&stage, "Switch on Match Notes?") && switched(&host).is_empty());

    click(&mut stage, Role::Switch, NOTES);
    click(&mut stage, Role::Button, "Switch on both");
    let both = [("league".to_owned(), true), ("notes".to_owned(), true)];
    assert_eq!(switched(&host), both, "whom it needs comes first");
    // Everything is there now, so a switch is just a switch.
    click(&mut stage, Role::Switch, NOTES);
    click(&mut stage, Role::Switch, NOTES);
    assert_eq!(switched(&host), [("notes".to_owned(), false), ("notes".to_owned(), true)]);
}

#[test]
fn a_chain_comes_on_as_a_whole_and_one_nobody_can_have_is_said() {
    let (mut stage, host) = started("others-chain", addons(&["matches", "league", "notes"]));
    click(&mut stage, Role::Switch, NOTES);
    assert!(shows(
        &stage,
        "League of Legends needs Matches, or another add-on that does the same."
    ));
    click(&mut stage, Role::Button, "Switch on all 3");
    let order: Vec<_> = switched(&host).into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, ["matches", "league", "notes"]);

    let mut without = addons(&["notes"]);
    without.retain(|own| own.package.id != "league");
    let (mut stage, host) = started("others-missing", without);
    // Nobody knows whether there is one, so the question leads there first and comes again. That a
    // look failed before is no answer to it.
    let looks = Looks::Failed("backspin-clips.com cannot be reached.".to_owned());
    host.say(FromHost::Updates(Updates { looks, versions: Vec::new() }));
    stage.settle();
    click(&mut stage, Role::Switch, NOTES);
    assert!(shows(&stage, "That is not on this PC yet."));
    let looks = stage.harness.query_all_by_role_and_label(Role::Button, "Look for updates");
    looks.last().expect("the question's").click();
    stage.settle();
    assert_eq!(host.take_told().last(), Some(&ToHost::LookForUpdates));
    says(&mut stage, &host, Vec::new());
    assert!(shows(&stage, "Match Notes needs League of Legends"));
    assert!(shows(&stage, "League of Legends is not installed."));
    assert!(!shows(&stage, "Cancel"), "there is nothing to ask");
    stage.audit("what an add-on lacks");
    // The one button has the focus.
    stage.harness.key_press(Key::Enter);
    stage.settle();
    assert!(!shows(&stage, "Match Notes needs League of Legends"));
    assert_eq!(switched(&host), [], "it stays off");
}

/// One click loads whom it needs, and the question comes again with what that one may do.
#[test]
fn whom_an_add_on_needs_is_loaded_before_both_come_on() {
    let mut without = addons(&["notes"]);
    let at = without.iter().position(|own| own.package.id == "league").unwrap();
    let league = AddonState { is_on: false, ..without.remove(at) };
    let (mut stage, host) = started("others-loaded", without.clone());
    let version = |step: Step| NewVersion {
        addon: "league".to_owned(),
        name: LEAGUE.to_owned(),
        version: "1.4.0".to_owned(),
        bytes: 1_400_000,
        step,
        ..NewVersion::default()
    };
    says(&mut stage, &host, vec![version(Step::Offered)]);
    click(&mut stage, Role::Switch, NOTES);
    assert!(shows(&stage, "Backspin loads League of Legends 1.4.0 first"));
    stage.audit("the question before one that is loaded first");
    click(&mut stage, Role::Button, "Install");
    assert_eq!(host.take_told().last(), Some(&ToHost::Update { addon: "league".to_owned() }));
    says(&mut stage, &host, vec![version(Step::Loading(50))]);
    assert!(!shows(&stage, "Switch on Match Notes?"));
    // It was here before, so what it wants beyond that is asked first, and the switch waits on.
    host.say(FromHost::WantsMore {
        path: "league.bspaddon".to_owned(),
        addon: "league".to_owned(),
        name: LEAGUE.to_owned(),
        version: "1.4.0".to_owned(),
        sum: "5e0f".to_owned(),
        wishes: vec![Wish {
            permission: Permission::ChangeClips,
            reason: "to name them".to_owned(),
        }],
        opens: Vec::new(),
    });
    says(&mut stage, &host, vec![version(Step::Offered)]);
    assert!(shows(&stage, "Install League of Legends 1.4.0?"));
    click(&mut stage, Role::Button, "Install");
    without.push(league);
    host.is_now(without);
    says(&mut stage, &host, vec![version(Step::Done)]);
    assert!(shows(&stage, "Switch on Match Notes?"));
    click(&mut stage, Role::Button, "Switch on both");
    let both = [("league".to_owned(), true), ("notes".to_owned(), true)];
    assert_eq!(switched(&host), both);
}

#[test]
fn who_rests_without_an_add_on_is_said_before_it_goes() {
    let (mut stage, host) = started("others-off", addons(&[]));
    click(&mut stage, Role::Switch, LEAGUE);
    assert!(shows(&stage, "Match Notes needs it and rests until it is on again."));
    stage.audit("the question before an add-on goes that another one needs");
    click(&mut stage, Role::Button, "Switch off");
    assert_eq!(switched(&host), [("league".to_owned(), false)]);

    // It rests, its own switch is still on, and the way out stands beside it.
    assert!(shows(&stage, "Rests: League of Legends is off"));
    let own = stage.harness.get_by_role_and_label(Role::Switch, NOTES);
    assert!(!own.accesskit_node().is_disabled());
    stage.audit("an add-on that rests");
    click(&mut stage, Role::Button, "Switch on League of Legends");
    assert_eq!(switched(&host), [("league".to_owned(), true)], "its line said what is asked");
    assert!(!shows(&stage, "Rests: "));

    // Nobody needs this one.
    click(&mut stage, Role::Switch, "Highlights");
    assert_eq!(switched(&host), [("highlights".to_owned(), false)]);
}

#[test]
fn the_details_say_who_has_to_do_with_whom() {
    let (mut stage, host) = started("others-details", addons(&["notes", "discord"]));
    // What it goes well with is not there, so its details open once.
    click(&mut stage, Role::Switch, NOTES);
    assert!(shows(&stage, "Needs, League of Legends, to show your notes beside each match."));
    assert!(shows(&stage, "Goes well with, Discord, to send a note with its clip."));
    stage.audit("whom an add-on goes well with");
    assert_eq!(switched(&host), [("notes".to_owned(), true)]);
    click(&mut stage, Role::Button, "Switch on Discord");
    assert_eq!(switched(&host), [("discord".to_owned(), true)]);
    assert!(stage.harness.query_by_label("Switch on Discord").is_none(), "it is on");

    click(&mut stage, Role::Button, "Details of League of Legends");
    assert!(shows(&stage, "Needed by, Match Notes"));
    // Closed by the user, they stay so.
    click(&mut stage, Role::Switch, "Discord");
    click(&mut stage, Role::Switch, NOTES);
    click(&mut stage, Role::Switch, NOTES);
    assert!(!shows(&stage, "Goes well with, "));
}
