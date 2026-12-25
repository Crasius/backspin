//! The storage add-ons where the user meets them outside their own pages, against add-ons in
//! memory. On Settings, Storage: "Where clips go" lists what is installed and never says "add-on";
//! a pick switches the place on, opens its page and holds after a restart; a place that was on goes
//! off unless clips are only there, and then the toast says why it stays; two places on, one that
//! ended, one that is not installed any more and none installed at all each read true. In the quick
//! settings: the used space, the full storage, no row without a space, a row's click, and rows that
//! stand still when a status arrives. With `BSP_SHOTS` set, both surfaces in both palettes at a
//! small and a normal window.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::status::{Activity, Space, Status};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::settings::{Settings, Theme};
use bsp_model::stats::RecorderState;
use bsp_store::addons::Discovered;
use bsp_store::settings_file;
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::{Clip, Stage, World};
use crate::app::addons::fake::FakeDial;
use crate::app::addons::fake_sheet;
use crate::app::addons::link::{Addon, Deliver, Dial, LinkState, Wire};
use crate::app::frame::QUICK_SETTINGS;
use crate::app::nav::{Page, Section};
use crate::app::parts::AddonParts;
use crate::app::quick::popover::{ALL_SETTINGS, REPLAY_BUFFER};
use crate::app::quick::space::FULL;

const S3: &str = "cloud-s3";
const SHARE: &str = "share";
/// A storage with a limit, as the contract allows one (`bsp_addon::message::status::Space`).
const CLOUD: &str = "backspin-cloud";
const S3_NAME: &str = "Cloud storage (S3)";
const SHARE_NAME: &str = "Network share (NAS)";
const CLOUD_NAME: &str = "Backspin Cloud";
const ROW: &str = "Copies off this PC";
const CARD: &str = "Where clips go";
const ONLY_HERE: &str = "Only on this PC";
const USED: &str = "120\u{a0}GB of 250\u{a0}GB";
const GB: u64 = 1_000_000_000;

/// The shipped manifest of `id`.
fn manifest(id: &str) -> Manifest {
    serde_json::from_str(match id {
        SHARE => include_str!("../../../../addon-share/addon.json"),
        CLOUD => include_str!("../../../../addon-backspin-cloud/addon.json"),
        _ => include_str!("../../../../addon-cloud-s3/addon.json"),
    })
    .unwrap()
}

