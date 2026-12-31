//! The settings' Add-ons page and an add-on's page against the host in memory: every add-on the
//! host lists has a row, one that cannot run here says so with its switch disabled, a switch goes
//! to the host, an add-on that is on brings its page into the sidebar, its details say what it may
//! do, "Open" asks the add-on for its view, one that ended offers "Start again", and "Uninstall"
//! takes it off this PC after a question.

use backspin_contract::link::{AddonState, Condition, FromHost, ToHost};
use backspin_contract::package::{Matter, Permission, Wish};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use bsp_store::packages::{self, arriving::Arriving};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::copies_walkthrough::with_copy;
use super::host_walkthrough::words;
use super::{Stage, World};
use crate::app::host::HostParts;
use crate::app::host::fake::{self, FakeHost, private_cloud, storage};
use crate::app::nav::{Page, Section};

const ID: &str = "s3-storage";
/// The storage's name and its page's title.
const NAME: &str = "Private Cloud";
const PAGE: &str = "Private Cloud";
/// The button that opens its details.
const DETAILS: &str = "Details of Private Cloud";

/// One that was made for another Backspin.
fn too_old() -> AddonState {
    let mut own = storage("network-share", "Network share (NAS)", false);
    own.condition = Condition::Cannot("It was made for an older Backspin".to_owned());
    own
}

fn started(name: &str, host: &FakeHost) -> Stage {
    let world = World::new(name);
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    stage.open(Page::Addons);
    stage
}

/// The two storages, the first with a page that shows something.
fn both() -> FakeHost {
    FakeHost::new(vec![private_cloud(false), too_old()])
        .with_view(&format!("{ID}/settings"), words("Your bucket"))
}

fn shows(stage: &Stage, text: &str) -> bool {
    stage.harness.query_by_label_contains(text).is_some()
}

fn click(stage: &mut Stage, name: &str) {
    stage.harness.get_by_role_and_label(Role::Button, name).click();
    stage.settle();
}

fn switch(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::Switch, NAME).click();
    stage.settle();
}

/// The page of the S3 storage in the settings.
fn its_page(stage: &mut Stage) -> Page {
    Page::OwnSettings(stage.harness.state_mut().host.slot(ID, "settings"))
}

/// Where the row of the add-on `name` stands, and whether its details are open.
fn row(stage: &Stage, name: &str) -> (egui::Rect, bool) {
    let details = format!("Details of {name}");
    let row = stage.harness.get_by_role_and_label(Role::Button, &details);
    (row.rect(), row.accesskit_node().data().is_expanded() == Some(true))
}

/// The group `title` and the rows of `names`, from top to bottom.
fn group(stage: &Stage, title: &str, names: &[&str]) -> Vec<egui::Rect> {
    let title = stage.harness.get_by_role_and_label(Role::Label, title).rect();
    [title].into_iter().chain(names.iter().map(|name| row(stage, name).0)).collect()
}

/// Which group an add-on is in the app reads from what it brings: no package names one.
#[test]
fn add_ons_stand_under_what_they_are_for_and_games_beside_the_others() {
    let mut stage = started("addons-groups", &FakeHost::new(fake::addons()));
    let games = ["Apex Legends", "Counter-Strike 2", "League of Legends", "THE FINALS", "VALORANT"];
    let library = ["Discord", "Highlights", "Matches"];
    let left = group(&stage, "Games", &games);
    let right = [
        group(&stage, "Storage", &["Your own storage"]),
        group(&stage, "Library", &library),
        group(&stage, "More", &["Aim trainers"]),
    ]
    .concat();
    for one in [&left, &right] {
        assert!(one.is_sorted_by(|above, below| above.bottom() <= below.top() + 0.5), "{one:?}");
    }
    assert!((left[0].top() - right[0].top()).abs() < 0.5, "they start on one line");
    assert!(left.iter().all(|own| own.right() < right[0].left()), "{left:?} {right:?}");

    // One is open at a time, whatever its group.
    for name in ["VALORANT", "Discord"] {
        click(&mut stage, &format!("Details of {name}"));
        let is_open = |name: &&str| row(&stage, name).1;
        let open: Vec<_> = games.iter().chain(&library).copied().filter(is_open).collect();
        assert_eq!(open, [name]);
    }
}

