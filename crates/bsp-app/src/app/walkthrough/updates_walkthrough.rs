//! Newer versions of add-ons on the settings' Add-ons page against the host in memory: nothing is asked
//! for before a click, a row says what changed and what it does to others, a version that wants more
//! waits for a yes, and a file is installed the same way.

use backspin_contract::link::{
    AddonState, Agreed, FromHost, Looks, NewVersion, Step, ToHost, Updates,
};
use backspin_contract::package::{Opening, Opens, Permission, Wish};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedPackage;

use super::{Stage, World};
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;

const CS2: &str = "Counter-Strike 2";
const LOOK: &str = "Look for updates";

fn started(name: &str, addons: Vec<AddonState>) -> (Stage, FakeHost) {
    with_file(name, addons, None)
}

/// The same with a file the user picks.
fn with_file(name: &str, addons: Vec<AddonState>, file: Option<&'static str>) -> (Stage, FakeHost) {
    let host = FakeHost::new(addons);
    let world = World::new(name);
    let mut parts = world.parts();
    parts.host = host.parts();
    parts.pick_package = Box::new(move |_| {
        let (answer, answered) = std::sync::mpsc::channel();
        let picked = file.map_or(PickedPackage::Cancelled, |own| PickedPackage::Chosen(own.into()));
        answer.send(picked).unwrap();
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

/// The host says that this is what there is.
fn says(stage: &mut Stage, host: &FakeHost, looks: Looks, versions: Vec<NewVersion>) {
    host.say(FromHost::Updates(Updates { looks, versions }));
    stage.settle();
}

pub(super) fn newer(addon: &str, name: &str, version: &str, news: &str) -> NewVersion {
    NewVersion {
        addon: addon.to_owned(),
        name: name.to_owned(),
        version: version.to_owned(),
        before: Some("1.2.0".to_owned()),
        bytes: 1_400_000,
        news: news.to_owned(),
        ..NewVersion::default()
    }
}

fn cs2() -> NewVersion {
    newer("cs2", CS2, "1.3.0", "Notices kills again after the game's update of 12 January.")
}

/// What the host was told about versions since the last look.
fn told(host: &FakeHost) -> Vec<ToHost> {
    let mut told = host.take_told();
    told.retain(|own| {
        matches!(
            own,
            ToHost::LookForUpdates
                | ToHost::Update { .. }
                | ToHost::Install { .. }
                | ToHost::GoBack { .. }
        )
    });
    told
}

fn update(addon: &str) -> ToHost {
    ToHost::Update { addon: addon.to_owned() }
}

#[test]
fn nothing_is_asked_for_before_a_click_and_a_version_takes_one_more() {
    let (mut stage, host) = started("updates", fake::addons());
    assert_eq!(told(&host), []);
    click(&mut stage, LOOK);
    assert_eq!(told(&host), [ToHost::LookForUpdates]);
    host.say(FromHost::Updates(Updates { looks: Looks::Looking, versions: Vec::new() }));
    stage.harness.step();
    stage.harness.get_by_role_and_label(Role::Button, "Looking…").click();
    stage.harness.step();
    assert_eq!(told(&host), [], "it looks already");

    let mut later = newer("valorant", "VALORANT", "2.0.0", "Reads the new kill feed.");
    later.cannot = Some("Needs Backspin 0.9.0".to_owned());
    let own = newer("matches", "Matches", "1.2.1", "Shows a match with no clip as well.");
    says(&mut stage, &host, Looks::Done, vec![cs2(), own, later.clone()]);
    assert!(shows(&stage, "Counter-Strike 2, 1.2.0 → 1.3.0, Notices kills again"));
    assert!(shows(&stage, "Needs Backspin 0.9.0"));
    let gone = stage.harness.query_by_role_and_label(Role::Button, "Update: VALORANT");
    assert!(gone.is_none(), "it does not run here");
    stage.audit("new versions of add-ons");

    click(&mut stage, "Update: Counter-Strike 2");
    assert_eq!(told(&host), [update("cs2")]);
    let step = |step| NewVersion { step, ..cs2() };
    let all = |own: NewVersion, other: Step| {
        vec![
            own,
            NewVersion { step: other, ..newer("matches", "Matches", "1.2.1", "") },
            later.clone(),
        ]
    };
    says(&mut stage, &host, Looks::Done, all(step(Step::Loading(40)), Step::Offered));
    assert!(stage.harness.query_by_label("Loading Counter-Strike 2").is_some());
    says(&mut stage, &host, Looks::Done, all(step(Step::Done), Step::Loading(70)));
    assert!(shows(&stage, "Updated"));
    stage.audit("add-ons on their way");

    let why = "Backspin could not reach backspin-clips.com. Check your connection.";
    let failed = Step::Failed(why.to_owned());
    says(&mut stage, &host, Looks::Done, all(step(Step::Done), failed));
    assert!(shows(&stage, why));
    click(&mut stage, "Try again: Matches");
    assert_eq!(told(&host), [update("matches")]);
}

/// The word for nothing new stands in the title bar, so nothing on the page moves for it.
#[test]
fn nothing_new_and_no_list_are_said() {
    let (mut stage, host) = started("updates-none", fake::addons());
    let top = |stage: &Stage| {
        stage
            .harness
            .get_by_role_and_label(Role::Button, "Details of Counter-Strike 2")
            .rect()
            .top()
    };
    let before = top(&stage);
    click(&mut stage, LOOK);
    says(&mut stage, &host, Looks::Done, Vec::new());
    let word = "All add-ons are up to date";
    assert!(shows(&stage, word));
    assert_eq!(top(&stage), before);
    stage.audit("no new version of an add-on");
    // One of ours that is not here is no news.
    let absent = NewVersion { before: None, ..newer("tags", "Tags", "1.0.0", "") };
    says(&mut stage, &host, Looks::Done, vec![absent]);
    assert!(shows(&stage, word) && !shows(&stage, "Tags"));

    let why = "Backspin could not reach backspin-clips.com. Check your connection.";
    says(&mut stage, &host, Looks::Failed(why.to_owned()), Vec::new());
    assert!(shows(&stage, why) && !shows(&stage, word));
    stage.audit("no list of the versions of add-ons");
    told(&host);
    click(&mut stage, LOOK);
    assert_eq!(told(&host), [ToHost::LookForUpdates], "the same button tries it again");

    says(&mut stage, &host, Looks::Done, Vec::new());
    assert!(shows(&stage, word));
    stage.open(Page::Library);
    stage.open(Page::Addons);
    assert!(!shows(&stage, word), "it was the answer to a click");
}

/// Match Notes was made for the first League of Legends and works.
#[test]
fn a_version_that_would_stop_another_add_on_says_so_and_is_left_out_of_all() {
    let mut addons = fake::addons();
    addons.push(fake::notes());
    let (mut stage, host) = started("updates-stops", addons);
    let league =
        newer("league", "League of Legends", "2.0.0", "Every match has a page of its own.");
    let own = newer("matches", "Matches", "1.2.1", "Shows a match with no clip as well.");
    says(&mut stage, &host, Looks::Done, vec![cs2(), league, own]);
    let words = "Match Notes does not work with 2.0.0 and would rest then. \"Update all\" leaves";
    assert!(shows(&stage, words));
    stage.audit("a new version that would stop another add-on");
    let all = stage.harness.get_by_role_and_label(Role::Button, "Update all").rect();
    let one = stage.harness.get_by_role_and_label(Role::Button, "Update: Matches").rect();
    assert_eq!(all.right(), one.right());
    click(&mut stage, "Update all");
    assert_eq!(told(&host), [update("cs2"), update("matches")]);
    click(&mut stage, "Update: League of Legends");
    assert_eq!(told(&host), [update("league")], "the user may");
}

#[test]
fn whom_a_new_version_needs_newer_comes_along_and_one_nobody_has_is_said() {
    let (mut stage, host) = started("updates-along", fake::addons());
    let needs = |from: &str| {
        let mut notes = fake::notes().package.setup.needs_addons;
        notes[0].from = from.to_owned();
        notes[0].name = "League of Legends".to_owned();
        notes
    };
    let own = NewVersion { needs: needs("1.4"), ..cs2() };
    let league = newer("league", "League of Legends", "1.4.0", "");
    says(&mut stage, &host, Looks::Done, vec![own.clone(), league.clone()]);
    click(&mut stage, "Update: Counter-Strike 2");
    assert_eq!(told(&host), [update("league"), update("cs2")]);
    let own = NewVersion { needs: needs("1.5"), ..own };
    says(&mut stage, &host, Looks::Done, vec![own, league]);
    assert!(shows(
        &stage,
        "It would rest: it needs League of Legends 1.5, which is not there yet."
    ));
}

/// What it wants stands there in words before anything changes.
#[test]
fn a_version_that_wants_more_waits_for_a_yes() {
    let (mut stage, host) = started("updates-asks", fake::addons());
    let wish =
        |permission: Permission, reason: &str| Wish { permission, reason: reason.to_owned() };
    let wishes = vec![
        wish(Permission::Internet("stats.example".to_owned()), "to show the ranks of a match"),
        wish(Permission::ChangeClips, "to name a clip by its round"),
    ];
    let what = Opens::Host("replays.example".to_owned());
    let opens = vec![Opening { game: "cs2".to_owned(), what }];
    let asks = || FromHost::WantsMore {
        path: r"C:\new\cs2-1.3.0.bspaddon".to_owned(),
        addon: "cs2".to_owned(),
        name: CS2.to_owned(),
        version: "1.3.0".to_owned(),
        sum: "5e0f".to_owned(),
        wishes: wishes.clone(),
        opens: opens.clone(),
    };
    says(&mut stage, &host, Looks::Done, vec![cs2()]);
    host.say(asks());
    stage.settle();
    assert!(shows(&stage, "Update Counter-Strike 2 to 1.3.0?"));
    assert!(shows(&stage, "It wants to do more than version 1.2.0:"));
    for line in ["stats.example", "To name a clip by its round.", "replays.example"] {
        assert!(shows(&stage, line), "{line}");
    }
    stage.audit("the question of a new version");
    told(&host);
    click(&mut stage, "Cancel");
    assert_eq!(told(&host), []);
    assert!(!shows(&stage, "Update Counter-Strike 2 to"));

    host.say(asks());
    stage.settle();
    click(&mut stage, "Update");
    let permissions = wishes.into_iter().map(|own| own.permission).collect();
    let (addon, version, sum) = ("cs2".to_owned(), "1.3.0".to_owned(), "5e0f".to_owned());
    let agreed = Some(Agreed { addon, version, sum, permissions, opens });
    let path = r"C:\new\cs2-1.3.0.bspaddon".to_owned();
    assert_eq!(told(&host), [ToHost::Install { path, agreed }]);
}

#[test]
fn an_add_on_comes_from_a_file_and_says_when_it_is_there() {
    let file = r"C:\Downloads\notes\addon.json";
    let (mut stage, host) = with_file("updates-file", fake::addons(), Some(file));
    click(&mut stage, "Install from a file");
    assert_eq!(told(&host), [ToHost::Install { path: file.to_owned(), agreed: None }]);
    let notes = AddonState { is_on: false, is_ours: false, stamp: 7, ..fake::notes() };
    let mut all = fake::addons();
    all.push(notes);
    host.say(FromHost::Addons(all));
    stage.settle();
    assert!(shows(&stage, "Match Notes 1.2.0 is installed."));

    click(&mut stage, "Install from a file");
    let text = "This is no add-on: pick a file that ends in .bspaddon, or the folder of an add-on";
    let (addon, detail) = (String::new(), String::new());
    host.say(FromHost::Failed { addon, what: "install".into(), text: text.into(), detail });
    stage.settle();
    assert!(stage.harness.query_by_label(text).is_some(), "with nobody's name before it");
}

/// Match Notes needs League of Legends, which the setup left out.
#[test]
fn whom_an_add_on_needs_can_be_loaded_from_its_row() {
    let mut addons = fake::addons();
    addons.retain(|own| own.package.id != "league");
    addons.push(fake::notes());
    let (mut stage, host) = started("updates-missing", addons);
    let buttons =
        |stage: &Stage| stage.harness.query_all_by_role_and_label(Role::Button, LOOK).count();
    assert_eq!(buttons(&stage), 2, "in the head, and at the row that rests");
    let league = NewVersion { before: None, ..newer("league", "League of Legends", "1.4.0", "") };
    says(&mut stage, &host, Looks::Done, vec![league]);
    assert_eq!(buttons(&stage), 1);
    stage.audit("an add-on that rests for one that can be installed");
    told(&host);
    click(&mut stage, "Install: League of Legends");
    assert_eq!(told(&host), [update("league")]);
    // Nobody but its author has it.
    says(&mut stage, &host, Looks::Done, Vec::new());
    assert!(stage.harness.query_by_label("Install: League of Legends").is_none());
}

#[test]
fn an_update_goes_back_to_the_version_that_came_with_backspin() {
    let mut addons = fake::addons();
    for own in addons.iter_mut().filter(|own| own.package.id == "cs2") {
        own.came_with = Some("1.1.0".to_owned());
        own.package.setup.games =
            vec![r#"{"id":"cs2","poll":{"port":2999},"report":{"hosts":["a.example"]}}"#.into()];
    }
    let (mut stage, host) = started("updates-back", addons);
    click(&mut stage, "Details of Counter-Strike 2");
    assert!(shows(&stage, "Port 2999 on this PC"), "what Backspin opens for the game");
    stage.audit("the way back from an update");
    click(&mut stage, "Back to 1.1.0");
    assert_eq!(told(&host), [ToHost::GoBack { addon: "cs2".to_owned() }]);
}
