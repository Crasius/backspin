//! Add-ons from elsewhere on the settings' Add-ons page against the host in memory: a file is
//! installed and says so, and a new version that wants more waits for a yes.

use backspin_contract::link::{AddonState, Agreed, FromHost, ToHost};
use backspin_contract::package::{Permission, Wish};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedPackage;

use super::{Stage, World};
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;

const NOTES: &str = "Match Notes";
/// What the user picks.
const FILE: &str = r"C:\Downloads\notes\addon.json";

fn started(name: &str, addons: Vec<AddonState>) -> (Stage, FakeHost) {
    let host = FakeHost::new(addons);
    let world = World::new(name);
    let mut parts = world.parts();
    parts.host = host.parts();
    parts.pick_package = Box::new(|_| {
        let (answer, answered) = std::sync::mpsc::channel();
        answer.send(PickedPackage::Chosen(FILE.into())).unwrap();
        answered
    });
    let mut stage = world.start_with(parts);
    stage.settle();
    stage.open(Page::Addons);
    (stage, host)
}

fn shows(stage: &Stage, text: &str) -> bool {
    stage.harness.query_by_label_contains(text).is_some()
}

fn click(stage: &mut Stage, name: &str) {
    stage.harness.get_by_role_and_label(Role::Button, name).click();
    stage.settle();
}

/// What the host was told to install since the last look.
fn told(host: &FakeHost) -> Vec<ToHost> {
    let mut told = host.take_told();
    told.retain(|own| matches!(own, ToHost::Install { .. }));
    told
}

/// The add-on of somebody else, in this version.
fn notes(version: &str, stamp: u64) -> AddonState {
    let mut own = AddonState { is_ours: false, stamp, ..fake::notes() };
    own.package.version = version.to_owned();
    own
}

#[test]
fn an_add_on_comes_from_a_file_and_says_when_it_is_there() {
    let (mut stage, host) = started("arrivals-file", fake::addons());
    click(&mut stage, "Install from a file");
    assert_eq!(told(&host), [ToHost::Install { path: FILE.to_owned(), agreed: None }]);
    let mut all = fake::addons();
    all.push(AddonState { is_on: false, ..notes("1.2.0", 7) });
    host.say(FromHost::Addons(all));
    stage.settle();
    assert!(shows(&stage, "Match Notes 1.2.0 is installed."));

    click(&mut stage, "Install from a file");
    let text = "This is no add-on: pick the addon.json in the folder of an add-on";
    let (addon, detail) = (String::new(), String::new());
    host.say(FromHost::Failed { addon, what: "install".into(), text: text.into(), detail });
    stage.settle();
    assert!(stage.harness.query_by_label(text).is_some(), "with nobody's name before it");
}

/// What it wants stands there in words before anything changes.
#[test]
fn a_version_that_wants_more_waits_for_a_yes() {
    let mut addons = fake::addons();
    addons.push(notes("1.2.0", 7));
    let (mut stage, host) = started("arrivals-asks", addons);
    let wish =
        |permission: Permission, reason: &str| Wish { permission, reason: reason.to_owned() };
    let wishes = vec![
        wish(Permission::Internet("stats.example".to_owned()), "to show the ranks of a match"),
        wish(Permission::ChangeClips, "to name a clip by its round"),
    ];
    let asks = || FromHost::WantsMore {
        path: FILE.to_owned(),
        addon: "notes".to_owned(),
        name: NOTES.to_owned(),
        version: "1.3.0".to_owned(),
        sum: "5e0f".to_owned(),
        wishes: wishes.clone(),
    };
    host.say(asks());
    stage.settle();
    assert!(shows(&stage, "Update Match Notes to 1.3.0?"));
    assert!(shows(&stage, "It wants to do more than version 1.2.0:"));
    for line in ["stats.example", "To name a clip by its round."] {
        assert!(shows(&stage, line), "{line}");
    }
    stage.audit("the question of a new version");
    told(&host);
    click(&mut stage, "Cancel");
    assert_eq!(told(&host), []);
    assert!(!shows(&stage, "Update Match Notes to"));

    host.say(asks());
    stage.settle();
    click(&mut stage, "Update");
    let permissions = wishes.into_iter().map(|own| own.permission).collect();
    let (addon, version, sum) = ("notes".to_owned(), "1.3.0".to_owned(), "5e0f".to_owned());
    let agreed = Some(Agreed { addon, version, sum, permissions });
    assert_eq!(told(&host), [ToHost::Install { path: FILE.to_owned(), agreed }]);
}

#[test]
fn the_details_of_a_game_say_what_backspin_opens_for_it() {
    let mut addons = fake::addons();
    for own in addons.iter_mut().filter(|own| own.package.id == "cs2") {
        own.package.setup.games =
            vec![r#"{"id":"cs2","poll":{"port":2999},"report":{"hosts":["a.example"]}}"#.into()];
    }
    let (mut stage, _host) = started("arrivals-opens", addons);
    click(&mut stage, "Details of Counter-Strike 2");
    assert!(shows(&stage, "Port 2999 on this PC"));
    stage.audit("what Backspin opens for a game");
}
