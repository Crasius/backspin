//! Trim of a clip that is only on its copy (`addons::trim`) against the add-on in memory, which
//! holds the copy as bytes: the app asks for the fetch, cuts the clip here, asks for the upload of
//! exactly that file and for the video's removal, and the job says where it is at every step. A
//! stop and a failure leave the copy as it was.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bsp_addon::message::action::{FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_EDITED};
use bsp_addon::message::slot::{ClipSlot, Phase, Tone};
use bsp_addon::message::{FromAddon, Outcome, Progress, ToAddon};
use bsp_media::test_support::frames;
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::time::TimeSpan;
use bsp_store::addons::Discovered;
use bsp_store::library::{self, ClipEntry, read_entry};
use ui_editor::logic::export::CutPlan;
use ui_editor::{CopySave, EditorAction, JobState};
use ui_theme::toasts::Severity;

use super::{Clip, Stage, World};
use crate::app::actions::run_editor_actions;
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";

/// The copy as the add-on in memory holds it: the object's bytes.
type Bucket = Arc<Mutex<Vec<u8>>>;

/// The add-on in memory: a fetch starts and says it is half done (the test ends it), an upload
/// is queued at once, a removal deletes the video, a cancel ends its job as stopped.
fn dial(video: PathBuf) -> Arc<FakeDial> {
    FakeDial::new(Arc::new(move |message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::Invoke { job, action, .. } if action == FETCH_VIDEO => vec![
            FromAddon::Started { job: *job },
            FromAddon::Progress {
                job: *job,
                progress: Progress { done: 50, total: 100 },
                step: None,
            },
        ],
        ToAddon::Invoke { job, action, .. } if action == REMOVE_FROM_PC => {
            std::fs::remove_file(&video).unwrap();
            let sentence = Some("The video left this PC.".to_owned());
            vec![FromAddon::Done { job: *job, outcome: Outcome::Changed, sentence, copies: None }]
        }
        ToAddon::Invoke { job, .. } => {
            vec![FromAddon::Done {
                job: *job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            }]
        }
        ToAddon::Cancel { job } => vec![FromAddon::Failed {
            job: *job,
            sentence: "The download was stopped; nothing changed on this PC.".to_owned(),
        }],
        _ => Vec::new(),
    }))
}

struct Rig {
    stage: Stage,
    dial: Arc<FakeDial>,
    /// The clip as it was uploaded.
    entry: ClipEntry,
    bucket: Bucket,
}

