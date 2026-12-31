//! The storages where the user meets them outside their own pages, against storages in
//! memory and a host the test plays. On Settings, Storage: "Where clips go" lists what is installed
//! and never says "add-on"; a pick switches the place on, opens its page and holds after a restart;
//! a place that was on goes off unless clips are only there, and then the toast says why it stays;
//! two places on, one that ended, one that is not installed any more, one that cannot run and none
//! installed at all each read true. In the quick settings: the used space, the full storage, no row without a space, a row's click, and
//! rows that stand still when a status arrives. With `BSP_SHOTS` set, both surfaces in both
//! palettes at a small and a normal window.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use backspin_contract::link::{AddonState, Condition, ToHost};
use bsp_ipc::storage::message::status::{Activity, Space, Status};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::settings::Theme;
use bsp_model::stats::RecorderState;
use bsp_store::packages::Missing;
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::{Clip, NOW_MS, Stage, World, organised};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::{Deliver, Dial, LinkState, Wire};
use crate::app::addons::{Standing, Storage};
use crate::app::frame::QUICK_SETTINGS;
use crate::app::host::fake::{self as host, FakeHost};
use crate::app::nav::{Page, Section};
use crate::app::parts::AddonParts;
use crate::app::quick::popover::{ALL_SETTINGS, REPLAY_BUFFER};
use crate::app::quick::space::FULL;

const S3: &str = "cloud-s3";
const SHARE: &str = "share";
/// A storage with a limit, as the contract allows one (`bsp_ipc::storage::message::status::Space`).
const CLOUD: &str = "backspin-cloud";
const S3_NAME: &str = "Private Cloud";
const SHARE_NAME: &str = "Network share (NAS)";
const CLOUD_NAME: &str = "Backspin Cloud";
const ROW: &str = "Copies off this PC";
const CARD: &str = "Where clips go";
const ONLY_HERE: &str = "Only on this PC";
const USED: &str = "120\u{a0}GB of 250\u{a0}GB";
const GB: u64 = 1_000_000_000;

/// The package of the storage clips know as `id`, and its name.
fn package(id: &str) -> (&'static str, &'static str) {
    match id {
        SHARE => ("network-share", SHARE_NAME),
        CLOUD => ("backspin-cloud", CLOUD_NAME),
        _ => ("s3-storage", S3_NAME),
    }
}

fn missing(id: &&str) -> Missing {
    Missing { id: package(id).0.to_owned(), is_damaged: false }
}

