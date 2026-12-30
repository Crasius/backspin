//! The add-ons in memory of the moves' walkthroughs ([`Yard`]), which change the clips' real files as
//! the shipped ones do, the app on them ([`start`]), and what a user does at the window.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use backspin_contract::link::AddonState;
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_ipc::storage::message::slot::{Phase, Tone};
use bsp_ipc::storage::message::{ClipSlot, FromStorage, Outcome, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::stats::RecorderState;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_entry, read_listed};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::PickedFolder;

use crate::app::Parts;
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::{Deliver, Dial, LinkState, Wire};
use crate::app::addons::{Standing, Storage};
use crate::app::host::fake::FakeHost;
use crate::app::nav::Page;
use crate::app::parts::AddonParts;
use crate::app::walkthrough::{Clip, Stage, World, clips};

pub const S3: &str = "cloud-s3";
pub const SHARE: &str = "share";
pub const CLOUD: &str = "backspin-cloud";
pub const CLOUD_NAME: &str = "Backspin Cloud";
pub const SHARE_NAME: &str = "Network (NAS)";
pub const THIS_PC: &str = "This PC";
pub const OPEN: &str = "Move clips\u{2026}";
pub const STOP: &str = "Stop moving clips";
pub const STOP_COPY: &str = "Stop copying clips";
pub const GO_ON: &str = "Continue: move clips";
pub const GO_ON_COPY: &str = "Continue: copy clips";
pub const MOVED: &str = "All clips are moved.";
pub const COPIED: &str = "All clips are copied.";
pub const STOPPED: &str = "Stopped. The clips that are left stay where they are.";
pub const GB: u64 = 1_000_000_000;

/// The storage `id`, which is on, as the shipped one is named.
pub fn addon(id: &str) -> AddonState {
    match id {
        SHARE => fake::share(id),
        CLOUD => fake::addon(id, CLOUD_NAME, (CLOUD_NAME, "cloud")),
        _ => fake::addon(id, "Private Cloud", ("Private Cloud", "cloud")),
    }
}

/// What an action on clip `n` at a place is, as the log has it: `cloud-s3 fetch_video 1`.
pub fn at(place: &str, action: &str, n: u128) -> String {
    format!("{place} {action} {n}")
}

/// How the add-ons behave beside doing what they are asked.
#[derive(Default)]
pub struct Mood {
    /// These actions fail with the sentence.
    pub fails: BTreeMap<String, &'static str>,
    /// This action starts and does not end.
    pub hangs: Option<String>,
    /// The app is gone at this action: its effect came (`true`) or not, its answer never does.
    pub cut: Option<(usize, bool)>,
}

/// The add-ons, the clips they hold and what was asked of them.
pub struct Yard {
    /// The library of the clips, from the first one that is put there.
    library: OnceLock<Arc<Catalogue>>,
    pub clips: Mutex<BTreeMap<String, (u128, ClipEntry)>>,
    /// The objects in the places, by place and clip, whatever the clips' files say of them.
    pub there: Mutex<BTreeSet<(String, u128)>>,
    pub log: Mutex<Vec<String>>,
    pub mood: Mutex<Mood>,
    pub held: Mutex<Option<(u64, String)>>,
    /// The places that are switched off as the app starts.
    pub off: Mutex<Vec<&'static str>>,
    /// Those that are on and were never set up.
    pub unset: Mutex<Vec<&'static str>>,
}