/// Add-ons in memory, each behind a dial of its own.
struct Installed(Vec<(&'static str, Arc<FakeDial>)>);

impl Installed {
    fn new(ids: &[&'static str]) -> Arc<Self> {
        let dial = |id: &'static str| {
            FakeDial::new(Arc::new(move |message: &ToAddon| match message {
                ToAddon::Hello { .. } => vec![FromAddon::Welcome {
                    contract: bsp_addon::CONTRACT,
                    manifest: Box::new(manifest(id)),
                }],
                // The stand-in view on the real section, so the page answers and rests.
                ToAddon::OpenView { open, section, .. } => {
                    fake_sheet::serve(section.clone(), fake_sheet::Heard::default());
                    vec![FromAddon::ViewOpened { open: *open }]
                }
                _ => Vec::new(),
            }))
        };
        Arc::new(Self(ids.iter().map(|id| (*id, dial(id))).collect()))
    }

    fn of(&self, id: &str) -> &FakeDial {
        &self.0.iter().find(|(held, _)| *held == id).expect("an installed add-on").1
    }

    fn found(&self) -> Vec<Discovered> {
        let folder = |id: &str| PathBuf::from(format!(r"C:\nowhere\addons\{id}"));
        self.0
            .iter()
            .map(|(id, _)| Discovered { folder: folder(id), manifest: Ok(manifest(id)) })
            .collect()
    }

    /// The app on `world` with these add-ons, once every one of `on` is ready.
    fn start(self: &Arc<Self>, world: World, on: &[&str]) -> Stage {
        let mut parts = world.parts();
        parts.addons = AddonParts { found: self.found(), dial: Arc::clone(self) as _ };
        let mut stage = world.start_with(parts);
        for (_, dial) in &self.0 {
            dial.set_wake(stage.wakes.wake());
        }
        for id in on {
            until_ready(&mut stage, id);
        }
        stage.settle();
        stage
    }
}

impl Dial for Installed {
    fn dial(&self, addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        self.of(&addon.id).dial(addon, deliver)
    }
}

fn until_ready(stage: &mut Stage, id: &str) {
    stage.until("the add-on to be ready", |app| {
        app.addons.link(id).is_some_and(|link| link.state() == LinkState::Ready)
    });
}

/// A world whose settings have the add-ons `on` switched on, the recorder up without a game.
fn world(name: &str, on: &[&str]) -> World {
    let world = World::new(name);
    let mut settings = Settings::default();
    for id in on {
        settings.addons.set_enabled(AddonId::new(id).unwrap(), true);
    }
    world.write_settings(&settings);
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
    bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.push(copy)).unwrap();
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
    installed.of(id).push(FromAddon::Status(status.clone()));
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

/// The add-ons switched on in the settings file.
fn saved(stage: &mut Stage) -> Vec<String> {
    stage.until("the settings' write", |app| !app.settings.is_saving());
    let settings = settings_file::load(&stage.world.scratch.paths()).settings;
    settings.addons.switched_on().map(|id| id.as_str().to_owned()).collect()
}

fn toasts(stage: &Stage) -> Vec<String> {
    stage.harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect()
}

#[test]
fn a_pick_switches_the_place_on_opens_its_page_and_holds_after_a_restart() {
    let installed = Installed::new(&[S3, SHARE, CLOUD]);
    let mut stage = installed.start(world("places-pick", &[]), &[]);
    stage.open(Page::Settings(Section::Storage));
    assert!(says(&stage, CARD));
    assert_eq!(shown(&stage), ONLY_HERE);
    open_list(&mut stage);
    let entries = stage.harness.query_all_by_role(Role::MenuItemCheckBox);
    let entries: Vec<String> = entries.filter_map(|entry| entry.accesskit_node().label()).collect();
    assert_eq!(entries, [ONLY_HERE, CLOUD_NAME, S3_NAME, SHARE_NAME], "what is installed");
    assert!(stage.harness.query_by_label_contains("add-on").is_none(), "the user reads of places");

    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, CLOUD_NAME).click();
    until_ready(&mut stage, CLOUD);
    stage.settle();
    assert_eq!(stage.page(), Page::Addon(2), "its page");
    // The message crosses the link's own thread, so it may arrive after the page stands.
    stage.until_drawn("its view to be asked for", |_| {
        installed.of(CLOUD).sent().iter().any(|sent| matches!(sent, ToAddon::OpenView { .. }))
    });
    assert_eq!(saved(&mut stage), [CLOUD]);

    let mut stage = installed.start(stage.into_world(), &[CLOUD]);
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
    assert_eq!(stage.page(), Page::Addon(2));
}

#[test]
fn another_pick_switches_a_place_off_whose_clips_are_all_here() {
    let world = world("places-switch", &[SHARE]);
    copied(&world, 1, SHARE, false);
    let installed = Installed::new(&[SHARE, CLOUD]);
    let mut stage = installed.start(world, &[SHARE]);
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, CLOUD_NAME);
    assert_eq!(saved(&mut stage), [CLOUD]);
    assert_eq!(toasts(&stage), Vec::<String>::new());
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(saved(&mut stage), Vec::<String>::new());
    assert_eq!(
        (stage.page(), shown(&stage)),
        (Page::Settings(Section::Storage), ONLY_HERE.to_owned())
    );
}

/// No pick makes a clip unplayable: the place that alone holds a clip stays on, beside the picked
/// one and when the user wants the clips on this PC only.
#[test]
fn a_place_that_alone_holds_a_clip_stays_on_and_says_why() {
    let world = world("places-only-there", &[SHARE]);
    copied(&world, 1, SHARE, true);
    copied(&world, 2, SHARE, false);
    let installed = Installed::new(&[SHARE, CLOUD]);
    let mut stage = installed.start(world, &[SHARE]);
    stage.open(Page::Settings(Section::Storage));
    pick(&mut stage, CLOUD_NAME);
    let why = "Network share (NAS) stays on and still gets clips: 1 clip is only there and would \
               not play without it.";
    // Before the waits: their frames move the clock, and the toast goes with time.
    assert_eq!(toasts(&stage), [why]);
    until_ready(&mut stage, CLOUD);
    assert_eq!(saved(&mut stage), [CLOUD, SHARE], "both are on");

    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    push(&mut stage, &installed, SHARE, &resting(None));
    stage.open(Page::Settings(Section::Storage));
    assert_eq!(shown(&stage), "2 places");
    assert!(says(&stage, "Backspin Cloud and Network share (NAS)"), "the row names both");
    assert!(says(&stage, &format!("Backspin Cloud: Up to date. {USED} used.")));
    assert!(says(&stage, "Network share (NAS): Up to date."));
    stage.audit("storage with two places");

    pick(&mut stage, ONLY_HERE);
    assert_eq!(saved(&mut stage), [SHARE], "only the one no clip needs went off");
    assert_eq!(shown(&stage), SHARE_NAME);
    assert_eq!(toasts(&stage), [why]);
}

