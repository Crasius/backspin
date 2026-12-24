//! Moving clips from one storage place to another on Settings, Storage, against add-ons in memory
//! that change the clips' real files as the shipped ones do ([`Yard`]): S3 to Backspin Cloud with
//! the delete, Backspin Cloud to the NAS without; the app gone after each step and before each
//! step's effect, then started again; a full place, a clip that fails, places that fail, Stop, a
//! game, a place that ends. What the clips' files say and what the places hold are two things
//! ([`Yard::there`]), as with the shipped add-ons: `faults` has the moves where they differ, and
//! those that something disturbs. After every change an add-on makes, the clip has its video or an
//! object in a place ([`Yard::act`]). With `BSP_SHOTS` set, the card in its states.

mod faults;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_addon::message::slot::{Phase, Tone};
use bsp_addon::message::status::{Activity, Space, Status};
use bsp_addon::message::{ClipSlot, FromAddon, Outcome, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_model::stats::RecorderState;
use bsp_store::addons::Discovered;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_entry, read_listed};
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::recorder::buffering;
use super::{Clip, Stage, World};
use crate::app::addons::fake::FakeDial;
use crate::app::addons::link::{Addon, Deliver, Dial, LinkState, Wire};
use crate::app::nav::{Page, Section};
use crate::app::parts::AddonParts;

const S3: &str = "cloud-s3";
const SHARE: &str = "share";
const CLOUD: &str = "backspin-cloud";
const S3_NAME: &str = "Cloud storage (S3)";
const SHARE_NAME: &str = "Network share (NAS)";
const START: &str = "Start moving the clips";
const STOP: &str = "Stop moving clips";
const GO_ON: &str = "Continue: move clips";
const GB: u64 = 1_000_000_000;

fn manifest(id: &str) -> Manifest {
    serde_json::from_str(match id {
        SHARE => include_str!("../../../../addon-share/addon.json"),
        CLOUD => include_str!("../../../../addon-backspin-cloud/addon.json"),
        _ => include_str!("../../../../addon-cloud-s3/addon.json"),
    })
    .unwrap()
}

/// What an action on clip `n` at a place is, as the log has it: `cloud-s3 fetch_video 1`.
fn at(place: &str, action: &str, n: u128) -> String {
    format!("{place} {action} {n}")
}

/// How the add-ons behave beside doing what they are asked.
#[derive(Default)]
struct Mood {
    /// These actions fail with the sentence.
    fails: BTreeMap<String, &'static str>,
    /// This action starts and does not end.
    hangs: Option<String>,
    /// The app is gone at this action: its effect came (`true`) or not, its answer never does.
    cut: Option<(usize, bool)>,
}

/// The add-ons, the clips they hold and what was asked of them.
struct Yard {
    clips: Mutex<BTreeMap<String, (u128, ClipEntry)>>,
    /// The objects in the places, by place and clip, whatever the clips' files say of them.
    there: Mutex<BTreeSet<(String, u128)>>,
    log: Mutex<Vec<String>>,
    mood: Mutex<Mood>,
    held: Mutex<Option<(u64, String)>>,
}