impl Yard {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            library: OnceLock::new(),
            clips: Mutex::default(),
            there: Mutex::default(),
            log: Mutex::default(),
            mood: Mutex::default(),
            held: Mutex::default(),
            off: Mutex::default(),
            unset: Mutex::default(),
        })
    }

    /// Clip `n` with a checked copy at `place`, its video on this PC only when it `is_here`.
    pub fn clip(&self, world: &World, n: u128, place: &str, is_here: bool) {
        self.put(world, n, &Clip::new(n), place, is_here);
    }

    /// [`Self::clip`] with another `clip`.
    pub fn put(&self, world: &World, n: u128, clip: &Clip, place: &str, is_here: bool) {
        self.library.get_or_init(|| world.library());
        let entry = clip.write(&world.scratch.paths());
        self.record(&entry, place, true);
        self.there.lock().unwrap().insert((place.to_owned(), n));
        if !is_here {
            std::fs::remove_file(&entry.video_path).unwrap();
        }
        self.clips.lock().unwrap().insert(entry.id.to_string(), (n, entry));
    }

    /// Records a copy of the video of `entry` at `place` in the clip's files, one that `stands` for the
    /// video or not.
    pub fn record(&self, entry: &ClipEntry, place: &str, stands: bool) {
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
        patch_copy(&self.library(), &entry.sidecar_path, entry.id, &CopyPatch::Record(copy))
            .unwrap();
    }

    fn library(&self) -> Arc<Catalogue> {
        self.library.get().expect("a clip was put there").clone()
    }

    pub fn mood(&self) -> MutexGuard<'_, Mood> {
        self.mood.lock().unwrap()
    }

    pub fn entry(&self, n: u128) -> ClipEntry {
        let clips = self.clips.lock().unwrap();
        clips.values().find(|(held, _)| *held == n).unwrap().1.clone()
    }

    /// The clip `n` as its files are now: whether its video is here, and the places with a
    /// checked copy.
    pub fn state(&self, n: u128) -> (bool, Vec<String>) {
        let entry = self.entry(n);
        let now = read_listed(&entry.video_path).unwrap();
        let copies = now.sidecar.copies.iter().filter(|copy| copy.stands_for_video);
        (entry.video_path.exists(), copies.map(|copy| copy.addon.as_str().to_owned()).collect())
    }

    /// Whether `place` holds an object of clip `n`.
    pub fn has(&self, place: &str, n: u128) -> bool {
        self.there.lock().unwrap().contains(&(place.to_owned(), n))
    }

    /// What was asked since the last call.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    /// The effect of `action` at `place` on the disk and there, as the shipped add-ons have it, and
    /// what it did.
    pub fn act(&self, place: &str, action: &str, clip: &str) -> Outcome {
        let (n, entry) = self.clips.lock().unwrap().get(clip).unwrap().clone();
        let addon = AddonId::new(place).unwrap();
        let object = (place.to_owned(), n);
        let mut outcome = Outcome::Changed;
        match action {
            CHECK_COPY if self.has(place, n) => outcome = Outcome::Nothing,
            CHECK_COPY => {
                self.record(&entry, place, false);
                outcome = Outcome::NotThere;
            }
            FETCH_VIDEO => {
                assert!(self.has(place, n), "a fetch without a copy");
                std::fs::write(&entry.video_path, clips::VIDEO).unwrap();
                let file = std::fs::File::options().write(true).open(&entry.video_path).unwrap();
                file.set_len(entry.size.as_bytes()).unwrap();
                let since = u64::try_from(entry.modified.as_unix_millis()).unwrap();
                let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(since);
                file.set_modified(at).unwrap();
            }
            UPLOAD_NOW => {
                self.there.lock().unwrap().insert(object);
                self.record(&read_entry(&entry.video_path).unwrap(), place, true);
            }
            DELETE_REMOTE => {
                self.there.lock().unwrap().remove(&object);
                let copies = read_listed(&entry.video_path).unwrap().sidecar.copies;
                if let Some(was) = copies.into_iter().find(|copy| copy.addon == addon) {
                    let gone = CopyPatch::Remove { was };
                    patch_copy(&self.library(), &entry.sidecar_path, entry.id, &gone).unwrap();
                }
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

    pub fn answer(&self, place: &'static str, message: &ToStorage) -> Vec<FromStorage> {
        match message {
            ToStorage::Hello { .. } => fake::hello(place),
            ToStorage::Invoke { job, action, clip: Some(clip), .. } => {
                self.invoked(place, *job, action, clip)
            }
            ToStorage::Cancel { job } => {
                let held = self.held.lock().unwrap().take_if(|(held, _)| held == job);
                held.map(|_| failed(*job, "The download was stopped.")).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn invoked(&self, place: &str, job: u64, action: &str, clip: &str) -> Vec<FromStorage> {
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
            FromStorage::Slots(vec![slot])
        };
        if action == STOP_UPLOAD {
            return vec![done(job, Outcome::Nothing), FromStorage::Slots(Vec::new())];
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
            let changed = FromStorage::ClipChanged { clip: clip.to_owned() };
            return vec![done(job, Outcome::Nothing), queued, changed, slots(Phase::Done, "Up")];
        }
        let outcome = self.act(place, action, clip);
        let changed = FromStorage::ClipChanged { clip: clip.to_owned() };
        vec![done(job, outcome), changed]
    }
}

pub fn done(job: u64, outcome: Outcome) -> FromStorage {
    FromStorage::Done { job, outcome, sentence: None }
}

pub fn failed(job: u64, why: &str) -> FromStorage {
    FromStorage::Failed { job, sentence: why.to_owned() }
}

pub struct Dials(pub Vec<(&'static str, Arc<FakeDial>)>);

impl Dial for Dials {
    fn dial(&self, storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        self.of(storage.id.as_str()).dial(storage, deliver)
    }
}

impl Dials {
    pub fn of(&self, id: &str) -> &FakeDial {
        &self.0.iter().find(|(held, _)| *held == id).unwrap().1
    }
}

/// The app on `world` with the places `known` of `yard`, on the page of the first one.
pub fn start(world: World, yard: &Arc<Yard>, known: &[&'static str]) -> (Stage, Arc<Dials>) {
    start_with(world, yard, known, |_| {})
}

/// [`start`] with other `parts`.
pub fn start_with(
    world: World,
    yard: &Arc<Yard>,
    known: &[&'static str],
    change: impl FnOnce(&mut Parts),
) -> (Stage, Arc<Dials>) {
    let (stage, dials, _) = start_beside(world, yard, known, change);
    (stage, dials)
}

/// [`start_with`], and the host the app hears of its add-ons from.
pub fn start_beside(
    world: World,
    yard: &Arc<Yard>,
    known: &[&'static str],
    change: impl FnOnce(&mut Parts),
) -> (Stage, Arc<Dials>, FakeHost) {
    let dial = |id: &'static str| {
        let yard = Arc::clone(yard);
        (id, FakeDial::new(Arc::new(move |message: &ToStorage| yard.answer(id, message))))
    };
    let dials = Arc::new(Dials(known.iter().map(|id| dial(id)).collect()));
    let (off, unset) = (yard.off.lock().unwrap().clone(), yard.unset.lock().unwrap().clone());
    let told = |id: &&'static str| {
        let mut addon = addon(id);
        if off.contains(id) {
            (addon.is_on, addon.storage) = (false, None);
        }
        if unset.contains(id) {
            addon.storage = None;
        }
        addon
    };
    let states: Vec<AddonState> = known.iter().map(told).collect();
    let host = states.iter().fold(FakeHost::new(states.clone()), |host, own| {
        host.with_view(&format!("{}/settings", own.package.id), fake::stand_in())
    });
    let mut parts = world.parts();
    let standing = |own: &AddonState| if own.is_on { Standing::On } else { Standing::Off };
    let storages = states.iter().filter_map(|own| Storage::of(&own.package, standing(own)));
    parts.addons = AddonParts {
        storages: storages.collect(),
        missing: Vec::new(),
        dial: Arc::clone(&dials) as _,
    };
    parts.host = host.parts();
    change(&mut parts);
    let mut stage = world.start_with(parts);
    for (_, dial) in &dials.0 {
        dial.set_wake(stage.wakes.wake());
    }
    for id in known.iter().filter(|id| !off.contains(id) && !unset.contains(id)) {
        until_ready(&mut stage, id);
    }
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.settle();
    open_page(&mut stage, known[0]);
    (stage, dials, host)
}

/// The page of the storage `id` in the settings.
pub fn page(stage: &mut Stage, id: &str) -> Page {
    let addon = stage.harness.state().addons.storage(id).unwrap().addon.clone();
    Page::OwnSettings(stage.harness.state_mut().host.slot(&addon, "settings"))
}

pub fn open_page(stage: &mut Stage, id: &str) {
    let page = page(stage, id);
    stage.open(page);
}

pub fn until_ready(stage: &mut Stage, id: &str) {
    stage.until("the place to be ready", |app| {
        app.addons.link(id).is_some_and(|link| link.state() == LinkState::Ready)
    });
}

pub fn world(name: &str) -> World {
    let world = World::new(name);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    world
}

/// The folder picker that answers with `folder`.
pub fn picks(parts: &mut Parts, folder: &Path) {
    let folder = folder.to_path_buf();
    parts.pick_folder = Box::new(move |_, _| {
        let (answer, answered) = std::sync::mpsc::channel();
        answer.send(PickedFolder::Chosen(folder.clone())).unwrap();
        answered
    });
}

/// Presses `button` once it can be pressed: the window asks the disk again when the library was read,
/// and a click on a button that waits for that is no click. The page under the window has a button
/// of the same name; the window's comes after it.
pub fn press(stage: &mut Stage, button: &str) {
    stage.until_drawn(button, |stage| {
        let found = stage.harness.query_all_by_role_and_label(Role::Button, button).last();
        found.is_some_and(|node| !node.accesskit_node().is_disabled())
    });
    let found = stage.harness.query_all_by_role_and_label(Role::Button, button).last();
    found.expect("it is drawn").click();
    stage.harness.step();
}

pub fn has(stage: &Stage, words: &str) -> bool {
    stage.harness.query_all_by_label_contains(words).next().is_some()
}

pub fn until_says(stage: &mut Stage, words: &str) {
    stage.until_drawn(words, |stage| has(stage, words));
}

/// The label of the window's tile of the place `name`, how the place stands behind it.
pub fn tile(stage: &Stage, name: &str) -> Option<String> {
    let nodes = stage.harness.query_all_by_role(Role::RadioButton);
    let labels = nodes.filter_map(|node| node.accesskit_node().label());
    labels.into_iter().find(|label| label.starts_with(name))
}

/// The window's main button: its words, and whether it can be pressed.
pub fn main_button(stage: &Stage) -> Option<(String, bool)> {
    stage.harness.query_all_by_role(Role::Button).find_map(|node| {
        let node = node.accesskit_node();
        let label = node.label()?;
        let (verb, rest) = label.split_once(' ')?;
        let is_it = ["Copy", "Move"].contains(&verb) && rest.starts_with(|c: char| c.is_numeric());
        is_it.then(|| (label, !node.is_disabled()))
    })
}

/// Picks the tile of the place `name` and waits until the window knows what it says.
pub fn pick(stage: &mut Stage, name: &str) {
    let label = tile(stage, name).unwrap_or_else(|| panic!("no tile {name}"));
    stage.harness.get_by_role_and_label(Role::RadioButton, &label).click();
    stage.settle();
}

/// Opens the window for a move to the place `to`, one that deletes or not.
pub fn choose(stage: &mut Stage, to: &str, deletes: bool) {
    press(stage, OPEN);
    stage.settle();
    pick(stage, to);
    if deletes {
        stage.harness.get_by_role_and_label(Role::RadioButton, "Delete afterwards").click();
        stage.settle();
    }
}

/// Starts the move to the place `to`: the window, its main button and, for a move that deletes,
/// the question's yes.
pub fn begin(stage: &mut Stage, to: &str, deletes: bool) {
    choose(stage, to, deletes);
    let (label, can_start) = main_button(stage).unwrap();
    assert!(can_start, "{label}");
    press(stage, &label);
    if deletes {
        press(stage, "Move and delete");
    }
}

pub fn moved_from(yard: &Yard, n: u128) -> Vec<String> {
    let entry = read_listed(&yard.entry(n).video_path).unwrap();
    entry.sidecar.moved_from.iter().map(|id| id.as_str().to_owned()).collect()
}

/// The clip `n` is held by the step the yard hangs at.
pub fn until_hangs(stage: &mut Stage, yard: &Yard) {
    stage.until_outside("the step", || yard.held.lock().unwrap().is_some());
}