#[test]
fn a_place_that_ended_says_so_and_starts_again() {
    let installed = Installed::new(&[CLOUD]);
    let mut stage = installed.start(world("places-ended", &[CLOUD]), &[CLOUD]);
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    stage.open(Page::Settings(Section::Storage));
    let up_to_date = format!("Up to date. {USED} used.");
    assert!(says(&stage, &up_to_date));
    installed.of(CLOUD).kill();
    stage.until("the add-on to end", |app| {
        app.addons.link(CLOUD).is_some_and(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    stage.settle();
    assert!(says(&stage, "It stopped. New clips stay on this PC."));
    assert!(!says(&stage, &up_to_date), "the last status is no news");
    let dials = installed.of(CLOUD).dials.load(Ordering::SeqCst);
    press(&mut stage, "Start again Backspin Cloud");
    until_ready(&mut stage, CLOUD);
    assert_eq!(installed.of(CLOUD).dials.load(Ordering::SeqCst), dials + 1);
}

/// A place that is on in the settings but not installed any more has its line while another place
/// can be picked; with nothing to pick there is no card.
#[test]
fn a_place_that_is_not_installed_any_more_says_so_and_without_any_there_is_no_card() {
    let world = world("places-missing", &[SHARE]);
    copied(&world, 1, SHARE, true);
    let mut stage = Installed::new(&[CLOUD]).start(world, &[]);
    stage.open(Page::Settings(Section::Storage));
    assert_eq!(shown(&stage), ONLY_HERE);
    let gone = "Network share \u{b7} nas isn't installed any more, so no clips go there. The \
                Backspin setup installs it again.";
    assert!(says(&stage, gone));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(saved(&mut stage), [SHARE], "a clip is only there");
    assert!(says(&stage, gone));

    let mut stage = Installed::new(&[]).start(stage.into_world(), &[]);
    stage.open(Page::Settings(Section::Storage));
    assert!(says(&stage, "Clean up") && !says(&stage, CARD) && !says(&stage, ROW));
}

/// A pick switches a missing place off when every clip is on this PC, so its line can go.
#[test]
fn a_pick_switches_off_a_missing_place_that_no_clip_needs() {
    let world = world("places-missing-off", &[SHARE]);
    copied(&world, 1, SHARE, false);
    let mut stage = Installed::new(&[CLOUD]).start(world, &[]);
    stage.open(Page::Settings(Section::Storage));
    let gone = "Network share \u{b7} nas isn't installed any more, so no clips go there. The \
                Backspin setup installs it again.";
    assert!(says(&stage, gone));
    pick(&mut stage, ONLY_HERE);
    assert_eq!(saved(&mut stage), [""; 0]);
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
    let installed = Installed::new(&[SHARE, CLOUD]);
    let mut stage = installed.start(world("places-quick", &[SHARE, CLOUD]), &[SHARE, CLOUD]);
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
    assert_eq!(stage.page(), Page::Addon(1), "its page");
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
            shots::save(&mut stage.harness, &format!("{name}-{look}-{window}")).unwrap();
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
    let installed = Installed::new(&[S3, SHARE, CLOUD]);
    let mut stage = installed.start(world("places-shots", &[]), &[]);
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

    let mut stage = installed.start(world("places-shots-one", &[CLOUD]), &[CLOUD]);
    stage.open(Page::Settings(Section::Storage));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    shoot(&mut stage, ("storage-running", SMALLEST), |stage| bring_open(stage, CLOUD_NAME));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(250, true))));
    shoot(&mut stage, ("storage-full", SMALLEST), |stage| bring_open(stage, CLOUD_NAME));

    let mut stage = installed.start(world("places-shots-two", &[SHARE, CLOUD]), &[SHARE, CLOUD]);
    stage.open(Page::Settings(Section::Storage));
    push(&mut stage, &installed, CLOUD, &resting(Some(space(120, false))));
    push(&mut stage, &installed, SHARE, &resting(None));
    shoot(&mut stage, ("storage-two", SMALLEST), |stage| bring_open(stage, SHARE_NAME));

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
    let mut stage = installed.start(world("places-shots-quick", &[CLOUD]), &[CLOUD]);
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