/// The copy's entry of `entry` as the add-on writes it for the video as it is now.
fn copy_of(entry: &ClipEntry) -> ClipCopy {
    ClipCopy {
        addon: AddonId::cloud_s3(),
        label: "Backblaze B2 \u{b7} backspin".to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}

/// Clip 2 only on its copy, the add-on switched on and ready.
fn rig(name: &str) -> Rig {
    let world = World::new(name);
    let entry = Clip::new(2).real().write(&world.scratch.paths());
    let entry =
        library::update_sidecar(&entry, |sidecar| sidecar.copies = vec![copy_of(&entry)]).unwrap();
    let bucket = Arc::new(Mutex::new(std::fs::read(&entry.video_path).unwrap()));
    std::fs::remove_file(&entry.video_path).unwrap();
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    let dial = dial(entry.video_path.clone());
    let mut parts = world.parts();
    let folder = PathBuf::from(format!(r"C:\nowhere\addons\{ID}"));
    let found = vec![Discovered { folder, manifest: Ok(fake::manifest(ID)) }];
    parts.addons = AddonParts { found, dial: Arc::clone(&dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.until("the add-on to be watched", |_| dial.sent().contains(&ToAddon::Watch { on: true }));
    dial.push(FromAddon::Slots(Vec::new()));
    stage.settle();
    assert!(!stage.harness.state().library.is_here(entry.id), "only on its copy");
    Rig { stage, dial, entry, bucket }
}

/// The job's number the app gave its last ask of `action` on `clip`.
fn asked(dial: &FakeDial, clip: ClipId, action: &str) -> Option<u64> {
    let clip = clip.to_string();
    dial.sent().into_iter().rev().find_map(|sent| match sent {
        ToAddon::Invoke { job, action: asked, clip: on, .. }
            if asked == action && on.as_deref() == Some(clip.as_str()) =>
        {
            Some(job)
        }
        _ => None,
    })
}

impl Rig {
    fn id(&self) -> ClipId {
        self.entry.id
    }

    fn act(&mut self, action: EditorAction) {
        let ctx = self.stage.harness.ctx.clone();
        run_editor_actions(self.stage.harness.state_mut(), (&ctx, None), vec![action]);
        self.stage.harness.run();
    }

    /// "Trim this clip" on the first second of the clip.
    fn trim(&mut self) {
        let plan = CutPlan {
            in_at: frames(0),
            out_at: frames(29),
            kept_end: frames(30),
            keep_audio: Vec::new(),
            label: None,
        };
        let save = CopySave::Cut(Box::new(plan));
        self.act(EditorAction::TrimCopy { clip: self.id(), save });
    }

    /// The job's number the app gave its last ask of `action`.
    fn asked(&self, action: &str) -> Option<u64> {
        asked(&self.dial, self.id(), action)
    }

    fn times_asked(&self, action: &str) -> usize {
        let asked =
            |sent: &ToAddon| matches!(sent, ToAddon::Invoke { action: a, .. } if a == action);
        self.dial.sent().iter().filter(|sent| asked(sent)).count()
    }

    /// The job's line as the editor gets it: its words and its state.
    fn line(&self) -> Option<(String, JobState)> {
        let app = self.stage.harness.state();
        let now = self.stage.harness.ctx.input(|input| input.time);
        app.trims.line(&app.addons, self.id(), now).map(|job| (job.words, job.state))
    }

    /// The card's badge of the job.
    fn badge(&self) -> Option<String> {
        let app = self.stage.harness.state();
        app.trims.live(&app.addons, self.id()).and_then(|live| live.badge)
    }

    /// The add-on ends the fetch: the copy's bytes stand in the video's place.
    fn fetched(&mut self) {
        let job = self.asked(FETCH_VIDEO).expect("the fetch was asked for");
        std::fs::write(&self.entry.video_path, &*self.bucket.lock().unwrap()).unwrap();
        self.dial.push(FromAddon::ClipChanged { clip: self.id().to_string() });
        let sentence = Some("The clip's video is on this PC.".to_owned());
        self.dial.push(FromAddon::Done { job, outcome: Outcome::Changed, sentence, copies: None });
        let (dial, id) = (Arc::clone(&self.dial), self.id());
        self.stage
            .until("the upload to be asked for", |_| asked(&dial, id, UPLOAD_EDITED).is_some());
    }

    fn slots(&mut self, slot: ClipSlot) {
        self.dial.push(FromAddon::Slots(vec![slot]));
        self.stage.harness.run();
    }

    fn slot(&self, phase: Phase, text: &str) -> ClipSlot {
        let tone = if phase == Phase::Failed { Tone::Bad } else { Tone::Neutral };
        ClipSlot::upload(self.id().to_string(), phase, text.to_owned(), tone)
    }

    fn toasts(&self) -> Vec<(Severity, String)> {
        let standing = self.stage.harness.state().toasts.standing();
        standing.map(|toast| (toast.severity(), toast.text().to_owned())).collect()
    }
}

/// Trim on a copy fetches the clip quietly, trims and uploads it again. The whole job: fetch, cut,
/// upload of the cut file, removal; the library's clip keeps its id and has the new length, the
/// copy holds the cut video, and the video is off this PC again.
#[test]
fn a_trim_of_a_clip_on_its_copy_fetches_cuts_uploads_and_removes() {
    let mut rig = rig("copy-trim");
    let whole = rig.entry.sidecar.duration;
    let uploaded = rig.bucket.lock().unwrap().clone();
    rig.trim();
    assert!(rig.asked(FETCH_VIDEO).is_some(), "the add-on fetches the video");
    let getting = ("Getting the clip\u{2026} 50 %".to_owned(), JobState::Running { stops: true });
    assert_eq!(rig.line(), Some(getting));
    assert_eq!(rig.badge().as_deref(), Some("Getting 50 %"), "the card says it too");

    rig.fetched();
    let cut = read_entry(&rig.entry.video_path).unwrap();
    assert_eq!(cut.id, rig.id(), "the same clip");
    assert_eq!(cut.sidecar.duration, TimeSpan::from_secs(1), "cut to the kept part");
    assert!(cut.sidecar.duration < whole && cut.size < rig.entry.size);
    assert_eq!(*rig.bucket.lock().unwrap(), uploaded, "the copy is untouched so far");
    assert_eq!(rig.badge(), None, "from here on the card shows the add-on's upload");

    // The upload as the add-on reports it: waiting for a game, then going.
    let waits = ClipSlot {
        badge: Some("Waits: game running".to_owned()),
        ..rig.slot(Phase::Waiting, "A game is running.")
    };
    rig.slots(waits);
    assert_eq!(rig.line().map(|line| line.0).as_deref(), Some("Waits: game running"));
    let going = ClipSlot {
        progress: Some(Progress { done: 410, total: 1_000 }),
        rate: Some(22_500_000),
        portrait: None,
        group: None,
        feed: None,
        ..rig.slot(Phase::Going, "Uploading to Backblaze B2")
    };
    rig.slots(going);
    let said = "Uploading\u{2026} 41 % \u{b7} 22.5 MB/s";
    assert_eq!(rig.line(), Some((said.to_owned(), JobState::Running { stops: true })));
    assert_eq!(rig.times_asked(REMOVE_FROM_PC), 0, "nothing leaves before the copy is checked");

    // The add-on checked the upload: the object is the cut file, the sidecar names it.
    *rig.bucket.lock().unwrap() = std::fs::read(&cut.video_path).unwrap();
    library::update_sidecar(&cut, |sidecar| sidecar.copies = vec![copy_of(&cut)]).unwrap();
    rig.dial.push(FromAddon::ClipChanged { clip: rig.id().to_string() });
    rig.dial.push(FromAddon::Slots(Vec::new()));
    rig.stage.until("the video to leave this PC", |_| !cut.video_path.exists());
    assert_eq!(rig.asked(STOP_UPLOAD), None);
    let done = rig.line().expect("the line holds for a moment");
    assert_eq!((done.0.as_str(), done.1), ("Trimmed", JobState::Done { opacity: 1.0 }));
    rig.stage.until("the library to see the clip on its copy", |app| !app.library.is_here(cut.id));

    let app = rig.stage.harness.state();
    let kept = app.library.entry(rig.id()).expect("one clip, the same id");
    assert_eq!(kept.sidecar.duration, TimeSpan::from_secs(1), "the entry's new length");
    assert_eq!(kept.sidecar.copies, vec![copy_of(&cut)], "its copy is of the cut video");
    assert_ne!(*rig.bucket.lock().unwrap(), uploaded, "the object was replaced");
    let errors: Vec<_> =
        rig.toasts().into_iter().filter(|(severity, _)| *severity == Severity::Error).collect();
    assert_eq!(errors, [], "no step was an error");
    assert_eq!(rig.toasts().len(), 0, "the job's own steps are no toasts: {:?}", rig.toasts());
}

/// A stop while the clip is fetched cancels the add-on's job: no video here, the copy and the
/// sidecar as they were, and the stop is no error.
#[test]
fn a_stop_while_the_clip_is_fetched_changes_nothing() {
    let mut rig = rig("copy-trim-stop");
    let uploaded = rig.bucket.lock().unwrap().clone();
    rig.trim();
    let job = rig.asked(FETCH_VIDEO).unwrap();
    rig.act(EditorAction::StopCopyTrim(rig.id()));
    assert!(rig.dial.sent().contains(&ToAddon::Cancel { job }), "the add-on's job is cancelled");
    let id = rig.id();
    rig.stage.until("the job to end", |app| app.trims.line(&app.addons, id, 0.0).is_none());
    assert!(!rig.entry.video_path.exists(), "no video on this PC");
    assert_eq!(*rig.bucket.lock().unwrap(), uploaded, "the copy as it was");
    let sidecar = read_entry(&rig.entry.video_path).map(|entry| entry.sidecar);
    assert!(sidecar.is_err(), "the clip is still only on its copy");
    assert_eq!(rig.toasts(), [], "a stop the user asked for says nothing");
    assert_eq!(rig.times_asked(UPLOAD_EDITED), 0);
}

/// A failure keeps the copy: a fetch that fails says why on the line and "Try again" fetches
/// again; an upload that fails leaves the cut clip on this PC and the copy untrimmed, and
/// "Try again" asks for the upload again.
#[test]
fn a_failure_keeps_the_copy_and_try_again_runs_the_failed_step() {
    let mut rig = rig("copy-trim-fails");
    let uploaded = rig.bucket.lock().unwrap().clone();
    rig.trim();
    let job = rig.asked(FETCH_VIDEO).unwrap();
    let unreachable = "The cloud storage cannot be reached. Check the connection and try again.";
    rig.dial.push(FromAddon::Failed { job, sentence: unreachable.to_owned() });
    rig.stage.harness.run();
    assert_eq!(rig.line(), Some((unreachable.to_owned(), JobState::Failed)));
    assert_eq!(rig.badge(), None, "a failure's words are the card's warning, not a badge");
    assert!(!rig.entry.video_path.exists());
    assert_eq!(rig.toasts(), [], "the line says it; no toast beside it");

    rig.act(EditorAction::CopyTrimAgain(rig.id()));
    assert_eq!(rig.times_asked(FETCH_VIDEO), 2, "the fetch runs again");
    rig.fetched();
    let refused = "The cloud storage refused the access.";
    let failed = rig.slot(Phase::Failed, refused);
    rig.slots(failed);
    assert_eq!(rig.line(), Some((refused.to_owned(), JobState::Failed)));
    assert_eq!(*rig.bucket.lock().unwrap(), uploaded, "the copy is still the untrimmed clip");
    assert!(rig.entry.video_path.exists(), "the cut clip stays on this PC");
    assert_eq!(rig.times_asked(REMOVE_FROM_PC), 0);

    rig.act(EditorAction::CopyTrimAgain(rig.id()));
    assert_eq!(rig.times_asked(UPLOAD_EDITED), 2, "the upload is asked for again");
    rig.act(EditorAction::StopCopyTrim(rig.id()));
    assert_eq!(rig.asked(STOP_UPLOAD).is_some(), rig.line().is_none(), "stopped and gone");
    let said = "The trimmed clip stays on this PC. Its copy in the cloud is still untrimmed.";
    assert_eq!(rig.toasts(), [(Severity::Info, said.to_owned())]);
    assert_eq!(*rig.bucket.lock().unwrap(), uploaded);
}
