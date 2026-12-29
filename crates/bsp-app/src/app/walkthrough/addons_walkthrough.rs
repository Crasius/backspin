//! The settings' Add-ons page and an add-on's page against the add-on in memory: every package
//! found is listed, one that speaks another contract says it needs an update with its switch
//! disabled, the switch is the setting the host follows, a running add-on brings its page into the
//! sidebar, its details say what it may do, "Open" asks the add-on for its view, an add-on that ends
//! offers "Start again", which dials it anew, and "Uninstall" takes it off this PC after a question. In the library, the delete dialog's "also delete the copy" asks the add-on
//! first and deletes the clip here only once the add-on reports the copy gone, and an add-on's
//! upload entry picked on a clip of a selection uploads every selected clip. A Bring back shows how
//! far it is on the clip's card and, once the add-on moved the clip back, the card has no cloud
//! mark.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::{Action, BRING_BACK, DELETE_REMOTE, Does, UPLOAD_NOW};
use bsp_addon::message::{FromAddon, Outcome, Progress, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, ClipPlace};
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_store::addons::Discovered;
use bsp_store::library::ClipEntry;
use bsp_store::settings_file;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;
use ui_theme::toasts::Severity;

use super::{Clip, Stage, World};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::addons::ui::{HostCopies, storage};
use crate::app::nav::Page;
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";

pub(super) fn found(id: &str, name: &str, contract: u32) -> Discovered {
    let mut manifest = fake::manifest(id);
    manifest.name = name.to_owned();
    manifest.contract = contract;
    Discovered { folder: PathBuf::from(format!(r"C:\nowhere\addons\{id}")), manifest: Ok(manifest) }
}

/// The S3 add-on's manifest as it ships (`crates/addon-cloud-s3/addon.json`), so the pages show
/// what the user sees.
fn shipped_manifest() -> Manifest {
    serde_json::from_str(include_str!("../../../../addon-cloud-s3/addon.json")).unwrap()
}

/// The S3 add-on as the base discovers it beside the app.
fn shipped() -> Discovered {
    let folder = PathBuf::from(format!(r"C:\nowhere\addons\{ID}"));
    Discovered { folder, manifest: Ok(shipped_manifest()) }
}

/// The S3 add-on's name and its page's title in the shipped manifest.
const NAME: &str = "Private Cloud";
const PAGE: &str = "Private Cloud";
/// The button that opens its details.
const DETAILS: &str = "Details of Private Cloud";

/// The add-on in memory: it welcomes the app and opens any view it is asked for.
fn dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(shipped_manifest()),
        }],
        ToAddon::OpenView { open, .. } => vec![FromAddon::ViewOpened { open: *open }],
        _ => Vec::new(),
    }))
}

