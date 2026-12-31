//! What the library does with the copies a storage keeps, against the storage in memory: the delete
//! dialog's "also delete the copy" asks the storage first and deletes the clip here only once the
//! storage reports the copy gone; an upload entry picked on a clip of a selection uploads every
//! selected clip; a running Bring back stops from the clip's menu, shows how far it is on the
//! clip's card and, once the storage moved the clip back, the card has no cloud mark; one whose
//! copy stays ends with a warning.

use std::sync::Arc;

use bsp_ipc::storage::message::action::{Action, BRING_BACK, DELETE_REMOTE, UPLOAD_NOW};
use bsp_ipc::storage::message::{FromStorage, Outcome, Progress, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, ClipPlace};
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::toasts::Severity;

use super::{Clip, Stage, World};
use crate::app::App;
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::addons::ui::HostCopies;
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";

/// The storage `cloud-s3`, which is on, behind `dial`.
pub(super) fn cloud(dial: &Arc<FakeDial>) -> AddonParts {
    let storages = vec![fake::storage(ID, "Cloud S3")];
    AddonParts { storages, missing: Vec::new(), dial: Arc::clone(dial) as _ }
}

/// The add-on in memory for the library: its menu holds the copy's delete, which goes well.
fn deletes(message: &ToStorage) -> Vec<FromStorage> {
    match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::ClipActions { ask, clips, .. } => {
            let delete = Action {
                id: DELETE_REMOTE.to_owned(),
                label: "Delete from Backblaze B2".to_owned(),
                disabled: None,
            };
            fake::offers(*ask, clips, |_| Some(vec![delete.clone()]))
        }
        ToStorage::Invoke { job, .. } => {
            vec![FromStorage::Done { job: *job, outcome: Outcome::Nothing, sentence: None }]
        }
        _ => Vec::new(),
    }
}

/// Clip 2 with a copy at the storage that stands for its video and plays.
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
    bsp_store::library::update_sidecar(&world.library(), &entry, |sidecar| {
        sidecar.copies.push(copy);
    })
    .unwrap();
    entry
}

/// The app started on `world` with the add-on in memory `dial`, once the add-on is ready.
pub(super) fn ready_with(world: World, dial: &Arc<FakeDial>) -> Stage {
    let mut parts = world.parts();
    parts.addons = cloud(dial);
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the storage to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    stage
}

/// Deletes clip 2 with its copy, from its menu to the yes.
fn delete_with_the_copy(stage: &mut Stage) {
    pick(stage, "Delete");
    let also = "Also delete the copy on Backblaze B2";
    stage.harness.get_by_role_and_label(Role::CheckBox, also).click();
    stage.harness.run();
    stage.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
}

/// Regression (Astra, 30 December): the storage deleted the copy, and the app looked the clip up by its id
/// then. So it took the video that had come into the clip's place meanwhile, and the copy was gone too.
#[test]
fn a_video_that_came_while_the_storage_deleted_the_copy_stays() {
    let world = World::new("copies-delete-changed");
    let entry = with_copy(&world);
    let dial = FakeDial::new(Arc::new(|message: &ToStorage| match message {
        // Its end comes later.
        ToStorage::Invoke { .. } => Vec::new(),
        _ => deletes(message),
    }));
    let mut stage = ready_with(world, &dial);
    delete_with_the_copy(&mut stage);
    let running = || {
        dial.sent().into_iter().find_map(|sent| match sent {
            ToStorage::Invoke { job, .. } => Some(job),
            _ => None,
        })
    };
    stage.until_outside("the storage to be at it", || running().is_some());
    std::fs::rename(&entry.video_path, entry.video_path.with_extension("before")).unwrap();
    std::fs::write(&entry.video_path, b"brought back by a sync program").unwrap();
    let App { library, background, .. } = &mut **stage.harness.state_mut();
    let before = library.entry(entry.id).unwrap().files;
    library.refresh(background);
    stage.until("the library to know it", |app| {
        app.library.entry(entry.id).unwrap().files != before
    });
    let done = Outcome::Nothing;
    dial.push(FromStorage::Done { job: running().unwrap(), outcome: done, sentence: None });
    stage.until("the answer", |app| app.toasts.standing().next().is_some());
    let said = stage.harness.state().toasts.standing().map(ui_theme::toasts::Toast::text);
    assert!(said.into_iter().any(|text| text.contains("changed after you chose")));
    assert!(entry.video_path.exists() && entry.sidecar_path.exists());
}

#[test]
fn delete_with_the_copy_waits_for_the_storage_then_deletes_the_clip_here() {
    let world = World::new("copies-delete");
    let entry = with_copy(&world);
    let dial = FakeDial::new(Arc::new(deletes));
    let mut stage = ready_with(world, &dial);
    let card = stage.harness.get_by_label_contains("Round 2,");
    let said = card.accesskit_node().label().unwrap_or_default();
    assert!(said.contains("also on backblaze b2"), "{said}");
    delete_with_the_copy(&mut stage);
    let id = ClipId::from_u128(2);
    stage.until("the clip to leave the library", |app| app.library.entry(id).is_none());
    let invoked = dial.sent().into_iter().any(|sent| {
        matches!(sent, ToStorage::Invoke { ref action, ref clip, .. }
            if action == DELETE_REMOTE && clip.as_deref() == Some(id.to_string().as_str()))
    });
    assert!(invoked, "the copy's delete went to the add-on first");
    assert!(!entry.video_path.exists(), "the clip here is gone too");
}