/// Storages in memory, each behind a dial of its own, and the host that has their add-ons.
struct Installed {
    dials: Vec<(&'static str, Arc<FakeDial>)>,
    host: FakeHost,
    /// The storages that are on and not installed any more.
    missing: Vec<&'static str>,
}

/// What reaches them.
struct Dials(Vec<(&'static str, Arc<FakeDial>)>);

impl Installed {
    /// These storages, those `on` switched on.
    fn new(ids: &[&'static str], on: &[&str]) -> Self {
        let dial = |id: &'static str| {
            FakeDial::new(Arc::new(move |message: &ToStorage| match message {
                ToStorage::Hello { .. } => fake::hello(id),
                _ => Vec::new(),
            }))
        };
        let state = |id: &&str| {
            let (package, name) = package(id);
            let mut own = match *id {
                SHARE => fake::share(package),
                _ => fake::addon(package, name, (name, "cloud")),
            };
            own.is_on = on.contains(id);
            own
        };
        Self {
            dials: ids.iter().map(|id| (*id, dial(id))).collect(),
            host: FakeHost::new(ids.iter().map(state).collect()),
            missing: Vec::new(),
        }
    }

    fn of(&self, id: &str) -> &FakeDial {
        &self.dials.iter().find(|(held, _)| *held == id).expect("an installed storage").1
    }

    /// The app on `world` with these storages, once every one that is on is ready.
    fn start(&self, world: World) -> Stage {
        // The host starts with the app, as the user's does.
        let states = self.host.addons();
        let on_disk = |own: &AddonState| {
            let standing = if own.is_on { Standing::On } else { Standing::Off };
            Storage::of(&own.package, standing)
        };
        let mut parts = world.parts();
        parts.addons = AddonParts {
            storages: states.iter().filter_map(on_disk).collect(),
            missing: self.missing.iter().map(missing).collect(),
            dial: Arc::new(Dials(self.dials.clone())),
        };
        let now = bsp_model::time::WallTime::from_unix_millis(NOW_MS);
        parts.host = organised::beside(self.host.parts(), world.scratch.paths(), now);
        let mut stage = world.start_with(parts);
        for (_, dial) in &self.dials {
            dial.set_wake(stage.wakes.wake());
        }
        for id in self.on() {
            until_ready(&mut stage, &id);
        }
        stage.settle();
        stage
    }

    /// The storages that are still on, though they are not installed any more.
    fn still_on(&self) -> Vec<&'static str> {
        let told = self.host.take_told();
        let is_off = |id: &str| {
            let is_it = |own: &ToHost| matches!(own, ToHost::Switch { addon, is_on: false } if addon == package(id).0);
            told.iter().any(is_it)
        };
        self.missing.iter().copied().filter(|id| !is_off(id)).collect()
    }

    /// The storages the user has on, by the names clips know.
    fn on(&self) -> Vec<String> {
        let on = self.host.addons().into_iter().filter(|own| own.is_on);
        let mut on: Vec<String> = on.filter_map(|own| own.storage).collect();
        on.sort_unstable();
        on
    }
}

impl Dial for Dials {
    fn dial(&self, storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        let own = self.0.iter().find(|(id, _)| *id == storage.id.as_str());
        own.expect("an installed storage").1.dial(storage, deliver)
    }
}

fn until_ready(stage: &mut Stage, id: &str) {
    stage.until("the add-on to be ready", |app| {
        app.addons.link(id).is_some_and(|link| link.state() == LinkState::Ready)
    });
}

/// A world with the recorder up and no game.
fn world(name: &str) -> World {
    let world = World::new(name);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    world
}

/// Clip `n` with a copy at the add-on `id`, its video gone from this PC when it is `only_there`.
fn copied(world: &World, n: u128, id: &str, only_there: bool) {
    let entry = Clip::new(n).write(&world.scratch.paths());
    let copy = ClipCopy {
        addon: AddonId::new(id).unwrap(),
        label: "Network share \u{b7} nas".to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    };
    bsp_store::library::update_sidecar(&world.library(), &entry, |sidecar| {
        sidecar.copies.push(copy);
    })
    .unwrap();
    if only_there {
        std::fs::remove_file(&entry.video_path).unwrap();
    }
}

/// The status of an add-on with nothing to do and `space`.
fn resting(space: Option<Space>) -> Status {
    Status { activity: Activity::Waiting, space, ..Status::default() }
}

fn space(used: u64, full: bool) -> Space {
    Space { used: used * GB, limit: 250 * GB, full }
}

/// The add-on `id` pushes `status`; the app holds it afterwards.
fn push(stage: &mut Stage, installed: &Installed, id: &str, status: &Status) {
    installed.of(id).push(FromStorage::Status(status.clone()));
    stage.until("the status", |app| app.addons.status(id).as_ref() == Some(status));
    stage.settle();
}

fn shown(stage: &Stage) -> String {
    let row = stage.harness.get_by_role_and_label(Role::ComboBox, ROW);
    row.accesskit_node().value().unwrap_or_default()
}

fn says(stage: &Stage, words: &str) -> bool {
    stage.harness.query_by_role_and_label(Role::Label, words).is_some()
}

fn open_list(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::ComboBox, ROW).click();
    stage.settle();
}

fn pick(stage: &mut Stage, place: &str) {
    open_list(stage);
    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, place).click();
    stage.settle();
}

fn press(stage: &mut Stage, button: &str) {
    stage.harness.get_by_role_and_label(Role::Button, button).click();
    stage.settle();
}