fn started(name: &str, dial: &Arc<FakeDial>) -> Stage {
    let world = World::new(name);
    let mut parts = world.parts();
    let found = vec![shipped(), found("share", "Network share (NAS)", 99)];
    parts.addons = AddonParts { found, dial: Arc::clone(dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.settle();
    stage.open(Page::Addons);
    stage
}

fn shows(stage: &Stage, text: &str) -> bool {
    stage.harness.query_by_label_contains(text).is_some()
}

#[test]
fn the_add_ons_page_lists_every_package_and_its_switch_starts_one() {
    let dial = dial();
    let mut stage = started("addons-list", &dial);
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Add-ons").is_some());
    let share = stage.harness.get_by_role_and_label(Role::Switch, "Network share (NAS)");
    assert!(share.accesskit_node().is_disabled(), "the wrong contract cannot be switched on");
    assert_eq!(dial.dials.load(Ordering::SeqCst), 0, "nothing starts while the switch is off");
    stage.harness.get_by_role_and_label(Role::Switch, NAME).click();
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    let saved = settings_file::load(&stage.world.scratch.paths()).settings;
    assert!(saved.addons.enabled(ID), "the switch is the setting");
    assert!(!saved.addons.enabled("share"));
    assert!(shows(&stage, "Uploads older clips to your own S3 storage"), "what it is for");
    let item = stage.harness.query_by_role_and_label(Role::Button, PAGE);
    assert!(item.is_some(), "its page in the sidebar");
    // Everything it may do, with its own rules.
    assert!(!shows(&stage, "Network, "), "closed until asked");
    details(&mut stage);
    assert!(shows(&stage, "Network, Connects only to the S3 storage you enter."));
    assert!(shows(&stage, "Background, Keeps uploading when the Backspin window is closed."));
    details(&mut stage);
    assert!(!shows(&stage, "Network, "), "a second click closes them");
}

/// Opens or closes the S3 add-on's details.
fn details(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::Button, DETAILS).click();
    stage.settle();
}

/// Fifteen add-ons stand on one page of a 1080p window by their names, and the details of one name
/// every server it connects to.
#[test]
fn fifteen_add_ons_fit_one_page_and_name_their_servers() {
    let world = World::new("addons-many");
    let mut parts = world.parts();
    let cloud: Manifest =
        serde_json::from_str(include_str!("../../../../addon-backspin-cloud/addon.json")).unwrap();
    let folder = PathBuf::from(r"C:\nowhere\addons\backspin-cloud");
    let mut all = vec![Discovered { folder, manifest: Ok(cloud) }, shipped()];
    all.push(found("share", "Network share (NAS)", 99));
    for n in 1..=12 {
        let mut more =
            found(&format!("more-{n:02}"), &format!("Sample {n:02}"), bsp_addon::CONTRACT);
        if let Ok(manifest) = &mut more.manifest {
            manifest.description = "Stands here to fill the list.".to_owned();
        }
        all.push(more);
    }
    parts.addons = AddonParts { found: all, dial: dial() as _ };
    let mut stage = world.start_with(parts);
    stage.settle();
    stage.open(Page::Addons);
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
    stage.harness.get_by_role_and_label(Role::Button, "Details of Backspin Cloud").click();
    stage.settle();
    assert!(shows(&stage, "cloud.backspin-clips.com"), "each server by its name");
    assert!(!shows(&stage, "*."), "a host and what is under it are one entry");
    stage.harness.set_size(egui::vec2(1280.0, 800.0));
    for (theme, name) in [(Theme::Dark, "addons-details"), (Theme::Light, "addons-details-light")] {
        shot(&mut stage, theme, name);
    }
}

fn shot(stage: &mut Stage, theme: Theme, name: &str) {
    ui_theme::theme::activate(&stage.harness.ctx, theme);
    stage.settle();
    if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}

/// "Uninstall" asks first and says what plays no more; a no changes nothing. A yes takes the add-on
/// off the page and the sidebar, ends it, switches it off and deletes its package, and the clip that
/// is only there stays in the library.
#[test]
fn uninstall_asks_first_and_takes_the_add_on_off_this_pc() {
    let world = World::new("addons-uninstall");
    let entry = with_copy(&world);
    std::fs::remove_file(&entry.video_path).unwrap();
    let folder = world.scratch.root.join("program").join("addons").join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = include_str!("../../../../addon-cloud-s3/addon.json");
    std::fs::write(folder.join(bsp_addon::manifest::MANIFEST_FILE), manifest).unwrap();
    let dial = dial();
    let mut parts = world.parts();
    let package = Discovered { folder: folder.clone(), manifest: Ok(shipped_manifest()) };
    parts.addons = AddonParts { found: vec![package], dial: Arc::clone(&dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready and the clip read", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
            && app.library.entry(ClipId::from_u128(2)).is_some()
    });
    stage.settle();
    stage.open(Page::Addons);
    details(&mut stage);
    let ask = |stage: &mut Stage, answer: &str| {
        stage.harness.get_by_role_and_label(Role::Button, "Uninstall").click();
        stage.settle();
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
    assert!(dial.sent().contains(&ToAddon::Shutdown), "its program ends");
    let saved = settings_file::load(&stage.world.scratch.paths()).settings;
    assert!(!saved.addons.enabled(ID), "switched off for the recorder too");
    stage.until("the package to be deleted", |_| !folder.exists());
    assert!(stage.harness.state().library.entry(ClipId::from_u128(2)).is_some(), "the clip stays");
}

#[test]
fn open_asks_the_add_on_for_its_page_and_start_again_dials_a_stopped_one() {
    let dial = dial();
    let mut stage = started("addons-page", &dial);
    stage.harness.get_by_role_and_label(Role::Switch, NAME).click();
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    details(&mut stage);
    stage.harness.get_by_role_and_label(Role::Button, "Open").click();
    stage.until("the view to be asked for", |_| {
        dial.sent()
            .iter()
            .any(|sent| matches!(sent, ToAddon::OpenView { view, .. } if view == "settings"))
    });
    assert_eq!(stage.page(), Page::Addon(0));
    stage.open(Page::Addons);
    assert!(
        dial.sent().iter().any(|sent| matches!(sent, ToAddon::CloseView { .. })),
        "leaving the page closes its view"
    );
    let dials = dial.dials.load(Ordering::SeqCst);
    dial.kill();
    stage.until("the add-on to stop", |app| {
        app.addons.link(ID).is_none_or(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Start again").click();
    stage.until("a new dial", |_| dial.dials.load(Ordering::SeqCst) > dials);
}

/// The page of an add-on that has not answered yet asks for no frame: the add-on's answer wakes it
/// and opens the view.
#[test]
fn a_page_waiting_for_its_add_on_rests_until_the_answer_wakes_it() {
    let dial = FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::OpenView { open, .. } => vec![FromAddon::ViewOpened { open: *open }],
        _ => Vec::new(),
    }));
    let mut stage = started("addons-starting", &dial);
    stage.harness.get_by_role_and_label(Role::Switch, NAME).click();
    stage.until_outside("the app's Hello", || {
        dial.sent().iter().any(|sent| matches!(sent, ToAddon::Hello { .. }))
    });
    stage.open(Page::Addon(0));
    let output = &stage.harness.output().viewport_output[&egui::ViewportId::ROOT];
    assert_eq!(output.repaint_delay, std::time::Duration::MAX, "the page rests while it waits");
    let asked =
        |dial: &FakeDial| dial.sent().iter().any(|sent| matches!(sent, ToAddon::OpenView { .. }));
    assert!(!asked(&dial), "no view before the add-on is ready");
    let asks = stage.count_repaints();
    dial.push(FromAddon::Welcome {
        contract: bsp_addon::CONTRACT,
        manifest: Box::new(shipped_manifest()),
    });
    assert!(asks.load(Ordering::SeqCst) > 0, "the answer itself asks for the frame");
    stage.stop_counting();
    stage.until_outside("the view to be asked for", || asked(&dial));
}

/// A copy of `entry`'s video at `addon`'s target `target`, labelled `label`, that stands for it.
fn copy_at(entry: &ClipEntry, addon: AddonId, (target, label): (&str, &str)) -> ClipCopy {
    ClipCopy {
        addon,
        label: label.to_owned(),
        target: target.to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}

/// A storage add-on's page says, above its own view, what the clips' copies use on each of its
/// targets and what lives only there; a copy of another add-on is not its. Once a clip's video
/// leaves this PC the figures follow at the library's next read, though the number of clips stays
/// the same.
#[test]
fn a_storage_add_ons_page_says_what_the_clips_use_there() {
    let world = World::new("addons-storage");
    let paths = world.scratch.paths();
    let b2 = ("main", "Backblaze B2 \u{b7} backspin");
    let (kept, gone) = (300_000_000, 200_000_000);
    let first = Clip::new(1).sized(kept).write(&paths);
    let second = Clip::new(2).sized(gone).write(&paths);
    let third = Clip::new(3).write(&paths);
    for entry in [&first, &second] {
        let copy = copy_at(entry, AddonId::cloud_s3(), b2);
        bsp_store::library::update_sidecar(entry, |sidecar| sidecar.copies.push(copy)).unwrap();
    }
    let nas = copy_at(&third, AddonId::new("share").unwrap(), ("nas", "Network share · NAS"));
    bsp_store::library::update_sidecar(&third, |sidecar| sidecar.copies.push(nas)).unwrap();
    std::fs::remove_file(&second.video_path).unwrap();
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    // The add-on's page is the stand-in view on the real section, so the page answers and rests.
    let heard = crate::app::addons::fake_sheet::Heard::default();
    let dial = FakeDial::new(Arc::new(move |message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(shipped_manifest()),
        }],
        ToAddon::OpenView { open, section, .. } => {
            crate::app::addons::fake_sheet::serve(section.clone(), Arc::clone(&heard));
            vec![FromAddon::ViewOpened { open: *open }]
        }
        _ => Vec::new(),
    }));
    let mut parts = world.parts();
    parts.addons = AddonParts { found: vec![shipped()], dial: Arc::clone(&dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    stage.open(Page::Addon(0));
    let size = |bytes| bsp_model::units::ByteSize::from_bytes(bytes);
    let there = format!("2 clips, {}", size(kept + gone));
    let line =
        |only: u32, saved: u64| format!("{only} only there, saving {} on this PC", size(saved));
    // What lives only there stands under what is there.
    let under = |stage: &Stage| {
        let row = stage.harness.get_by_role_and_label(Role::Label, &there);
        row.accesskit_node().description()
    };
    assert_eq!(under(&stage), Some(line(1, gone)));
    assert!(!shows(&stage, "Network share · NAS"), "another add-on's copy is not this page's");
    assert!(!shows(&stage, storage::NONE_YET.get()));

    for (width, name) in [(1280.0, "addon-storage-1280"), (1920.0, "addon-storage-1920")] {
        stage.harness.set_size(egui::vec2(width, 900.0));
        for (theme, suffix) in [(Theme::Dark, ""), (Theme::Light, "-light")] {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            if let Some(path) = shots::save(&mut stage.harness, &format!("{name}{suffix}")).unwrap()
            {
                assert!(path.is_file(), "{}", path.display());
            }
        }
    }

    // The add-on removed clip 1's video from this PC: the library holds as many clips as before.
    // The library takes its scans while it shows, so the user sees the change from there.
    std::fs::remove_file(&first.video_path).unwrap();
    stage.open(Page::Library);
    let app = stage.harness.state_mut();
    app.library.refresh(&app.background);
    let id = ClipId::from_u128(1);
    stage.until("the library to read the clip again", |app| !app.library.is_here(id));
    stage.settle();
    stage.open(Page::Addon(0));
    assert_eq!(under(&stage), Some(line(2, kept + gone)), "the figures follow");
}

/// The add-on in memory for the library: its menu holds the copy's delete, which goes well.
fn deleting_dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => {
            let delete = Action {
                id: DELETE_REMOTE.to_owned(),
                label: "Delete from Backblaze B2".to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            fake::offers(*ask, clips, |_| Some(vec![delete.clone()]))
        }
        ToAddon::Invoke { job, .. } => {
            vec![FromAddon::Done {
                job: *job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            }]
        }
        _ => Vec::new(),
    }))
}