/// The add-on in memory for a clip only on its copy: its menu holds Bring back, whose job runs
/// until the app cancels it, and then ends as the S3 add-on's does.
fn bringing_dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::ClipActions { ask, clips, .. } => {
            let bring = Action {
                id: BRING_BACK.to_owned(),
                label: "Bring back to this PC".to_owned(),
                disabled: None,
            };
            fake::offers(*ask, clips, |_| Some(vec![bring.clone()]))
        }
        ToStorage::Cancel { job } => vec![FromStorage::Failed {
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
    let world = World::new("copies-stop");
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
    assert!(dial.sent().contains(&ToStorage::Cancel { job }), "the cancel went to the add-on");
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

/// Regression: "Stop bringing back" stood in the open menu while that job ended and another one began
/// on the clip, and a click on it stopped the new one.
#[test]
fn stop_in_a_menu_that_stands_open_stops_no_job_that_came_later() {
    let world = World::new("copies-stop-late");
    let entry = with_copy(&world);
    std::fs::remove_file(&entry.video_path).unwrap();
    let dial = bringing_dial();
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    pick(&mut stage, "Bring back to this PC");
    stage.until("the job to run", |app| app.addons.job_on(&clip).is_some());
    let (_, first, _) = stage.harness.state().addons.job_on(&clip).unwrap();
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    dial.push(FromStorage::Done { job: first, outcome: Outcome::Nothing, sentence: None });
    stage.until("the job to end", |app| app.addons.job_on(&clip).is_none());
    let addons = &mut stage.harness.state_mut().addons;
    let second = addons.start(ID, BRING_BACK, Some(clip.clone())).unwrap();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Stop bringing back").click();
    stage.settle();
    let cancelled = |job: u64| dial.sent().contains(&ToStorage::Cancel { job });
    assert!(!cancelled(first) && !cancelled(second), "it is another one by now");
    assert!(stage.harness.state().toasts.standing().next().is_some(), "and the user hears so");
    pick(&mut stage, "Stop bringing back");
    assert!(cancelled(second));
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
    let world = World::new("copies-bring-back");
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
        dial.push(FromStorage::Progress { job, progress: Progress { done, total: 4 } });
        stage.settle();
        let said = card_says(&stage);
        assert!(said.contains(&format!(", bringing back to this pc: {percent} %")), "{said}");
        let part = Some(f32::from(u8::try_from(percent).unwrap()) / 100.0);
        assert_eq!(bar(&stage), Some((format!("Bringing back {percent} %"), part)), "the bar");
    }

    // The add-on's end of a move: the video in its place, the copy's entry out of the sidecar.
    std::fs::write(&entry.video_path, video).unwrap();
    bsp_store::library::update_sidecar(&stage.library(), &entry, |sidecar| sidecar.copies.clear())
        .unwrap();
    let moved = "The clip is on this PC again and gone from the cloud storage.";
    dial.push(FromStorage::ClipChanged { clip: clip.clone() });
    dial.push(FromStorage::Done {
        job,
        outcome: Outcome::Changed,
        sentence: Some(moved.to_owned()),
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
    let world = World::new("copies-bring-back-kept");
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
    dial.push(FromStorage::ClipChanged { clip: clip.clone() });
    let outcome = Outcome::ChangedInPart;
    dial.push(FromStorage::Done { job, outcome, sentence: Some(kept.to_owned()) });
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
    FakeDial::new(Arc::new(|message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::ClipActions { ask, clips, .. } => {
            let upload = Action {
                id: UPLOAD_NOW.to_owned(),
                label: "Upload to Backblaze B2 (backspin)".to_owned(),
                disabled: None,
            };
            fake::offers(*ask, clips, |_| Some(vec![upload.clone()]))
        }
        ToStorage::Invoke { job, .. } => {
            vec![FromStorage::Done { job: *job, outcome: Outcome::Nothing, sentence: None }]
        }
        _ => Vec::new(),
    }))
}

/// The clips the add-on was asked to upload, in the order asked.
fn uploads_asked(dial: &FakeDial) -> Vec<u128> {
    let asked = dial.sent().into_iter().filter_map(|sent| match sent {
        ToStorage::Invoke { action, clip, .. } if action == UPLOAD_NOW => clip,
        _ => None,
    });
    asked.filter_map(|clip| clip.parse::<ClipId>().ok()).map(ClipId::as_u128).collect()
}

/// The user's manual upload: "Upload to …" on one clip uploads that clip; picked on a clip of a
/// selection of three it uploads all three, each as a job of its own.
#[test]
fn the_upload_entry_takes_one_clip_or_the_whole_selection() {
    let world = World::new("copies-upload");
    for n in 1..=3 {
        Clip::new(n).write(&world.scratch.paths());
    }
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
