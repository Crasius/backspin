//! The storages and the host in memory of the moves' walkthroughs: the clips and where they lie
//! ([`Yard`]), the app on them ([`start`]), what a user does at the window, and what the host says of a
//! move ([`state`], [`says`]).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use backspin_contract::clip::ClipId;
use backspin_contract::link::{AddonState, FromHost, ToHost};
use backspin_contract::moving::{ClipUnderWay, MoveAsk, MoveStand, MoveState, MoveTo, MoveWay};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::stats::RecorderState;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy};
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
use crate::app::walkthrough::{Clip, Stage, World};

pub const S3: &str = "cloud-s3";
pub const SHARE: &str = "share";
pub const CLOUD: &str = "backspin-cloud";
pub const CLOUD_NAME: &str = "Backspin Cloud";
pub const SHARE_NAME: &str = "Network (NAS)";
pub const THIS_PC: &str = "This PC";
pub const OPEN: &str = "Move clips\u{2026}";
pub const PAUSE: &str = "Pause: move clips";
pub const GO_ON: &str = "Continue: move clips";
pub const AGAIN_COPY: &str = "Try again: copy clips";
pub const MOVED: &str = "2 clips moved";
pub const GB: u64 = 1_000_000_000;
/// The bytes of a clip here.
pub const SIZE: u64 = 16;

/// The storage `id`, which is on, as the shipped one is named.
pub fn addon(id: &str) -> AddonState {
    match id {
        SHARE => fake::share(id),
        CLOUD => fake::addon(id, CLOUD_NAME, (CLOUD_NAME, "cloud")),
        _ => fake::addon(id, "Private Cloud", ("Private Cloud", "cloud")),
    }
}

/// The clips, and how the storages stand as the app starts.
#[derive(Default)]
pub struct Yard {
    /// The library of the clips, from the first one that is put there.
    library: OnceLock<Arc<Catalogue>>,
    clips: Mutex<BTreeMap<u128, ClipEntry>>,
    /// The places that are switched off.
    pub off: Mutex<Vec<&'static str>>,
    /// Those that are on and were never set up.
    pub unset: Mutex<Vec<&'static str>>,
}

impl Yard {
    /// Clip `n` with a checked copy at `place`, its video on this PC only when it `is_here`.
    pub fn clip(&self, world: &World, n: u128, place: &str, is_here: bool) {
        self.put(world, n, &Clip::new(n), place, is_here);
    }

    /// [`Self::clip`] with another `clip`.
    pub fn put(&self, world: &World, n: u128, clip: &Clip, place: &str, is_here: bool) {
        self.library.get_or_init(|| world.library());
        let entry = clip.write(&world.scratch.paths());
        self.record(&entry, place, true);
        if !is_here {
            std::fs::remove_file(&entry.video_path).unwrap();
        }
        self.clips.lock().unwrap().insert(n, entry);
    }

    /// Records a copy of the video of `entry` at `place` in the clip's files, one that `stands` for the
    /// video or not.
    pub fn record(&self, entry: &ClipEntry, place: &str, stands: bool) {
        self.record_at(entry, (place, "main"), stands);
    }

    /// The same in the place that is called `target` there.
    pub fn record_at(&self, entry: &ClipEntry, (place, target): (&str, &str), stands: bool) {
        let copy = ClipCopy {
            addon: AddonId::new(place).unwrap(),
            label: place.to_owned(),
            target: target.to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: entry.modified,
            stands_for_video: stands,
            plays: true,
            detail: serde_json::Value::Null,
        };
        let library = self.library.get().expect("a clip was put there");
        patch_copy(library, &entry.sidecar_path, entry.id, &CopyPatch::Record(copy)).unwrap();
    }

    pub fn entry(&self, n: u128) -> ClipEntry {
        self.clips.lock().unwrap()[&n].clone()
    }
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
pub fn start(world: World, yard: &Yard, known: &[&'static str]) -> (Stage, Arc<Dials>, FakeHost) {
    start_with(world, yard, known, |_| {})
}

/// [`start`] with other `parts`.
pub fn start_with(
    world: World,
    yard: &Yard,
    known: &[&'static str],
    change: impl FnOnce(&mut Parts),
) -> (Stage, Arc<Dials>, FakeHost) {
    let dial = |id: &'static str| {
        let answer = move |message: &ToStorage| -> Vec<FromStorage> {
            if matches!(message, ToStorage::Hello { .. }) { fake::hello(id) } else { Vec::new() }
        };
        (id, FakeDial::new(Arc::new(answer)))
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

/// The way from a place to `to`.
pub fn way(from: &str, to: MoveTo, deletes: bool) -> MoveWay {
    MoveWay { from: from.to_owned(), to, deletes }
}

pub fn to_storage(id: &str) -> MoveTo {
    MoveTo::Storage(id.to_owned())
}

/// A move along `way` of so many clips that stands like this, with nothing done.
pub fn state(way: MoveWay, clips: u64, stand: MoveStand) -> MoveState {
    MoveState {
        way,
        clips,
        bytes: clips * SIZE,
        done: 0,
        done_bytes: 0,
        rate: 0,
        left_s: None,
        took_s: None,
        under_way: Vec::new(),
        failed: 0,
        why: None,
        left_there: 0,
        why_left: None,
        twice: 0,
        stand,
        waits: None,
        is_stopping: false,
    }
}

/// The clips `n` of a move, each on its way.
pub fn on_their_way(clips: &[u128]) -> Vec<ClipUnderWay> {
    let own = |n: &u128| ClipUnderWay { clip: ClipId(*n), bytes: SIZE, done: 0 };
    clips.iter().map(own).collect()
}

/// The host says how the move stands, and the app has heard it.
pub fn says(stage: &mut Stage, host: &FakeHost, how: Option<MoveState>) {
    host.say(FromHost::Moves(how.map(Box::new)));
    stage.settle();
}

/// What the app asked of the move since the last look.
pub fn asked(host: &FakeHost) -> Vec<MoveAsk> {
    let told = host.take_told().into_iter();
    told.filter_map(|told| if let ToHost::Move(ask) = told { Some(ask) } else { None }).collect()
}