/// Clip 2 with a copy at the add-on that stands for its video and plays, the add-on switched on.
pub(super) fn with_copy(world: &World) -> ClipEntry {
    let entry = Clip::new(2).write(&world.scratch.paths());
    let copy = ClipCopy {
        addon: AddonId::cloud_s3(),
        label: "Backblaze B2 \u{b7} backspin".to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    };
    bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.push(copy)).unwrap();
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    entry
}

/// The app started on `world` with the add-on in memory `dial`, once the add-on is ready.
pub(super) fn ready_with(world: World, dial: &Arc<FakeDial>) -> Stage {
    let mut parts = world.parts();
    let found = vec![found(ID, "Cloud S3", bsp_addon::CONTRACT)];
    parts.addons = AddonParts { found, dial: Arc::clone(dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    stage
}

#[test]
fn delete_with_the_copy_waits_for_the_add_on_then_deletes_the_clip_here() {
    let world = World::new("addons-delete");
    let entry = with_copy(&world);
    let dial = deleting_dial();
    let mut stage = ready_with(world, &dial);
    let card = stage.harness.get_by_label_contains("Round 2,");
    let said = card.accesskit_node().label().unwrap_or_default();
    assert!(said.contains("also on backblaze b2"), "{said}");
    card.click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Delete").click();
    stage.settle();
    let also = "Also delete the copy on Backblaze B2";
    stage.harness.get_by_role_and_label(Role::CheckBox, also).click();
    stage.harness.run();
    stage.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    let id = ClipId::from_u128(2);
    stage.until("the clip to leave the library", |app| app.library.entry(id).is_none());
    let invoked = dial.sent().into_iter().any(|sent| {
        matches!(sent, ToAddon::Invoke { ref action, ref clip, .. }
            if action == DELETE_REMOTE && clip.as_deref() == Some(id.to_string().as_str()))
    });
    assert!(invoked, "the copy's delete went to the add-on first");
    assert!(!entry.video_path.exists(), "the clip here is gone too");
}

/// The add-on in memory for a clip only on its copy: its menu holds Bring back, whose job runs
/// until the app cancels it, and then ends as the S3 add-on's does.
fn bringing_dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => {
            let bring = Action {
                id: BRING_BACK.to_owned(),
                label: "Bring back to this PC".to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            fake::offers(*ask, clips, |_| Some(vec![bring.clone()]))
        }
        ToAddon::Cancel { job } => vec![FromAddon::Failed {
            job: *job,
            sentence: "The download was stopped; nothing changed on this PC.".to_owned(),
        }],
        _ => Vec::new(),
    }))
}