/// Whether the page of the storage `id` is open.
fn is_on_page_of(stage: &Stage, id: &str) -> bool {
    let Page::OwnSettings(slot) = stage.page() else { return false };
    stage.harness.state().host.name_of(slot).0 == package(id).0
}

fn toasts(stage: &Stage) -> Vec<String> {
    stage.harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect()
}

#[test]
fn a_pick_switches_the_place_on_opens_its_page_and_holds_after_a_restart() {
    let installed = Installed::new(&[S3, SHARE, CLOUD], &[]);
    let mut stage = installed.start(world("places-pick"));
    stage.open(Page::Settings(Section::Storage));
    assert!(says(&stage, CARD));
    assert_eq!(shown(&stage), ONLY_HERE);
    assert!(!installed.host.is_up(), "nothing is on, so no host runs for the list");
    open_list(&mut stage);
    let entries = stage.harness.query_all_by_role(Role::MenuItemCheckBox);
    let entries: Vec<String> = entries.filter_map(|entry| entry.accesskit_node().label()).collect();
    assert_eq!(entries, [ONLY_HERE, CLOUD_NAME, SHARE_NAME, S3_NAME], "what is installed");
    assert!(stage.harness.query_by_label_contains("add-on").is_none(), "the user reads of places");

    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, CLOUD_NAME).click();
    until_ready(&mut stage, CLOUD);
    stage.settle();
    assert!(is_on_page_of(&stage, CLOUD), "its page: {:?}", stage.page());
    let told = installed.host.take_told();
    let shows = |own: &ToHost| matches!(own, ToHost::Show { addon, .. } if addon == CLOUD);
    assert!(told.iter().any(shows), "its page is asked for");
    assert_eq!(installed.on(), [CLOUD]);

    let mut stage = installed.start(stage.into_world());
    stage.open(Page::Settings(Section::Storage));
    assert_eq!(shown(&stage), CLOUD_NAME, "after a restart");
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    assert!(says(&stage, &format!("Up to date. {USED} used.")));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(250, true))));
    assert!(says(&stage, "Your storage is full. New clips stay on this PC."));
    let game = Status { waits_for: Some("A game is running.".to_owned()), ..resting(None) };
    push(&mut stage, &installed, CLOUD, &game);
    assert!(says(&stage, "A game is running."));
    press(&mut stage, "Open Backspin Cloud");
    assert!(is_on_page_of(&stage, CLOUD));
}

#[test]
fn another_pick_switches_a_place_off_whose_clips_are_all_here() {
    let world = world("places-switch");
    copied(&world, 1, SHARE, false);
    let installed = Installed::new(&[SHARE, CLOUD], &[SHARE]);
    let mut stage = installed.start(world);
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, CLOUD_NAME);
    assert_eq!(installed.on(), [CLOUD]);
    assert_eq!(toasts(&stage), Vec::<String>::new());
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(installed.on(), Vec::<String>::new());
    assert_eq!(
        (stage.page(), shown(&stage)),
        (Page::Settings(Section::Storage), ONLY_HERE.to_owned())
    );
}

/// No pick makes a clip unplayable: the place that alone holds a clip stays on, beside the picked
/// one and when the user wants the clips on this PC only.
#[test]
fn a_place_that_alone_holds_a_clip_stays_on_and_says_why() {
    let world = world("places-only-there");
    copied(&world, 1, SHARE, true);
    copied(&world, 2, SHARE, false);
    let installed = Installed::new(&[SHARE, CLOUD], &[SHARE]);
    let mut stage = installed.start(world);
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, CLOUD_NAME);
    let why = "Network share (NAS) stays on and still gets clips: 1 clip is only there and would \
               not play without it.";
    // Before the waits: their frames move the clock, and the toast goes with time.
    assert_eq!(toasts(&stage), [why]);
    until_ready(&mut stage, CLOUD);
    assert_eq!(installed.on(), [CLOUD, SHARE], "both are on");

    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    push(&mut stage, &installed, SHARE, &resting(None));
    stage.open(Page::Settings(Section::Storage));
    assert_eq!(shown(&stage), "2 places");
    assert!(says(&stage, "Backspin Cloud and Network share (NAS)"), "the row names both");
    assert!(says(&stage, &format!("Backspin Cloud: Up to date. {USED} used.")));
    assert!(says(&stage, "Network share (NAS): Up to date."));
    stage.audit("storage with two places");

    pick(&mut stage, ONLY_HERE);
    assert_eq!(installed.on(), [SHARE], "only the one no clip needs went off");
    assert_eq!(shown(&stage), SHARE_NAME);
    assert_eq!(toasts(&stage), [why]);
}

