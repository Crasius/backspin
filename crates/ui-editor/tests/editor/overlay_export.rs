//! "Save with overlay" on the stage, with an exporter of the walkthrough's own in the app's place:
//! it tells the progress it is told to, and ends by writing a copy of the clip, by the user's
//! Cancel, or with a failure. No worker process starts and nothing is encoded here; the export
//! itself is `bsp-engine`'s `export` tests.
//!
//! - "Export" stands in the section's head, greyed while the layer is off with the reason as
//!   its tooltip (UL-08), and the section at rest is no higher than without it;
//! - a running export adds its bar with the worker's progress, Cancel and the line under them;
//! - a finished one says so in one line for a short time, then the section is as high as at
//!   rest, and the new clip joins the library as an export without a layer;
//! - Cancel ends it, leaves no file and says so;
//! - a failure toasts its reason with the clip's folder as the way out.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use bsp_model::clip::ClipKind;
use bsp_model::time::TimeSpan;
use bsp_store::library::input::input_path;
use bsp_store::library::read_entry;
use bsp_testkit::Watchdog;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::overlay_export::{ExportDone, ExportFailure, Exporter};
use ui_editor::{EditorAction, Labels};

use crate::DEADLINE;
use crate::fixture;
use crate::overlay::{click, overlay_of, written};
use crate::rig::{BOARD, Rig, Setup};

const EXPORT: &str = "Save with overlay";
const REENCODES: &str = "Re-encodes the video into a new clip.";
/// What a running export adds to the section (its bar's row and the line), and a fresh result.
const RUNNING: f32 = 56.0;
const RESULT: f32 = 22.0;
/// The fixture clip's length: 90 frames at 30 fps.
const LENGTH: TimeSpan = TimeSpan::from_secs(3);

/// What the walkthrough tells its exporter.
enum Step {
    /// The export is this many of 90 frames far.
    Frames(u64),
    /// The export ends: the clip's copy is the new file.
    Finish,
    Cancelled,
}

/// An exporter that does what the walkthrough tells it through the sender.
fn stepped() -> (Exporter, Sender<Step>) {
    let (steps, told) = mpsc::channel();
    let told: Mutex<Receiver<Step>> = Mutex::new(told);
    let cancel = Mutex::new(steps.clone());
    let exporter: Exporter = Arc::new(move |job, watch| {
        let cancelled = cancel.lock().unwrap().clone();
        watch.on_cancel(move || {
            let _export_ended = cancelled.send(Step::Cancelled);
        });
        let told = told.lock().unwrap();
        loop {
            match told.recv().map_err(|_| ExportFailure::Other)? {
                Step::Frames(done) => watch.tell(done, 90),
                Step::Finish => {
                    std::fs::copy(&job.source, &job.destination).unwrap();
                    return Ok(ExportDone { duration: LENGTH });
                }
                Step::Cancelled => return Err(ExportFailure::Cancelled),
            }
        }
    });
    (exporter, steps)
}

/// A stage with the fixture clip and its input track open in the Viewer, exports going to
/// `exporter`.
fn open(name: &str, exporter: Exporter) -> Rig {
    let mut setup = Setup::labels(Labels::Off);
    setup.export = exporter;
    let mut rig = Rig::new(name, BOARD, setup);
    fixture::add_input(&rig.entry, 3, 7);
    rig.open_entry(rig.entry.clone());
    rig.settle("the input track", |shell| overlay_of(shell.editor()).is_ready());
    rig
}

/// [`open`] with the layer switched on and its write landed.
fn open_on(name: &str, exporter: Exporter) -> Rig {
    let mut rig = open(name, exporter);
    rig.press(Key::T);
    written(&mut rig);
    rig
}

fn has_label(rig: &Rig, label: &str) -> bool {
    rig.harness.query_by_label(label).is_some()
}

fn is_disabled(rig: &Rig, name: &str) -> bool {
    rig.harness.get_by_role_and_label(Role::Button, name).accesskit_node().is_disabled()
}

/// The Overlay section's height: from its head to the first tag row below it.
fn section_height(rig: &Rig) -> f32 {
    let head = rig.harness.get_by_role_and_label(Role::Heading, "Overlay").rect();
    rig.harness.get_by_role_and_label(Role::Label, "Tags").rect().top() - head.top()
}