/// Opens clip 2's menu, once the add-on answered what it offers, and picks `entry`.
fn pick(stage: &mut Stage, entry: &str) {
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, entry).click();
    stage.settle();
}

/// A running job of the app's is stopped from the clip's menu: while Bring back runs, the menu
/// leads with "Stop bringing back", which sends the add-on `Cancel` for that job; the job ends,
/// the entry goes, and the add-on's sentence shows as information, not as an error.
#[test]
fn a_running_bring_back_stops_from_the_clips_menu() {
    let world = World::new("addons-stop");
    let entry = with_copy(&world);
    std::fs::remove_file(&entry.video_path).unwrap();
    let dial = bringing_dial();
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    let menu_has = |stage: &mut Stage, label: &str| {
        stage.harness.get_by_label_contains("Round 2,").click_secondary();
        stage.settle();
        let has = stage.harness.query_by_role_and_label(Role::MenuItem, label).is_some();
        stage.harness.key_press(egui::Key::Escape);
        stage.settle();
        has
    };
    assert!(!menu_has(&mut stage, "Stop bringing back"), "nothing runs yet");
    pick(&mut stage, "Bring back to this PC");
    stage.until("the job to run", |app| app.addons.job_on(&clip).is_some());
    let (_, job, _) = stage.harness.state().addons.job_on(&clip).unwrap();

    pick(&mut stage, "Stop bringing back");
    stage.until("the job to end", |app| app.addons.job_on(&clip).is_none());
    assert!(dial.sent().contains(&ToAddon::Cancel { job }), "the cancel went to the add-on");
    stage.settle();
    let toasts: Vec<(Severity, String)> = stage
        .harness
        .state()
        .toasts
        .standing()
        .map(|toast| (toast.severity(), toast.text().to_owned()))
        .collect();
    let said = "The download was stopped; nothing changed on this PC.".to_owned();
    assert_eq!(toasts, [(Severity::Info, said)], "a stop the user asked for is no error");
    assert!(!menu_has(&mut stage, "Stop bringing back"), "the entry goes with the job");
}