#[test]
fn the_add_ons_page_lists_every_package_and_its_switch_starts_one() {
    let host = both();
    let mut stage = started("addons-list", &host);
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Add-ons").is_some());
    let share = stage.harness.get_by_role_and_label(Role::Switch, "Network share (NAS)");
    assert!(share.accesskit_node().is_disabled(), "the wrong contract cannot be switched on");
    let is_switch = |told: &ToHost| matches!(told, ToHost::Switch { .. });
    assert!(!host.take_told().iter().any(is_switch), "nothing starts while the switch is off");
    switch(&mut stage);
    let on = ToHost::Switch { addon: ID.to_owned(), is_on: true };
    assert!(host.take_told().contains(&on), "the switch goes to the host");
    assert!(shows(&stage, "Uploads older clips to your own S3 storage"), "what it is for");
    let item = stage.harness.query_by_role_and_label(Role::Button, PAGE);
    assert!(item.is_some(), "its page in the sidebar");
    // Everything it may do, with its own rules.
    assert!(!shows(&stage, "Network, "), "closed until asked");
    click(&mut stage, DETAILS);
    assert!(shows(&stage, "Network, Connects only to the S3 storage you enter."));
    assert!(shows(&stage, "Background, Keeps uploading when the Backspin window is closed."));
    click(&mut stage, DETAILS);
    assert!(!shows(&stage, "Network, "), "a second click closes them");
}

/// It is on, and nobody told it where: its line says so in place of what it is for.
#[test]
fn a_storage_that_is_on_and_not_set_up_says_so() {
    let host = FakeHost::new(vec![AddonState { storage: None, ..private_cloud(true) }]);
    let stage = started("addons-unset", &host);
    assert!(shows(&stage, "Nothing set up yet."));
    assert!(!shows(&stage, "Uploads older clips to your own S3 storage"));
}

/// Backspin Cloud, which connects to servers of its own.
fn cloud() -> AddonState {
    let mut own = storage("backspin-cloud", "Backspin Cloud", false);
    let package = &mut own.package;
    package.description =
        "Keeps your clips in Backspin Cloud and plays them from there.".to_owned();
    package.version = "0.7.3".to_owned();
    package.author = "Backspin".to_owned();
    let hosts = [
        "cloud.backspin-clips.com",
        "s3.eu-central-003.backblazeb2.com",
        "*.s3.eu-central-003.backblazeb2.com",
        "fsn1.your-objectstorage.com",
        "*.fsn1.your-objectstorage.com",
        "nbg1.your-objectstorage.com",
        "*.nbg1.your-objectstorage.com",
        "hel1.your-objectstorage.com",
        "*.hel1.your-objectstorage.com",
        "3cb3298304803a2f049fc2786d531a04.eu.r2.cloudflarestorage.com",
        "*.3cb3298304803a2f049fc2786d531a04.eu.r2.cloudflarestorage.com",
        "media.backspin-clips.com",
        "*.media.backspin-clips.com",
    ];
    package.setup.permissions.extend(hosts.map(|host| Wish {
        permission: Permission::Internet(host.to_owned()),
        reason: "to keep your clips".to_owned(),
    }));
    let rules = [
        (Matter::Network, "Connects only to the servers of Backspin Cloud."),
        (
            Matter::Clips,
            "Uploads the clips your rules pick and those you pick yourself. A clip gets a link only \
             when you share it.",
        ),
        (
            Matter::RemoveVideos,
            "Only after a checked upload, and only if you set it up or ask for it.",
        ),
        (Matter::Credentials, "Keeps your sign-in in Windows' Credential Manager."),
        (
            Matter::Background,
            "Keeps uploading when the Backspin window is closed. Automatic uploads wait while a \
             game runs.",
        ),
        (
            Matter::Browser,
            "Opens the sign-in and your account in your browser when you click them.",
        ),
        (
            Matter::GraphicsCard,
            "Converts a clip you share when browsers don't play it or you pick a smaller quality.",
        ),
    ];
    package.setup.rules = rules.map(|(about, rule)| fake::rule(about, rule)).into();
    own
}