impl Yard {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            clips: Mutex::default(),
            there: Mutex::default(),
            log: Mutex::default(),
            mood: Mutex::default(),
            held: Mutex::default(),
        })
    }

    /// Clip `n` with a checked copy at `place`, its video on this PC only when it `is_here`.
    fn clip(&self, world: &World, n: u128, place: &str, is_here: bool) {
        let entry = Clip::new(n).write(&world.scratch.paths());
        record(&entry, place, true);
        self.there.lock().unwrap().insert((place.to_owned(), n));
        if !is_here {
            std::fs::remove_file(&entry.video_path).unwrap();
        }
        self.clips.lock().unwrap().insert(entry.id.to_string(), (n, entry));
    }

    fn mood(&self) -> MutexGuard<'_, Mood> {
        self.mood.lock().unwrap()
    }

    fn entry(&self, n: u128) -> ClipEntry {
        let clips = self.clips.lock().unwrap();
        clips.values().find(|(held, _)| *held == n).unwrap().1.clone()
    }

    /// The clip `n` as its files are now: whether its video is here, and the places with a
    /// checked copy.
    fn state(&self, n: u128) -> (bool, Vec<String>) {
        let entry = self.entry(n);
        let now = read_listed(&entry.video_path).unwrap();
        let copies = now.sidecar.copies.iter().filter(|copy| copy.stands_for_video);
        (entry.video_path.exists(), copies.map(|copy| copy.addon.as_str().to_owned()).collect())
    }

    /// Whether `place` holds an object of clip `n`.
    fn has(&self, place: &str, n: u128) -> bool {
        self.there.lock().unwrap().contains(&(place.to_owned(), n))
    }

    /// What was asked since the last call.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    /// The effect of `action` at `place` on the disk and there, as the shipped add-ons have it, and
    /// what it did.
    fn act(&self, place: &str, action: &str, clip: &str) -> Outcome {
        let (n, entry) = self.clips.lock().unwrap().get(clip).unwrap().clone();
        let addon = AddonId::new(place).unwrap();
        let object = (place.to_owned(), n);
        let mut outcome = Outcome::Changed;
        match action {
            CHECK_COPY if self.has(place, n) => outcome = Outcome::Nothing,
            CHECK_COPY => {
                record(&entry, place, false);
                outcome = Outcome::NotThere;
            }
            FETCH_VIDEO => {
                assert!(self.has(place, n), "a fetch without a copy");
                std::fs::write(&entry.video_path, super::clips::VIDEO).unwrap();
                let file = std::fs::File::options().write(true).open(&entry.video_path).unwrap();
                let since = u64::try_from(entry.modified.as_unix_millis()).unwrap();
                let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(since);
                file.set_modified(at).unwrap();
            }
            UPLOAD_NOW => {
                self.there.lock().unwrap().insert(object);
                record(&read_entry(&entry.video_path).unwrap(), place, true);
            }
            DELETE_REMOTE => {
                self.there.lock().unwrap().remove(&object);
                let gone = CopyPatch::Remove { addon, target: "main".to_owned() };
                patch_copy(&entry.sidecar_path, entry.id, &gone).unwrap();
            }
            REMOVE_FROM_PC => {
                assert!(self.has(place, n), "a removal without a copy");
                std::fs::remove_file(&entry.video_path).unwrap();
            }
            other => panic!("the move asked for {other}"),
        }
        let is_there = self.there.lock().unwrap().iter().any(|(_, held)| *held == n);
        assert!(self.state(n).0 || is_there, "clip {n} is lost after {place} {action}");
        outcome
    }

    fn answer(&self, place: &'static str, message: &ToAddon) -> Vec<FromAddon> {
        match message {
            ToAddon::Hello { .. } => vec![FromAddon::Welcome {
                contract: bsp_addon::CONTRACT,
                manifest: Box::new(manifest(place)),
            }],
            ToAddon::Invoke { job, action, clip: Some(clip), .. } => {
                self.invoked(place, *job, action, clip)
            }
            ToAddon::Cancel { job } => {
                let held = self.held.lock().unwrap().take_if(|(held, _)| held == job);
                held.map(|_| failed(*job, "The download was stopped.")).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn invoked(&self, place: &str, job: u64, action: &str, clip: &str) -> Vec<FromAddon> {
        let n = self.clips.lock().unwrap().get(clip).unwrap().0;
        let what = at(place, action, n);
        let mut log = self.log.lock().unwrap();
        log.push(what.clone());
        let count = log.len();
        drop(log);
        let mood = self.mood();
        let is_upload = action == UPLOAD_NOW;
        let slots = |phase, words: &str| {
            let slot = ClipSlot::upload(clip.to_owned(), phase, words.to_owned(), Tone::Neutral);
            FromAddon::Slots(vec![slot])
        };
        if action == STOP_UPLOAD {
            return vec![done(job, Outcome::Nothing), FromAddon::Slots(Vec::new())];
        }
        if let Some(why) = mood.fails.get(&what) {
            return if is_upload {
                vec![done(job, Outcome::Nothing), slots(Phase::Failed, why)]
            } else {
                vec![failed(job, why)]
            };
        }
        if mood.hangs.as_ref() == Some(&what) {
            *self.held.lock().unwrap() = Some((job, what));
            return if is_upload {
                vec![done(job, Outcome::Nothing), slots(Phase::Going, "Copying")]
            } else {
                Vec::new()
            };
        }
        let cut = mood.cut;
        drop(mood);
        if let Some((_, has_effect)) = cut.filter(|(at, _)| count >= *at) {
            if has_effect && count == cut.unwrap().0 {
                self.act(place, action, clip);
            }
            return Vec::new();
        }
        if is_upload {
            // The job answers before the upload runs: queued, then done.
            let queued = slots(Phase::Queued, "Queued");
            self.act(place, action, clip);
            let changed = FromAddon::ClipChanged { clip: clip.to_owned() };
            return vec![done(job, Outcome::Nothing), queued, changed, slots(Phase::Done, "Up")];
        }
        let outcome = self.act(place, action, clip);
        let changed = FromAddon::ClipChanged { clip: clip.to_owned() };
        vec![done(job, outcome), changed]
    }
}

fn done(job: u64, outcome: Outcome) -> FromAddon {
    FromAddon::Done { job, outcome, sentence: None }
}

fn failed(job: u64, why: &str) -> FromAddon {
    FromAddon::Failed { job, sentence: why.to_owned() }
}

/// Records a copy of the video of `entry` at `place` in the clip's files, one that `stands` for the
/// video or not.
fn record(entry: &ClipEntry, place: &str, stands: bool) {
    let copy = ClipCopy {
        addon: AddonId::new(place).unwrap(),
        label: place.to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: stands,
        plays: true,
        detail: serde_json::Value::Null,
    };
    patch_copy(&entry.sidecar_path, entry.id, &CopyPatch::Record(copy)).unwrap();
}

struct Dials(Vec<(&'static str, Arc<FakeDial>)>);

impl Dial for Dials {
    fn dial(&self, addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, String> {
        self.of(&addon.id).dial(addon, deliver)
    }
}

impl Dials {
    fn of(&self, id: &str) -> &FakeDial {
        &self.0.iter().find(|(held, _)| *held == id).unwrap().1
    }
}

/// The app on `world` with the places `on` of `yard`, on Settings, Storage.
fn start(world: World, yard: &Arc<Yard>, on: &[&'static str]) -> (Stage, Arc<Dials>) {
    let dial = |id: &'static str| {
        let yard = Arc::clone(yard);
        (id, FakeDial::new(Arc::new(move |message: &ToAddon| yard.answer(id, message))))
    };
    let dials = Arc::new(Dials(on.iter().map(|id| dial(id)).collect()));
    let folder = |id: &str| PathBuf::from(format!(r"C:\nowhere\addons\{id}"));
    let found = on.iter().map(|id| Discovered { folder: folder(id), manifest: Ok(manifest(id)) });
    let mut parts = world.parts();
    parts.addons = AddonParts { found: found.collect(), dial: Arc::clone(&dials) as _ };
    let mut stage = world.start_with(parts);
    for id in on {
        until_ready(&mut stage, id);
    }
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.settle();
    stage.open(Page::Settings(Section::Storage));
    (stage, dials)
}

fn until_ready(stage: &mut Stage, id: &str) {
    stage.until("the place to be ready", |app| {
        app.addons.link(id).is_some_and(|link| link.state() == LinkState::Ready)
    });
}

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

fn press(stage: &mut Stage, button: &str) {
    stage.until_drawn(button, |stage| {
        stage.harness.query_by_role_and_label(Role::Button, button).is_some()
    });
    stage.harness.get_by_role_and_label(Role::Button, button).click();
    stage.harness.step();
}

fn has(stage: &Stage, words: &str) -> bool {
    stage.harness.query_all_by_label_contains(words).next().is_some()
}

fn until_says(stage: &mut Stage, words: &str) {
    stage.until_drawn(words, |stage| has(stage, words));
}

fn delete_copies(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::RadioButton, "Delete").click();
    stage.settle();
}

/// Starts the move that deletes: Start, then the question's yes.
fn start_and_delete(stage: &mut Stage) {
    delete_copies(stage);
    press(stage, START);
    press(stage, "Move and delete");
}

fn moved_from(yard: &Yard, n: u128) -> Vec<String> {
    let entry = read_listed(&yard.entry(n).video_path).unwrap();
    entry.sidecar.moved_from.iter().map(|id| id.as_str().to_owned()).collect()
}

const DELETING: [&str; 5] = [
    "cloud-s3 fetch_video 1",
    "backspin-cloud upload_now 1",
    "backspin-cloud check_copy 1",
    "cloud-s3 delete_remote 1",
    "backspin-cloud remove_from_pc 1",
];

#[test]
fn clips_go_from_s3_to_backspin_cloud_and_leave_s3_once_they_are_checked() {
    let (world, yard) = (world("moving-s3-cloud", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 2, S3, false);
    yard.clip(&world, 1, S3, true);
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    let space = Space { used: 0, limit: 250 * GB, full: false };
    let status = Status { activity: Activity::Waiting, space: Some(space), ..Status::default() };
    dials.of(CLOUD).push(FromAddon::Status(status));
    stage.settle();
    assert!(has(&stage, "Copies in Cloud storage (S3)") && has(&stage, "2 clips, 32\u{a0}B"));
    assert!(stage.harness.query_by_label_contains("add-on").is_none(), "the user reads of places");
    stage.audit("the plan of a move");
    delete_copies(&mut stage);
    press(&mut stage, START);
    stage.settle();
    assert!(has(&stage, "is deleted for good") && yard.asked().is_empty(), "it asks first");
    press(&mut stage, "Cancel");
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    press(&mut stage, START);
    press(&mut stage, "Move and delete");
    until_says(&mut stage, "Every clip is moved.");
    stage.settle();
    // Oldest first; the video that was on this PC is neither fetched nor removed.
    let first = [
        at(S3, FETCH_VIDEO, 2),
        at(CLOUD, UPLOAD_NOW, 2),
        at(CLOUD, CHECK_COPY, 2),
        at(S3, DELETE_REMOTE, 2),
        at(CLOUD, REMOVE_FROM_PC, 2),
        at(CLOUD, UPLOAD_NOW, 1),
        at(CLOUD, CHECK_COPY, 1),
        at(S3, DELETE_REMOTE, 1),
    ];
    assert_eq!(yard.asked(), first);
    assert_eq!(yard.state(1), (true, vec![CLOUD.to_owned()]));
    assert_eq!(yard.state(2), (false, vec![CLOUD.to_owned()]));
    assert_eq!((moved_from(&yard, 1), moved_from(&yard, 2)), (vec![S3.into()], vec![S3.into()]));
    assert!(has(&stage, "2 of 2 clips moved"));
    stage.audit("a move that ended");
    press(&mut stage, "Close the move");
    until_says(&mut stage, "No clips to move from");
}

#[test]
fn clips_go_from_backspin_cloud_to_the_nas_and_both_keep_them() {
    let (world, yard) = (world("moving-cloud-nas", &[SHARE, CLOUD]), Yard::new());
    yard.clip(&world, 1, CLOUD, false);
    let (mut stage, _) = start(world, &yard, &[SHARE, CLOUD]);
    assert!(has(&stage, "Network share (NAS) doesn't say how much space it has."));
    press(&mut stage, START);
    until_says(&mut stage, "Every clip is moved.");
    stage.settle();
    let steps = [at(CLOUD, FETCH_VIDEO, 1), at(SHARE, UPLOAD_NOW, 1), at(SHARE, REMOVE_FROM_PC, 1)];
    assert_eq!(yard.asked(), steps);
    let (is_here, mut places) = yard.state(1);
    places.sort();
    assert_eq!((is_here, places), (false, vec![CLOUD.to_owned(), SHARE.to_owned()]));
    assert_eq!(moved_from(&yard, 1), [""; 0]);
}

/// The app goes at each step, its effect on the disk or not, and starts again: the move goes on by
/// itself, does no step twice whose effect came but the check, whose answer went with the app, and
/// ends as one that was never cut off.
#[test]
fn a_move_goes_on_after_the_app_was_gone_at_any_step() {
    for cut in 1..=DELETING.len() {
        for has_effect in [true, false] {
            let name = format!("moving-cut-{cut}-{has_effect}");
            let (world, yard) = (world(&name, &[S3, CLOUD]), Yard::new());
            yard.clip(&world, 1, S3, false);
            yard.mood().cut = Some((cut, has_effect));
            let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
            start_and_delete(&mut stage);
            stage.until_outside("the cut", || yard.log.lock().unwrap().len() >= cut);
            let world = stage.into_world();
            assert_eq!(yard.asked(), DELETING[..cut]);
            *yard.mood() = Mood::default();

            let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
            until_says(&mut stage, "Every clip is moved.");
            stage.settle();
            let next = if has_effect { cut } else { cut - 1 };
            let is_delete = DELETING.get(next).is_some_and(|step| step.contains(DELETE_REMOTE));
            let rest = if is_delete { next - 1 } else { next };
            assert_eq!(yard.asked(), DELETING[rest..], "{name}");
            assert_eq!(yard.state(1), (false, vec![CLOUD.to_owned()]), "{name}");
            assert!(has(&stage, "1 of 1 clip moved"), "{name}");
        }
    }
}

#[test]
fn a_place_without_the_room_takes_no_move() {
    let (world, yard) = (world("moving-full", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    let status = |used| Status {
        activity: Activity::Waiting,
        space: Some(Space { used, limit: 250 * GB, full: false }),
        ..Status::default()
    };
    dials.of(CLOUD).push(FromAddon::Status(status(250 * GB - 10)));
    let little = "Too little space: Backspin Cloud has 10\u{a0}B free, and this needs 16\u{a0}B.";
    until_says(&mut stage, little);
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::Button, START).is_none());

    // It fills up after the start: the move holds before it fetches the clip.
    dials.of(CLOUD).push(FromAddon::Status(status(0)));
    stage.settle();
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 1));
    press(&mut stage, START);
    stage.until_outside("the fetch", || yard.held.lock().unwrap().is_some());
    stage.world.recorder.set_status(buffering(), Vec::new());
    until_says(&mut stage, "Waits while a game runs.");
    dials.of(CLOUD).push(FromAddon::Status(status(250 * GB)));
    yard.mood().hangs = None;
    yard.asked();
    stage.world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    until_says(&mut stage, "Backspin Cloud has 0\u{a0}B free, and the next clip needs 16\u{a0}B.");
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    dials.of(CLOUD).push(FromAddon::Status(status(0)));
    press(&mut stage, GO_ON);
    until_says(&mut stage, "Every clip is moved.");
}

/// A clip that fails leaves no fetched video behind, its reason shows, and the next one goes on;
/// "Try again" moves it.
#[test]
fn a_clip_that_fails_does_not_end_the_move() {
    let (world, yard) = (world("moving-failed", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.clip(&world, 2, S3, false);
    yard.mood().fails.insert(at(CLOUD, UPLOAD_NOW, 2), "Backspin Cloud refused the file.");
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    start_and_delete(&mut stage);
    until_says(&mut stage, "1 clip was not moved.");
    stage.settle();
    assert!(has(&stage, "\u{201c}Round 2\u{201d}: Backspin Cloud refused the file."));
    assert!(has(&stage, "1 of 2 clips moved"));
    let asked = yard.asked();
    let second = [at(S3, FETCH_VIDEO, 2), at(CLOUD, UPLOAD_NOW, 2), at(S3, REMOVE_FROM_PC, 2)];
    assert_eq!(asked[..3], second);
    assert_eq!(asked[3..], DELETING);
    assert_eq!(yard.state(2), (false, vec![S3.to_owned()]), "as it was");
    assert_eq!(moved_from(&yard, 2), [""; 0]);
    stage.audit("a move with a failed clip");
    yard.mood().fails.clear();
    press(&mut stage, "Try again: move clips");
    until_says(&mut stage, "Every clip is moved.");
    assert_eq!(yard.state(2), (false, vec![CLOUD.to_owned()]));
}

#[test]
fn three_failures_in_a_row_hold_the_move_until_the_user_goes_on() {
    let (world, yard) = (world("moving-held", &[S3, CLOUD]), Yard::new());
    for n in 1..=4 {
        yard.clip(&world, n, S3, false);
        yard.mood().fails.insert(at(S3, FETCH_VIDEO, n), "The bucket did not answer.");
    }
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    press(&mut stage, START);
    until_says(&mut stage, "3 clips in a row were not moved. The bucket did not answer.");
    stage.settle();
    assert_eq!(yard.asked().len(), 3, "the fourth is not tried");
    yard.mood().fails.clear();
    press(&mut stage, GO_ON);
    until_says(&mut stage, "Every clip is moved.");
    assert!((1..=4).all(|n| yard.state(n).1.len() == 2));
}

/// A delete that fails twice fails the clip: both places hold it, and its fetched video is gone.
#[test]
fn a_delete_that_fails_leaves_both_copies() {
    let (world, yard) = (world("moving-delete", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().fails.insert(at(S3, DELETE_REMOTE, 1), "The key may not delete.");
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    start_and_delete(&mut stage);
    until_says(&mut stage, "The key may not delete.");
    stage.settle();
    let deletes = yard.asked().iter().filter(|asked| asked.contains(DELETE_REMOTE)).count();
    assert_eq!(deletes, 2);
    let (is_here, copies) = yard.state(1);
    assert_eq!((is_here, copies.len()), (false, 2));
    assert_eq!(moved_from(&yard, 1), [""; 0], "S3 keeps its copy, so its own rules hold again");
}

/// Stop while the video is fetched and while it uploads: the clip is as it was, and "Continue"
/// moves it.
#[test]
fn stop_puts_the_clip_away_and_continue_goes_on() {
    for (name, hang) in [("fetch", at(S3, FETCH_VIDEO, 1)), ("upload", at(CLOUD, UPLOAD_NOW, 1))] {
        let world = world(&format!("moving-stop-{name}"), &[S3, CLOUD]);
        let yard = Yard::new();
        yard.clip(&world, 1, S3, false);
        yard.mood().hangs = Some(hang);
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        start_and_delete(&mut stage);
        stage.until_outside("the step", || yard.held.lock().unwrap().is_some());
        press(&mut stage, STOP);
        until_says(&mut stage, "Stopped. The clips that are left stay where they are.");
        stage.settle();
        assert_eq!(yard.state(1), (false, vec![S3.to_owned()]), "{name}");
        assert!(!yard.asked().contains(&at(S3, DELETE_REMOTE, 1)), "{name}");
        let world = stage.into_world();
        *yard.mood() = Mood::default();

        // A stopped move does not go on by itself, not after a restart either.
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        assert_eq!(yard.asked(), [""; 0], "{name}");
        press(&mut stage, GO_ON);
        until_says(&mut stage, "Every clip is moved.");
        assert_eq!(yard.state(1), (false, vec![CLOUD.to_owned()]), "{name}");
    }
}

/// A game that starts while a clip uploads: the upload stops, nothing is asked while it runs, and
/// the move goes on after it.
#[test]
fn a_game_interrupts_the_move() {
    let (world, yard) = (world("moving-game", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    start_and_delete(&mut stage);
    stage.until_outside("the upload", || yard.held.lock().unwrap().is_some());
    stage.world.recorder.set_status(buffering(), Vec::new());
    until_says(&mut stage, "Waits while a game runs.");
    stage.settle();
    let steps = [at(S3, FETCH_VIDEO, 1), at(CLOUD, UPLOAD_NOW, 1), at(CLOUD, STOP_UPLOAD, 1)];
    assert_eq!(yard.asked(), steps);
    yard.mood().hangs = None;
    stage.world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    until_says(&mut stage, "Every clip is moved.");
    assert_eq!(yard.asked(), DELETING[1..]);
}

/// A place that ends under the move: the clip does not fail, the card offers the way out.
#[test]
fn a_place_that_ends_is_waited_for() {
    let (world, yard) = (world("moving-ended", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    start_and_delete(&mut stage);
    stage.until_outside("the upload", || yard.held.lock().unwrap().is_some());
    dials.of(CLOUD).kill();
    until_says(&mut stage, "Backspin Cloud stopped.");
    yard.mood().hangs = None;
    yard.asked();
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    stage.until("the link to end", |app| {
        app.addons.link(CLOUD).is_some_and(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    let again = "Start again Backspin Cloud";
    let button = stage.harness.query_all_by_role_and_label(Role::Button, again).last();
    button.unwrap().click();
    until_says(&mut stage, "Every clip is moved.");
    assert_eq!(yard.asked(), DELETING[1..]);
}

/// A clip on its way is not trimmed or re-encoded meanwhile.
#[test]
fn the_clip_on_its_way_belongs_to_the_move() {
    let (world, yard) = (world("moving-holds", &[S3, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.clip(&world, 2, S3, false);
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 2));
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    press(&mut stage, START);
    stage.until_outside("the fetch", || yard.held.lock().unwrap().is_some());
    let app = stage.harness.state();
    let holds = |n| crate::app::addons::moving::holds(app, ClipId::from_u128(n));
    assert_eq!((holds(1), holds(2)), (false, true));
}

const LOOKS: [(Theme, &str); 2] = [(Theme::Dark, "dark"), (Theme::Light, "light")];

fn shoot(stage: &mut Stage, name: &str) {
    for (size, window) in [(vec2(720.0, 480.0), "small"), (Vec2::new(1440.0, 900.0), "normal")] {
        stage.harness.set_size(size);
        for (theme, look) in LOOKS {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            let title = stage.harness.query_by_role_and_label(Role::Label, "Move clips");
            title.unwrap().scroll_to_me();
            stage.settle();
            shots::save(&mut stage.harness, &format!("{name}-{look}-{window}")).unwrap();
        }
    }
}

/// The card in its states (`BSP_SHOTS`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_moving_shots() {
    if !super::shots_on() {
        return;
    }
    let (world, yard) = (world("moving-shots", &[S3, SHARE, CLOUD]), Yard::new());
    for n in 1..=4 {
        yard.clip(&world, n, S3, false);
    }
    let (mut stage, dials) = start(world, &yard, &[S3, SHARE, CLOUD]);
    let space = |used| Status {
        activity: Activity::Waiting,
        space: Some(Space { used, limit: 250 * GB, full: false }),
        ..Status::default()
    };
    dials.of(CLOUD).push(FromAddon::Status(space(120 * GB)));
    shoot(&mut stage, "move-plan");
    delete_copies(&mut stage);
    shoot(&mut stage, "move-plan-delete");
    let mut no_right = Status { activity: Activity::Waiting, ..Status::default() };
    no_right.can_delete = Some(false);
    dials.of(S3).push(FromAddon::Status(no_right.clone()));
    shoot(&mut stage, "move-no-right");
    no_right.can_delete = Some(true);
    dials.of(S3).push(FromAddon::Status(no_right));
    record(&yard.entry(1), CLOUD, true);
    stage.harness.state_mut().library.put(read_listed(&yard.entry(1).video_path).unwrap());
    shoot(&mut stage, "move-recorded");
    dials.of(CLOUD).push(FromAddon::Status(space(250 * GB)));
    shoot(&mut stage, "move-too-full");
    dials.of(CLOUD).push(FromAddon::Status(space(0)));
    stage.settle();
    press(&mut stage, START);
    shoot(&mut stage, "move-question");
    yard.mood().fails.insert(at(CLOUD, UPLOAD_NOW, 4), "Backspin Cloud refused the file.");
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 2));
    press(&mut stage, "Move and delete");
    stage.until_outside("the upload", || yard.held.lock().unwrap().is_some());
    shoot(&mut stage, "move-going");
    dials.of(CLOUD).kill();
    until_says(&mut stage, "Backspin Cloud stopped.");
    shoot(&mut stage, "move-place-ended");
    stage.world.recorder.set_status(buffering(), Vec::new());
    until_says(&mut stage, "Waits while a game runs.");
    shoot(&mut stage, "move-game");
    yard.mood().hangs = None;
    stage.world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    until_says(&mut stage, "Backspin Cloud stopped.");
    let again = "Start again Backspin Cloud";
    stage.harness.query_all_by_role_and_label(Role::Button, again).last().unwrap().click();
    yard.mood().fails.insert(at(CLOUD, CHECK_COPY, 1), "You are offline.");
    until_says(&mut stage, "did not say whether it has the clip");
    shoot(&mut stage, "move-unanswered");
    yard.mood().fails.remove(&at(CLOUD, CHECK_COPY, 1));
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    until_says(&mut stage, "Copying");
    dials.of(S3).kill();
    press(&mut stage, STOP);
    until_says(&mut stage, "Fetched for the move");
    shoot(&mut stage, "move-left");
    stage.harness.query_all_by_role_and_label(Role::Button, "Try again: move clips").last();
}

#[test]
fn the_nas_is_offered_as_a_place_by_its_name() {
    let (world, yard) = (world("moving-names", &[S3, SHARE, CLOUD]), Yard::new());
    yard.clip(&world, 1, S3, true);
    let (mut stage, _) = start(world, &yard, &[S3, SHARE, CLOUD]);
    stage.harness.get_by_role_and_label(Role::ComboBox, "To").click();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, SHARE_NAME).click();
    stage.settle();
    delete_copies(&mut stage);
    assert!(has(&stage, "Once Network share (NAS) has a checked copy."));
}