/// What clip 2's card says to a screen reader: its name, its place and what runs on it.
fn card_says(stage: &Stage) -> String {
    let card = stage.harness.get_by_label_contains("Round 2,");
    card.accesskit_node().label().unwrap_or_default()
}

/// A Bring back shows its progress and, once done, no cloud mark. From the pick on the card says
/// that the clip is being brought back, with the add-on's progress as its percent and its bar; when
/// the add-on has moved the clip back (the video here, its copy's entry gone from the sidecar), the
/// bar and the words go, the toast says what happened and the card has no cloud mark.
#[test]
fn a_bring_back_shows_how_far_it_is_and_leaves_no_cloud_mark() {
    let world = World::new("addons-bring-back");
    let entry = with_copy(&world);
    let video = std::fs::read(&entry.video_path).unwrap();
    std::fs::remove_file(&entry.video_path).unwrap();
    let dial = bringing_dial();
    let mut stage = ready_with(world, &dial);
    let id = ClipId::from_u128(2);
    let clip = id.to_string();
    let said = card_says(&stage);
    assert!(said.contains("only on backblaze b2") && !said.contains("bringing back"), "{said}");

    pick(&mut stage, "Bring back to this PC");
    stage.until("the job to run", |app| app.addons.job_on(&clip).is_some());
    let (_, job, _) = stage.harness.state().addons.job_on(&clip).unwrap();
    stage.settle();
    let said = card_says(&stage);
    let plain = said.contains(", bringing back to this pc") && !said.contains('%');
    assert!(plain, "before the first progress: {said}");
    let bar = |stage: &Stage| {
        let app = stage.harness.state();
        let copies = HostCopies {
            addons: &app.addons,
            trims: &app.trims,
            deletes: &app.addons_kept.deletes,
        };
        let live = ui_library::Copies::live(&copies, id);
        live.map(|live| (live.badge.clone().unwrap_or_default(), live.fraction()))
    };
    assert_eq!(bar(&stage), Some(("Bringing back".to_owned(), None)));

    for (done, percent) in [(1, 25), (2, 50)] {
        dial.push(FromAddon::Progress { job, progress: Progress { done, total: 4 }, step: None });
        stage.settle();
        let said = card_says(&stage);
        assert!(said.contains(&format!(", bringing back to this pc: {percent} %")), "{said}");
        let part = Some(f32::from(u8::try_from(percent).unwrap()) / 100.0);
        assert_eq!(bar(&stage), Some((format!("Bringing back {percent} %"), part)), "the bar");
    }

    // The add-on's end of a move: the video in its place, the copy's entry out of the sidecar.
    std::fs::write(&entry.video_path, video).unwrap();
    bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.clear()).unwrap();
    let moved = "The clip is on this PC again and gone from the cloud storage.";
    dial.push(FromAddon::ClipChanged { clip: clip.clone() });
    dial.push(FromAddon::Done {
        job,
        outcome: Outcome::Changed,
        sentence: Some(moved.to_owned()),
        copies: None,
    });
    // The library's rescan and the add-on's `Done` arrive on separate paths, so the wait names
    // both: the clip read again and the job's toast standing.
    stage.until("the library to read the clip again and the job's toast", |app| {
        app.library.is_here(id)
            && app.library.entry(id).is_some_and(|entry| entry.sidecar.copies.is_empty())
            && app.toasts.standing().next().is_some()
    });
    stage.settle();
    assert_eq!(bar(&stage), None, "the bar and the pill go with the job");
    let said = card_says(&stage);
    assert!(
        !said.contains("backblaze") && !said.contains("bringing back"),
        "no cloud mark: {said}"
    );
    let app = stage.harness.state();
    let copies = &app.library.entry(id).expect("the clip stays").sidecar.copies;
    let place = ClipPlace::of(app.library.is_here(id), copies);
    assert_eq!(place, Some(ClipPlace::ThisPc), "the clip is only on this PC");
    let toasts: Vec<(Severity, String)> =
        app.toasts.standing().map(|toast| (toast.severity(), toast.text().to_owned())).collect();
    assert_eq!(toasts, [(Severity::Success, moved.to_owned())]);
}