/// Fifteen add-ons stand on one page of a 1080p window by their names, and the details of one name
/// every server it connects to.
#[test]
fn fifteen_add_ons_fit_one_page_and_name_their_servers() {
    let mut share = too_old();
    let old = "Needs an update for this version of Backspin";
    share.condition = Condition::Cannot(old.to_owned());
    share.package.icon = None;
    let mut all = vec![cloud(), private_cloud(false), share];
    for n in 1..=12 {
        let mut more = storage(&format!("more-{n:02}"), &format!("Sample {n:02}"), false);
        more.package.description = "Stands here to fill the list.".to_owned();
        more.package.icon = None;
        all.push(more);
    }
    let mut stage = started("addons-many", &FakeHost::new(all));
    stage.harness.set_size(egui::vec2(1920.0, 1080.0));
    stage.settle();
    let top = |stage: &Stage, name: &str| {
        stage.harness.get_by_role_and_label(Role::Switch, name).rect().top()
    };
    let names = ["Backspin Cloud", "Network share (NAS)", NAME, "Sample 01", "Sample 12"];
    let tops = names.map(|name| top(&stage, name));
    assert!(tops.is_sorted(), "by name: {tops:?}");
    assert!(tops[4] < 1040.0, "the last one is in view: {tops:?}");
    for (theme, name) in [(Theme::Dark, "addons-many"), (Theme::Light, "addons-many-light")] {
        shot(&mut stage, theme, name);
    }
    click(&mut stage, "Details of Backspin Cloud");
    assert!(shows(&stage, "cloud.backspin-clips.com"), "each server by its name");
    assert!(!shows(&stage, "*."), "a host and what is under it are one entry");
    stage.harness.set_size(egui::vec2(1280.0, 800.0));
    for (theme, name) in [(Theme::Dark, "addons-details"), (Theme::Light, "addons-details-light")] {
        shot(&mut stage, theme, name);
    }
}

pub(super) fn shot(stage: &mut Stage, theme: Theme, name: &str) {
    ui_theme::theme::activate(&stage.harness.ctx, theme);
    stage.settle();
    if let Some(path) = shots::save(&stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}

/// The PC went down while a package took its place: only the host ends that.
#[test]
fn an_installation_that_did_not_end_starts_the_host() {
    let world = World::new("addons-unfinished");
    let paths = world.scratch.paths();
    let starts = || HostParts::in_folder(&paths, world.scratch.root.join("program")).starts;
    assert!(!starts(), "no add-on is on");
    let arriving = Arriving::new(&paths).unwrap();
    assert!(starts());
    drop(arriving);
    assert!(!starts());
}

/// "Uninstall" asks first and says what plays no more; a no changes nothing. A yes takes the add-on
/// off the page and the sidebar, switches it off and deletes its package, and the clip that is only
/// there stays in the library.
#[test]
fn uninstall_asks_first_and_takes_the_add_on_off_this_pc() {
    let world = World::new("addons-uninstall");
    let entry = with_copy(&world);
    std::fs::remove_file(&entry.video_path).unwrap();
    let folder = world.scratch.root.join("program").join(packages::SHIPPED_FOLDER).join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(packages::PACKAGE_FILE), "{}").unwrap();
    let mut cloud = private_cloud(true);
    folder.to_str().unwrap().clone_into(&mut cloud.folder);
    let host = FakeHost::new(vec![cloud]).with_view(&format!("{ID}/settings"), words("Bucket"));
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.until("the clip read", |app| app.library.entry(ClipId::from_u128(2)).is_some());
    stage.settle();
    let page = its_page(&mut stage);
    stage.open(page);
    stage.open(Page::Addons);
    click(&mut stage, DETAILS);
    let ask = |stage: &mut Stage, answer: &str| {
        click(stage, "Uninstall");
        assert!(shows(stage, "Uninstall Private Cloud?"));
        assert!(shows(stage, "1 clip is only there."), "what plays no more");
        shot(stage, Theme::Dark, "addons-uninstall");
        // The dialog's button is the last one of its name.
        let buttons = stage.harness.get_all_by_role_and_label(Role::Button, answer);
        buttons.last().unwrap().click();
        stage.settle();
    };
    ask(&mut stage, "Cancel");
    assert!(stage.harness.query_by_role_and_label(Role::Switch, NAME).is_some());
    assert!(folder.is_dir());

    ask(&mut stage, "Uninstall");
    assert!(stage.harness.query_by_role_and_label(Role::Switch, NAME).is_none(), "off the page");
    assert!(stage.harness.query_by_role_and_label(Role::Button, PAGE).is_none(), "and the sidebar");
    assert!(host.take_told().contains(&ToHost::Remove { addon: ID.to_owned() }));
    assert!(!folder.exists(), "the package is deleted");
    let toast = stage.harness.state().toasts.standing().last().map(|toast| toast.text().to_owned());
    assert_eq!(toast.as_deref(), Some("Private Cloud is uninstalled."));
    assert!(stage.harness.state().library.entry(ClipId::from_u128(2)).is_some(), "the clip stays");
    stage.harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    stage.settle();
    // The gear led to Recording first.
    let before = Page::Settings(Section::Recording);
    assert_eq!(stage.page(), before, "its page left the history");
}

