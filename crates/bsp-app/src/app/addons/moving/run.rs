//! A move as it is on the disk ([`Run`], `AppPaths::clip_move_file`), and the worker's part of a
//! step ([`look`]): it reads the clip's files, decides (`super::step`) and writes down what has to
//! be known after a crash before the app asks an add-on for anything.
//!
//! What has to be known is little, because the clips' own files tell how far each one is: which
//! clips are left, and whose video the move fetched ([`Run::fetched`]). A clip is entered there
//! before its fetch is asked for and leaves it once its video left this PC.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::json_file;
use bsp_store::library::{ClipEntry, read_listed, update_sidecar};
use serde::{Deserialize, Serialize};
use ui_settings::FreeSpace;

use super::super::ui::places::size;
use super::step::{Case, Facts, Step};

/// What stays free on the drive beside the clip being moved (our own): the recorder writes there.
const RESERVE: u64 = 1_000_000_000;

/// A move from one place to another (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub from: AddonId,
    pub to: AddonId,
    /// The copies in `from` go once `to` has its own.
    pub delete: bool,
    /// The clips and the bytes the user started it with.
    pub clips: usize,
    pub bytes: u64,
    /// Of them, what is done.
    pub done: usize,
    pub done_bytes: u64,
    /// The clips left, the one on its way not among them.
    pub waiting: VecDeque<ClipId>,
    pub current: Option<ClipId>,
    /// The clips whose video the move fetched and has not removed yet.
    pub fetched: Vec<ClipId>,
    pub failed: Vec<Failed>,
    /// Why it waits for the user's "Continue".
    pub held: Option<String>,
    /// The user stopped it; the clip on its way is put away first.
    pub stopping: bool,
    /// Nothing runs any more: every clip had its turn, or the user stopped it.
    pub ended: bool,
}

/// A clip that was not moved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    pub clip: ClipId,
    pub title: String,
    pub reason: String,
}

impl Run {
    /// "Continue" and "Try again": the clips that failed get another turn after the others.
    pub fn go_on(&mut self) {
        self.waiting.extend(self.failed.drain(..).map(|failed| failed.clip));
        self.held = None;
        self.stopping = false;
        self.ended = false;
    }

    /// The clip on its way, of `size`, is where it goes.
    pub fn count(&mut self, size: ByteSize) {
        self.done += 1;
        self.done_bytes = self.done_bytes.saturating_add(size.as_bytes()).min(self.bytes);
    }
}

/// The move the last start of the app left, if one is there.
pub fn load(file: &Path) -> Option<Run> {
    let loaded = json_file::load_json::<Option<Run>>(file);
    if let Some(note) = loaded.note {
        tracing::warn!("The move of clips was not read: {note:?}");
    }
    loaded.value
}

/// Writes `run`; the sentence when it cannot.
pub fn save(file: &Path, run: Option<&Run>) -> Result<(), String> {
    json_file::save_json(file, &run)
        .map_err(|error| format!("Backspin could not write down how far the move is: {error}."))
}

/// What a worker needs for a look at the clip on its way.
pub struct Look {
    pub run: Run,
    pub file: PathBuf,
    pub clip: ClipId,
    /// Where its video is or was.
    pub video: PathBuf,
    pub proven: bool,
    pub gives_up: bool,
    pub free: FreeSpace,
}

/// What the look found.
pub struct Looked {
    /// The move as it is on the disk now.
    pub run: Run,
    pub step: Step,
    /// The clip as it is.
    pub entry: Option<ClipEntry>,
}

/// Why no step follows a look.
#[derive(Debug)]
pub enum Unable {
    /// The clip cannot go; the next one can.
    Clip(String),
    /// The move cannot go on.
    Move(String),
}

/// Reads the clip, decides its next step and writes down what the step needs (module doc).
pub fn look(look: Look) -> Result<Looked, Unable> {
    let Look { mut run, file, clip, video, proven, gives_up, free } = look;
    let entry = match read_listed(&video) {
        Ok(entry) => entry,
        // A clip given up that is gone has nothing left to put away.
        Err(_) if gives_up => {
            run.fetched.retain(|held| *held != clip);
            save(&file, Some(&run)).map_err(Unable::Move)?;
            return Ok(Looked { run, step: Step::Done, entry: None });
        }
        Err(error) => return Err(Unable::Clip(format!("The clip could not be read: {error}."))),
    };
    let is_here = video.exists();
    let facts = Facts::of(&entry, is_here, (run.from.as_str(), run.to.as_str()));
    let fetched = run.fetched.contains(&clip);
    let step = facts.next(Case { fetched, delete: run.delete, proven, gives_up });
    match step {
        Step::Fetch(size) => {
            room(&video, size, free).map_err(Unable::Clip)?;
            if !fetched {
                run.fetched.push(clip);
            }
        }
        Step::Delete => mark(&entry, &run.from, true).map_err(Unable::Clip)?,
        // The copy in X stays after all, so its add-on's own rules hold for the clip again.
        Step::Done | Step::Remove(_) if gives_up && facts.in_x.is_some() => {
            mark(&entry, &run.from, false).map_err(Unable::Clip)?;
        }
        _ => {}
    }
    if step == Step::Done && !is_here {
        run.fetched.retain(|held| *held != clip);
    }
    save(&file, Some(&run)).map_err(Unable::Move)?;
    Ok(Looked { run, step, entry: Some(entry) })
}

/// Whether the drive of `video` takes a clip of `clip` bytes: its add-on holds the clip a second
/// time while it fetches it.
fn room(video: &Path, clip: ByteSize, free: FreeSpace) -> Result<(), String> {
    let folder = video.parent().unwrap_or(video);
    // A drive that does not say is left to the fetch, which fails without harm.
    let Ok(free) = free(folder) else { return Ok(()) };
    let needs = clip.as_bytes().saturating_mul(2).saturating_add(RESERVE);
    if free.as_bytes() >= needs {
        return Ok(());
    }
    let (free, needs) = (size(free.as_bytes()), size(needs));
    Err(format!("The drive of your clips has {free} free, and moving this clip needs {needs}."))
}

/// Says in the clip's sidecar that the user moved it away from `addon`, so that add-on does not
/// upload it again by itself (`Sidecar::moved_from`), or takes that back.
fn mark(entry: &ClipEntry, addon: &AddonId, left: bool) -> Result<(), String> {
    if entry.sidecar.moved_from.contains(addon) == left {
        return Ok(());
    }
    let changed = update_sidecar(entry, |sidecar| {
        sidecar.moved_from.retain(|held| held != addon);
        if left {
            sidecar.moved_from.push(addon.clone());
        }
    });
    changed.map(drop).map_err(|error| format!("The clip's file could not be written: {error}."))
}