/// A Bring back whose copy stays in the cloud storage (the key may not delete) ends as done in
/// part: the video is here, the card keeps its cloud mark, and the toast is a warning that
/// says why, not a success.
#[test]
fn a_bring_back_whose_copy_stays_ends_with_a_warning() {
    let world = World::new("addons-bring-back-kept");
    let entry = with_copy(&world);
    let video = std::fs::read(&entry.video_path).unwrap();
    std::fs::remove_file(&entry.video_path).unwrap();
    let dial = bringing_dial();
    let mut stage = ready_with(world, &dial);
    let id = ClipId::from_u128(2);
    let clip = id.to_string();
    pick(&mut stage, "Bring back to this PC");
    stage.until("the job to run", |app| app.addons.job_on(&clip).is_some());
    let (_, job, _) = stage.harness.state().addons.job_on(&clip).unwrap();

    std::fs::write(&entry.video_path, video).unwrap();
    let kept = "The clip is on this PC again. Its copy stays in the cloud storage: the key of \
                this cloud storage may not delete.";
    dial.push(FromAddon::ClipChanged { clip: clip.clone() });
    let outcome = Outcome::ChangedInPart;
    dial.push(FromAddon::Done { job, outcome, sentence: Some(kept.to_owned()), copies: None });
    stage.until("the library to see the video and the job's toast", |app| {
        app.library.is_here(id) && app.toasts.standing().next().is_some()
    });
    stage.settle();
    let said = card_says(&stage);
    assert!(said.contains("also on backblaze b2"), "the copy stays: {said}");
    let app = stage.harness.state();
    let toasts: Vec<(Severity, String)> =
        app.toasts.standing().map(|toast| (toast.severity(), toast.text().to_owned())).collect();
    assert_eq!(toasts, [(Severity::Warning, kept.to_owned())]);
}