/// A package Windows does not let go of stays on the page, and the toast says why.
#[test]
fn an_add_on_that_was_not_uninstalled_stays_and_says_why() {
    let mut cloud = private_cloud(false);
    cloud.folder = r"C:\nowhere\addons2\s3-storage".to_owned();
    let mut stage = started("addons-uninstall-fails", &FakeHost::new(vec![cloud]));
    click(&mut stage, DETAILS);
    click(&mut stage, "Uninstall");
    let buttons = stage.harness.get_all_by_role_and_label(Role::Button, "Uninstall");
    buttons.last().unwrap().click();
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::Switch, NAME).is_some());
    let toast = stage.harness.state().toasts.standing().last().map(|toast| toast.text().to_owned());
    let said = toast.expect("a toast");
    assert!(said.starts_with("Private Cloud was not uninstalled: "), "{said}");
}

#[test]
fn open_asks_the_add_on_for_its_page_and_start_again_dials_a_stopped_one() {
    let host = both();
    let mut stage = started("addons-page", &host);
    switch(&mut stage);
    click(&mut stage, DETAILS);
    host.take_told();
    click(&mut stage, "Open");
    let is_asked = |told: &ToHost| {
        matches!(told, ToHost::Show { addon, contribution, .. }
            if addon == ID && contribution == "settings")
    };
    assert!(host.take_told().iter().any(is_asked), "the view is asked for");
    let page = its_page(&mut stage);
    assert_eq!(stage.page(), page);
    assert!(shows(&stage, "Your bucket"), "and shows");
    stage.open(Page::Addons);
    assert!(!shows(&stage, "Your bucket"), "leaving the page closes its view");

    host.stop(ID, "unreachable");
    stage.settle();
    assert!(shows(&stage, "It stopped: unreachable"));
    click(&mut stage, "Start again");
    let again = ToHost::Reload { addon: ID.to_owned() };
    assert!(host.take_told().contains(&again), "a new start");
}

/// Regression: the page kept the last view of an add-on that ended, and nothing in it answered.
#[test]
fn a_page_whose_add_on_ends_says_so_and_starts_it_again() {
    let host = both();
    let mut stage = started("addons-page-ends", &host);
    switch(&mut stage);
    let page = its_page(&mut stage);
    stage.open(page);
    assert!(shows(&stage, "Your bucket"));
    host.stop(ID, "unreachable");
    stage.settle();
    assert!(!shows(&stage, "Your bucket"));
    host.take_told();
    click(&mut stage, "Start again");
    let again = ToHost::Reload { addon: ID.to_owned() };
    assert!(host.take_told().contains(&again), "a new start");
}

/// The page of an add-on that has not answered yet says so and asks for no frame; its answer shows
/// the view. That an answer wakes the window is the line's (`host::line::pipe`).
#[test]
fn a_page_waiting_for_its_add_on_rests_until_the_answer_wakes_it() {
    let host = FakeHost::new(vec![private_cloud(true)]);
    let mut stage = started("addons-starting", &host);
    host.take_told();
    let page = its_page(&mut stage);
    stage.open(page);
    let output = &stage.harness.output().viewport_output[&egui::ViewportId::ROOT];
    assert_eq!(output.repaint_delay, std::time::Duration::MAX, "the page rests while it waits");
    let view = host.take_told().into_iter().find_map(|told| match told {
        ToHost::Show { view, contribution, .. } if contribution == "settings" => Some(view),
        _ => None,
    });
    let content = backspin_contract::place::Content::View(words("Your bucket"));
    let content = backspin_contract::Blob(backspin_contract::encode(&content));
    let view = view.expect("the view is asked for");
    host.say(FromHost::Shown { view, revision: 1, content });
    stage.settle();
    assert!(shows(&stage, "Your bucket"));
}