/// Whether "Export" shows `reason` as its tooltip.
fn tells(rig: &mut Rig, reason: &str) -> bool {
    rig.harness.get_by_role_and_label(Role::Button, EXPORT).hover();
    rig.harness.run_steps(4);
    let is_told = has_label(rig, reason);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    is_told
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn videos(rig: &Rig) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mp4"))
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_export_shows_its_progress_and_the_new_clip_joins_the_library() {
    let _watchdog = Watchdog::new("overlay export", DEADLINE);
    let (exporter, steps) = stepped();
    let mut rig = open("overlay-export", exporter);
    // The layer is off: "Export" is there, greyed, and its tooltip says why.
    assert!(is_disabled(&rig, EXPORT), "nothing to export yet");
    assert!(tells(&mut rig, "Switch the overlay on to save it."));
    let rest = section_height(&rig);
    rig.press(Key::T);
    written(&mut rig);
    // The button comes on with the parts drawn from the track.
    rig.settle_tree("the export on", |harness| {
        let button = harness.get_by_role_and_label(Role::Button, EXPORT);
        !button.accesskit_node().is_disabled()
    });
    assert!(!has_label(&rig, REENCODES), "no row of its own at rest");
    assert!(near(section_height(&rig), rest), "at rest the section is as high as before");

    click(&mut rig, Role::Button, EXPORT);
    assert!(rig.shell().editor().is_exporting());
    assert!(!rig.shell().editor().is_busy(), "the app's exit does not wait for an export");
    assert!(is_disabled(&rig, EXPORT), "one export at a time");
    assert!(has_label(&rig, REENCODES), "it says that it re-encodes");
    steps.send(Step::Frames(45)).unwrap();
    let bar = |rig: &Rig| {
        let bar = rig.harness.get_by_role_and_label(Role::ProgressIndicator, EXPORT);
        bar.accesskit_node().numeric_value()
    };
    rig.settle("half of the frames", |shell| shell.editor().export_progress() == Some(0.5));
    rig.harness.run_steps(3);
    assert_eq!(bar(&rig), Some(50.0));
    assert!(!is_disabled(&rig, "Cancel"));
    assert!(near(section_height(&rig), rest + RUNNING), "the section grows by the export's rows");
    // The clip's file is read until the export ends: Trim's saves wait.
    rig.press(Key::E);
    rig.press(Key::I);
    assert!(is_disabled(&rig, "Trim this clip"), "no cut under a running export");
    rig.press(Key::Escape);

    steps.send(Step::Finish).unwrap();
    rig.settle("the new clip", |shell| shell.library.len() == 2 && !shell.editor().is_exporting());
    rig.harness.run_steps(3);
    assert!(has_label(&rig, "Saved as a new clip."));
    assert!(!is_disabled(&rig, EXPORT), "ready for the next one");
    assert!(near(section_height(&rig), rest + RESULT), "only the result's line is left");
    let new = rig.shell().library[1].clone();
    assert!(rig.took(|action| matches!(action, EditorAction::Saved(entry) if entry.id == new.id)));
    assert_eq!(new.sidecar.kind, ClipKind::Export);
    assert_eq!(new.sidecar.source_clip, Some(rig.entry.id));
    assert_eq!(new.sidecar.overlay, None, "burnt in: no layer to switch");
    assert_eq!(new.sidecar.duration, LENGTH);
    assert_eq!(read_entry(&new.video_path).unwrap().sidecar, new.sidecar, "its sidecar on disk");
    assert!(!input_path(&new.video_path).exists(), "no companion");
    assert_eq!(videos(&rig).len(), 2, "the clip and its export");
    assert!(rig.shell().toasts.is_empty(), "the line says it; no toast on the clip's own page");
    // The line leaves by itself, and the section is as high as at rest.
    rig.harness.run_steps(40);
    assert!(!has_label(&rig, "Saved as a new clip."));
    assert!(near(section_height(&rig), rest));
}

#[test]
fn cancel_ends_the_export_and_leaves_no_file() {
    let _watchdog = Watchdog::new("overlay export cancel", DEADLINE);
    let (exporter, steps) = stepped();
    let mut rig = open_on("overlay-export-cancel", exporter);
    click(&mut rig, Role::Button, EXPORT);
    steps.send(Step::Frames(10)).unwrap();
    rig.harness.run_steps(3);
    click(&mut rig, Role::Button, "Cancel");
    rig.settle("the cancelled export", |shell| !shell.editor().is_exporting());
    rig.harness.run_steps(3);
    assert!(has_label(&rig, "The save was cancelled."));
    assert!(!is_disabled(&rig, EXPORT), "ready for the next one");
    assert_eq!(rig.shell().library.len(), 1, "no new clip");
    assert!(rig.shell().toasts.is_empty(), "the line says it");
    assert_eq!(videos(&rig).len(), 1, "only the clip");
    // The next export starts over.
    click(&mut rig, Role::Button, EXPORT);
    assert!(rig.shell().editor().is_exporting());
    assert!(has_label(&rig, REENCODES));
    steps.send(Step::Finish).unwrap();
    rig.settle("the second export", |shell| shell.library.len() == 2);
}

#[test]
fn a_failed_export_says_why_and_leaves_no_file() {
    let _watchdog = Watchdog::new("overlay export failure", DEADLINE);
    // The rig's own exporter: it finds no worker.
    let exporter = Setup::labels(Labels::Off).export;
    let mut rig = open_on("overlay-export-failed", exporter);
    click(&mut rig, Role::Button, EXPORT);
    rig.settle("the failed export", |shell| !shell.editor().is_exporting());
    rig.harness.run_steps(3);
    assert!(has_label(&rig, "The clip was not saved."));
    let reason =
        format!("The clip was not saved with the overlay. {}", ExportFailure::NoWorker.sentence());
    assert!(rig.harness.query_by_label_contains(&reason).is_some(), "the toast names the reason");
    assert!(
        rig.harness.query_by_role_and_label(Role::Button, "Open folder").is_some(),
        "a way out"
    );
    assert_eq!(rig.shell().library.len(), 1, "no new clip");
    assert_eq!(videos(&rig).len(), 1, "only the clip");
    // No part on: nothing to export, and the tooltip says so.
    click(&mut rig, Role::Switch, "Mouse");
    click(&mut rig, Role::Switch, "Keys");
    assert!(overlay_of(rig.shell().editor()).is_on, "the layer stays on");
    assert!(is_disabled(&rig, EXPORT));
    assert!(tells(&mut rig, "Switch Mouse or Keys on to save it."));
}
