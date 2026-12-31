//! What comes and goes on the settings' Add-ons page against the host in memory: ours with the setup;
//! one from elsewhere waits for a yes, is installed and says so, and so does a new version that wants
//! more.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use backspin_contract::link::{AddonState, Agreed, FromHost, ToHost};
use backspin_contract::package::{Permission, Wish};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedPackage;

use super::addons_walkthrough::shot;
use super::others_walkthrough::with_setup;
use super::{Stage, World};
use crate::app::host::OpensSetup;
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;

/// What the user picks.
const FILE: &str = r"C:\Downloads\notes-1.2.0.bspaddon";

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
    own.package.author = "Mara Lindt".to_owned();
    own
}

fn wish(permission: Permission, reason: &str) -> Wish {
    Wish { permission, reason: reason.to_owned() }
}

/// The host asks about what the user picked: this version, which wants to do `wishes`.
fn asks(version: &str, wishes: &[Wish]) -> FromHost {
    let mut package = notes(version, 0).package;
    package.setup.permissions = wishes.to_vec();
    FromHost::WantsMore {
        path: FILE.to_owned(),
        package: Box::new(package),
        sum: "5e0f".to_owned(),
        wishes: wishes.to_vec(),
    }
}

/// The yes to [`asks`].
fn yes(version: &str, wishes: &[Wish]) -> ToHost {
    let permissions = wishes.iter().map(|own| own.permission.clone()).collect();
    let (addon, version, sum) = ("notes".to_owned(), version.to_owned(), "5e0f".to_owned());
    let agreed = Some(Agreed { addon, version, sum, permissions });
    ToHost::Install { path: FILE.to_owned(), agreed }
}

/// Who made it and what it may do stand there in words before anything changes.
#[test]
fn an_add_on_from_a_file_asks_first_and_says_when_it_is_there() {
    let (mut stage, host) = started("arrivals-file", fake::addons());
    click(&mut stage, "Install from a file");
    assert_eq!(told(&host), [ToHost::Install { path: FILE.to_owned(), agreed: None }]);
    let wishes = [
        wish(Permission::Internet("stats.example".to_owned()), "to show the ranks of a match"),
        wish(Permission::ChangeClips, "to name a clip by its round"),
    ];
    host.say(asks("1.2.0", &wishes));
    stage.settle();
    for line in [
        "Install Match Notes 1.2.0?",
        "By Mara Lindt. Not made or checked by Backspin.",
        "It is on once it is installed, and may then do this:",
        "To show the ranks of a match. Connects only to these servers.",
        "stats.example",
        "To name a clip by its round.",
    ] {
        assert!(shows(&stage, line), "{line}");
    }
    stage.audit("the question before an add-on from elsewhere");
    for (theme, name) in [(Theme::Light, "arrivals-light"), (Theme::Dark, "arrivals")] {
        shot(&mut stage, theme, name);
    }
    click(&mut stage, "Install");
    assert_eq!(told(&host), [yes("1.2.0", &wishes)]);

    let mut all = fake::addons();
    all.push(notes("1.2.0", 7));
    host.say(FromHost::Addons(all));
    stage.settle();
    assert!(shows(&stage, "Match Notes 1.2.0 is installed."));
    assert!(
        shows(&stage, "By Mara Lindt. Your notes to each match."),
        "the list names who made it"
    );

    click(&mut stage, "Install from a file");
    let text = "This is no add-on: pick its file, or the addon.json in its folder";
    let (addon, detail) = (String::new(), String::new());
    host.say(FromHost::Failed { addon, what: "install".into(), text: text.into(), detail });
    stage.settle();
    assert!(stage.harness.query_by_label(text).is_some(), "with nobody's name before it");
}

/// One that asks for nothing asks all the same, and none can say that Backspin made it.
#[test]
fn a_strangers_add_on_is_never_said_to_be_backspins() {
    let (mut stage, host) = started("arrivals-name", fake::addons());
    let mut own = notes("1.2.0", 7);
    own.package.author = "The Backspin team".to_owned();
    host.say(FromHost::WantsMore {
        path: FILE.to_owned(),
        package: Box::new(own.package.clone()),
        sum: "5e0f".to_owned(),
        wishes: Vec::new(),
    });
    stage.settle();
    assert!(stage.harness.query_by_label("Not made or checked by Backspin.").is_some());
    assert!(shows(&stage, "It is on once it is installed. It asks for no permission."));
    click(&mut stage, "Cancel");
    assert_eq!(told(&host), []);

    let mut all = fake::addons();
    all.push(own);
    host.say(FromHost::Addons(all));
    stage.settle();
    assert!(shows(&stage, "Not by Backspin. Your notes to each match."));
    click(&mut stage, "Details of Match Notes");
    assert!(!shows(&stage, "The Backspin team"));
}

/// What it wants stands there in words before anything changes.
#[test]
fn a_version_that_wants_more_waits_for_a_yes() {
    let mut addons = fake::addons();
    addons.push(notes("1.2.0", 7));
    let (mut stage, host) = started("arrivals-asks", addons);
    let wishes = [
        wish(Permission::Internet("stats.example".to_owned()), "to show the ranks of a match"),
        wish(Permission::ChangeClips, "to name a clip by its round"),
    ];
    host.say(asks("1.3.0", &wishes));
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

    host.say(asks("1.3.0", &wishes));
    stage.settle();
    click(&mut stage, "Update");
    assert_eq!(told(&host), [yes("1.3.0", &wishes)]);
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

/// The portable folder has no setup, and so no button for it.
#[test]
fn the_setup_opens_from_the_page_where_one_installed_backspin() {
    let (stage, _host) = started("arrivals-portable", fake::addons());
    assert!(stage.harness.query_by_label("Add or remove").is_none());

    let opened = Rc::new(Cell::new(0));
    let counts = Rc::clone(&opened);
    let opens = move || {
        counts.set(counts.get() + 1);
        if counts.get() == 1 { Ok(()) } else { Err(io::Error::other("it is gone")) }
    };
    let (mut stage, _host) = with_setup("arrivals-setup", fake::addons(), Some(Box::new(opens)));
    stage.audit("the head of the Add-ons page with the setup");
    click(&mut stage, "Add or remove");
    assert_eq!(opened.get(), 1);
    assert!(!shows(&stage, "The setup did not open"));
    click(&mut stage, "Add or remove");
    assert!(shows(&stage, "The setup did not open: it is gone"));
}

/// A game goes as every other add-on does. The question names the setup only where it brings the game
/// back.
#[test]
fn a_game_is_uninstalled_from_its_details() {
    let opens = || Some(Box::new(|| Ok(())) as OpensSetup);
    for (name, setup, is_named) in
        [("uninstall-setup", opens(), true), ("uninstall-portable", None, false)]
    {
        let (mut stage, host) = with_setup(name, fake::addons(), setup);
        click(&mut stage, "Details of Counter-Strike 2");
        click(&mut stage, "Uninstall");
        assert!(shows(&stage, "Uninstall Counter-Strike 2?"));
        assert_eq!(shows(&stage, "You can add it again with the Backspin setup."), is_named);
        host.take_told();
        let buttons = stage.harness.get_all_by_role_and_label(Role::Button, "Uninstall");
        buttons.last().unwrap().click();
        stage.settle();
        assert!(host.take_told().contains(&ToHost::Remove { addon: "cs2".to_owned() }));
    }
}