/// The add-on in memory for uploads: every clip's menu holds the upload to its place, and each
/// upload is queued at once (`Done` without a sentence), as the S3 add-on does.
fn uploading_dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => {
            let upload = Action {
                id: UPLOAD_NOW.to_owned(),
                label: "Upload to Backblaze B2 (backspin)".to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            fake::offers(*ask, clips, |_| Some(vec![upload.clone()]))
        }
        ToAddon::Invoke { job, .. } => {
            vec![FromAddon::Done {
                job: *job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            }]
        }
        _ => Vec::new(),
    }))
}

/// The clips the add-on was asked to upload, in the order asked.
fn uploads_asked(dial: &FakeDial) -> Vec<u128> {
    let asked = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { action, clip, .. } if action == UPLOAD_NOW => clip,
        _ => None,
    });
    asked.filter_map(|clip| clip.parse::<ClipId>().ok()).map(ClipId::as_u128).collect()
}

/// The user's manual upload: "Upload to …" on one clip uploads that clip; picked on a clip of a
/// selection of three it uploads all three, each as a job of its own.
#[test]
fn the_upload_entry_takes_one_clip_or_the_whole_selection() {
    let world = World::new("addons-upload");
    for n in 1..=3 {
        Clip::new(n).write(&world.scratch.paths());
    }
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    let dial = uploading_dial();
    let mut stage = ready_with(world, &dial);
    let upload = "Upload to Backblaze B2 (backspin)";
    pick(&mut stage, upload);
    stage.until("the upload to be asked", |_| !uploads_asked(&dial).is_empty());
    assert_eq!(uploads_asked(&dial), [2], "one clip");
    // Ctrl+A selects the three; a click on a card could hit the veil of its test video.
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.settle();
    stage.harness.get_by_label_contains("Round 3,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, upload).click();
    stage.until("three more uploads", |_| uploads_asked(&dial).len() == 4);
    let mut selection = uploads_asked(&dial).split_off(1);
    selection.sort_unstable();
    assert_eq!(selection, [1, 2, 3], "every selected clip");
}