#[test]
fn a_place_that_ended_says_so_and_starts_again() {
    let installed = Installed::new(&[CLOUD], &[CLOUD]);
    let mut stage = installed.start(world("places-ended"));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    stage.open(Page::Settings(Section::Storage));
    let up_to_date = format!("Up to date. {USED} used.");
    assert!(says(&stage, &up_to_date));
    installed.of(CLOUD).kill();
    stage.until("the storage to end", |app| {
        app.addons.link(CLOUD).is_some_and(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    stage.settle();
    assert!(says(&stage, "It stopped. New clips stay on this PC."));
    assert!(!says(&stage, &up_to_date), "the last status is no news");
    let dials = installed.of(CLOUD).dials.load(Ordering::SeqCst);
    press(&mut stage, "Start again Backspin Cloud");
    until_ready(&mut stage, CLOUD);
    assert_eq!(installed.of(CLOUD).dials.load(Ordering::SeqCst), dials + 1);
    let told = installed.host.take_told();
    let reloads = |own: &ToHost| matches!(own, ToHost::Reload { addon } if addon == CLOUD);
    assert!(told.iter().any(reloads), "its add-on starts again too");
}

/// A place whose add-on cannot run any more has its line while a clip is only there, and goes off
/// with the next pick once every clip is on this PC.
#[test]
fn a_place_that_cannot_run_says_so() {
    let gone = "Network share (NAS) can't run with this version of Backspin, so no clips go there.";
    for (only_there, left) in [(true, &[SHARE][..]), (false, &[])] {
        let world = world("places-broken");
        copied(&world, 1, SHARE, only_there);
        let mut share = host::storage(package(SHARE).0, SHARE_NAME, true);
        share.condition = Condition::Cannot("It needs a newer Backspin".to_owned());
        let cloud = host::storage(package(CLOUD).0, CLOUD_NAME, false);
        let mut installed = Installed::new(&[CLOUD], &[]);
        installed.host = FakeHost::new(vec![cloud, share]);
        let mut parts = world.parts();
        parts.host = installed.host.parts();
        let mut stage = world.start_with(parts);
        stage.settle();
        stage.open(Page::Settings(Section::Storage));
        assert_eq!(shown(&stage), ONLY_HERE);
        assert!(says(&stage, gone));
        pick(&mut stage, ONLY_HERE);
        assert_eq!(installed.on(), left);
        assert_eq!(says(&stage, gone), only_there);
        assert_eq!(toasts(&stage), [""; 0]);
    }
}

/// One that is off and cannot run is no place to pick.
#[test]
fn a_place_that_is_off_and_cannot_run_is_not_offered() {
    let mut share = host::storage(package(SHARE).0, SHARE_NAME, false);
    share.condition = Condition::Cannot("It needs a newer Backspin".to_owned());
    let mut installed = Installed::new(&[CLOUD], &[CLOUD]);
    let cloud = host::storage(package(CLOUD).0, CLOUD_NAME, true);
    installed.host = FakeHost::new(vec![cloud, share]);
    let mut stage = installed.start(world("places-cannot"));
    stage.open(Page::Settings(Section::Storage));
    open_list(&mut stage);
    let offered = stage.harness.get_all_by_role(Role::MenuItemCheckBox);
    let offered: Vec<_> = offered.filter_map(|own| own.accesskit_node().label()).collect();
    assert_eq!(offered, [ONLY_HERE, CLOUD_NAME]);
}

/// A place that is on in the settings but not installed any more has its line while another place
/// can be picked; with nothing to pick there is no card.
#[test]
fn a_place_that_is_not_installed_any_more_says_so_and_without_any_there_is_no_card() {
    let world = world("places-missing");
    copied(&world, 1, SHARE, true);
    let installed = Installed { missing: vec![SHARE], ..Installed::new(&[CLOUD], &[]) };
    let mut stage = installed.start(world);
    stage.open(Page::Settings(Section::Storage));
    assert_eq!(shown(&stage), ONLY_HERE);
    let gone = "Network share \u{b7} nas isn't installed any more, so no clips go there. The \
                Backspin setup installs it again.";
    assert!(says(&stage, gone));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(installed.still_on(), [SHARE], "a clip is only there");
    assert!(says(&stage, gone));

    let installed = Installed { missing: vec![SHARE], ..Installed::new(&[], &[]) };
    let mut stage = installed.start(stage.into_world());
    stage.open(Page::Settings(Section::Storage));
    assert!(says(&stage, "Clean up") && !says(&stage, CARD) && !says(&stage, ROW));
}

/// A pick switches a missing place off when every clip is on this PC, so its line can go.
#[test]
fn a_pick_switches_off_a_missing_place_that_no_clip_needs() {
    let world = world("places-missing-off");
    copied(&world, 1, SHARE, false);
    let installed = Installed { missing: vec![SHARE], ..Installed::new(&[CLOUD], &[]) };
    let mut stage = installed.start(world);
    stage.open(Page::Settings(Section::Storage));
    let gone = "Network share \u{b7} nas isn't installed any more, so no clips go there. The \
                Backspin setup installs it again.";
    assert!(says(&stage, gone));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(installed.still_on(), [""; 0]);
    assert!(!says(&stage, gone));
    assert_eq!(toasts(&stage), [""; 0]);
}

fn open_quick(stage: &mut Stage) {
    press(stage, QUICK_SETTINGS.get());
    assert!(quick_is_open(stage), "the quick settings are open");
}

fn quick_is_open(stage: &Stage) -> bool {
    stage.harness.query_by_role_and_label(Role::Switch, REPLAY_BUFFER.get()).is_some()
}

/// What the storage row of the quick settings says, if it is there.
fn quick_row(stage: &Stage) -> Option<String> {
    let row = stage.harness.query_by_role_and_label(Role::Button, CLOUD_NAME)?;
    row.accesskit_node().value()
}

#[test]
fn the_quick_settings_say_how_much_space_is_used_and_open_its_page() {
    let installed = Installed::new(&[SHARE, CLOUD], &[SHARE, CLOUD]);
    let mut stage = installed.start(world("places-quick"));
    push(&mut stage, &installed, SHARE, &resting(None));
    open_quick(&mut stage);
    assert_eq!(quick_row(&stage), None, "no space, no row");
    let link = |stage: &Stage| -> Rect {
        stage.harness.get_by_role_and_label(Role::Button, ALL_SETTINGS.get()).rect()
    };
    let before = link(&stage);
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    assert_eq!((link(&stage), quick_row(&stage)), (before, None), "a status moves no row");
    press(&mut stage, QUICK_SETTINGS.get());

    open_quick(&mut stage);
    assert_eq!(quick_row(&stage).as_deref(), Some(USED));
    let share = stage.harness.query_by_role_and_label(Role::Button, SHARE_NAME);
    assert!(share.is_none(), "a storage without a limit has no row");
    let before = link(&stage);
    push(&mut stage, &installed, CLOUD, &resting(Some(space(250, true))));
    assert_eq!(quick_row(&stage).as_deref(), Some(FULL.get()));
    push(&mut stage, &installed, CLOUD, &resting(None));
    assert_eq!(quick_row(&stage).as_deref(), Some("Not known now"), "never the last figures");
    assert_eq!(link(&stage), before, "the rows stand still");
    press(&mut stage, CLOUD_NAME);
    assert!(is_on_page_of(&stage, CLOUD), "its page");
    assert!(!quick_is_open(&stage));
}

const LOOKS: [(Theme, &str); 2] = [(Theme::Dark, "dark"), (Theme::Light, "light")];
const SMALLEST: Vec2 = vec2(720.0, 480.0);
/// As low as the smallest window and wide enough for the button of the quick settings, which a
/// narrower head leaves out (`frame`).
const LOW: Vec2 = vec2(1000.0, 480.0);
const NORMAL: Vec2 = vec2(1440.0, 900.0);

/// Shoots the screen in both palettes, at the window `small` and a normal one, as
/// `<name>-<look>-<window>`; `bring` puts what the shot is about on the screen.
fn shoot(stage: &mut Stage, (name, small): (&str, Vec2), bring: impl Fn(&mut Stage)) {
    for (size, window) in [(small, "small"), (NORMAL, "normal")] {
        stage.harness.set_size(size);
        for (theme, look) in LOOKS {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            bring(stage);
            shots::save(&stage.harness, &format!("{name}-{look}-{window}")).unwrap();
        }
    }
}

fn bring_row(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::ComboBox, ROW).scroll_to_me();
    stage.settle();
}

/// The two surfaces (`BSP_SHOTS`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_places_shots() {
    if !super::shots_on() {
        return;
    }
    let installed = Installed::new(&[S3, SHARE, CLOUD], &[]);
    let mut stage = installed.start(world("places-shots"));
    stage.open(Page::Settings(Section::Storage));
    shoot(&mut stage, ("storage-closed", SMALLEST), bring_row);
    shoot(&mut stage, ("storage-list", SMALLEST), |stage| {
        if stage.harness.query_all_by_role(Role::MenuItemCheckBox).next().is_some() {
            stage.harness.key_press(egui::Key::Escape);
            stage.settle();
        }
        bring_row(stage);
        open_list(stage);
    });

    let installed = Installed::new(&[S3, SHARE, CLOUD], &[CLOUD]);
    let mut stage = installed.start(world("places-shots-one"));
    stage.open(Page::Settings(Section::Storage));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    shoot(&mut stage, ("storage-running", SMALLEST), |stage| bring_open(stage, CLOUD_NAME));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(250, true))));
    shoot(&mut stage, ("storage-full", SMALLEST), |stage| bring_open(stage, CLOUD_NAME));

    let installed = Installed::new(&[S3, SHARE, CLOUD], &[SHARE, CLOUD]);
    let mut stage = installed.start(world("places-shots-two"));
    stage.open(Page::Settings(Section::Storage));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    push(&mut stage, &installed, SHARE, &resting(None));
    shoot(&mut stage, ("storage-two", SMALLEST), |stage| bring_open(stage, SHARE_NAME));

    let installed = Installed::new(&[S3, SHARE, CLOUD], &[CLOUD]);
    let quick = |name: &str, status: &Status, stage: &mut Stage| {
        push(stage, &installed, CLOUD, status);
        // A new window size closes them.
        shoot(stage, (name, LOW), |stage| {
            if !quick_is_open(stage) {
                open_quick(stage);
            }
        });
        press(stage, QUICK_SETTINGS.get());
    };
    let mut stage = installed.start(world("places-shots-quick"));
    quick("quick-without", &resting(None), &mut stage);
    quick("quick-space", &resting(Some(space(120, false))), &mut stage);
    quick("quick-full", &resting(Some(space(250, true))), &mut stage);
}

/// Scrolls to the last line of the card, the one of `place`.
fn bring_open(stage: &mut Stage, place: &str) {
    let open = format!("Open {place}");
    stage.harness.get_by_role_and_label(Role::Button, &open).scroll_to_me();
    stage.settle();
}
