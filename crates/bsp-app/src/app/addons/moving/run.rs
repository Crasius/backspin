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

/// What the user reads when the move the last start left does not read.
pub const UNREAD: &str = "Backspin could not read how far the move of your clips was, so it does \
    not go on. Your clips are safe where they are. Start the move again in Settings, Storage.";

/// What stays free on the drive beside the clip being moved (our own): the recorder writes there.
const RESERVE: u64 = 1_000_000_000;

/// A move from one place to another (module doc). A field an older or damaged file lacks has its
/// default, so the clips and the fetched videos the file does name are not lost with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub from: AddonId,
    pub to: AddonId,
    /// The copies in `from` go once `to` has its own.
    #[serde(default)]
    pub delete: bool,
    /// The clips and the bytes the user started it with.
    #[serde(default)]
    pub clips: usize,
    #[serde(default)]
    pub bytes: u64,
    /// Of them, what is done.
    #[serde(default)]
    pub done: usize,
    #[serde(default)]
    pub done_bytes: u64,
    /// The clips left, the one on its way not among them.
    #[serde(default)]
    pub waiting: VecDeque<ClipId>,
    #[serde(default)]
    pub current: Option<ClipId>,
    /// The clips whose video the move fetched and has not removed yet.
    #[serde(default)]
    pub fetched: Vec<ClipId>,
    #[serde(default)]
    pub failed: Vec<Failed>,
    /// Why it waits for the user's "Continue".
    #[serde(default)]
    pub held: Option<String>,
    /// The user stopped it; the clip on its way is put away first.
    #[serde(default)]
    pub stopping: bool,
    /// Nothing runs any more: every clip had its turn, or the user stopped it.
    #[serde(default)]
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

/// The move the last start of the app left, if one is there, and whether it did not read.
pub fn load(file: &Path) -> (Option<Run>, bool) {
    let loaded = json_file::load_json::<Option<Run>>(file);
    if let Some(note) = &loaded.note {
        tracing::warn!("The move of clips was not read: {note:?}");
    }
    (loaded.value, loaded.note.is_some())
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
    /// What the move knows of the clip beside its files.
    pub case: Case,
    /// The folder of the first place's add-on, which holds the clip while it fetches it.
    pub cache: PathBuf,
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
    let Look { mut run, file, clip, video, case, cache, free } = look;
    let Case { fetched, gives_up, .. } = case;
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
    let step = facts.next(case);
    match step {
        Step::Fetch(size) => {
            room((&video, &cache), size, free).map_err(Unable::Clip)?;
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

/// Whether the drives take a clip of `clip` bytes: the drive of `video` its video, and the drive of
/// `cache` the parts its add-on holds while it fetches it, which is all of the clip at the end.
fn room((video, cache): (&Path, &Path), clip: ByteSize, free: FreeSpace) -> Result<(), String> {
    let drive = |path: &Path| path.components().next().map(|drive| drive.as_os_str().to_owned());
    let folder = video.parent().unwrap_or(video);
    let clip = clip.as_bytes();
    if drive(folder) == drive(cache) {
        return fits("your clips", folder, clip.saturating_mul(2), free);
    }
    fits("your clips", folder, clip, free)?;
    fits("Backspin's own files", cache, clip, free)
}

/// Whether the drive of `folder`, which holds `what`, takes `bytes` and keeps [`RESERVE`].
fn fits(what: &str, folder: &Path, bytes: u64, free: FreeSpace) -> Result<(), String> {
    // A drive that does not say is left to the fetch, which fails without harm.
    let Ok(free) = free(folder) else { return Ok(()) };
    let needs = bytes.saturating_add(RESERVE);
    if free.as_bytes() >= needs {
        return Ok(());
    }
    let (free, needs) = (size(free.as_bytes()), size(needs));
    Err(format!("The drive of {what} has {free} free, and moving this clip needs {needs}."))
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

#[cfg(test)]
mod tests {
    use std::io;

    use bsp_store::library::clip_move::on_the_way;

    use super::*;

    const GB: u64 = 1_000_000_000;

    /// C: has 10 GB free, D: 3 GB, and any other drive does not say.
    fn free(folder: &Path) -> io::Result<ByteSize> {
        let drive = folder.to_string_lossy().chars().next();
        match drive {
            Some('C') => Ok(ByteSize::from_bytes(10 * GB)),
            Some('D') => Ok(ByteSize::from_bytes(3 * GB)),
            _ => Err(io::Error::other("no such drive")),
        }
    }

    /// The clips' drive takes the video, and the drive of the app's own files the parts of the
    /// fetch: each is asked for its share, one that is both for both.
    #[test]
    fn each_drive_is_asked_for_its_own_part_of_a_clip() {
        let clips = |drive: char| PathBuf::from(format!(r"{drive}:\Clips\clip.mp4"));
        let cache = |drive: char| PathBuf::from(format!(r"{drive}:\Local\addons\cloud-s3"));
        let ask = |video: char, held: char, gb: u64| {
            room((&clips(video), &cache(held)), ByteSize::from_bytes(gb * GB), free)
        };
        assert_eq!(
            (ask('C', 'C', 4), ask('D', 'C', 2), ask('C', 'D', 2)),
            (Ok(()), Ok(()), Ok(()))
        );
        let own =
            "The drive of your clips has 10\u{a0}GB free, and moving this clip needs 11\u{a0}GB.";
        assert_eq!(ask('C', 'C', 5), Err(own.to_owned()));
        assert!(ask('D', 'C', 3).unwrap_err().starts_with("The drive of your clips has 3"));
        let held = ask('C', 'D', 3).unwrap_err();
        assert!(held.starts_with("The drive of Backspin's own files has 3"), "{held}");
        assert_eq!(ask('X', 'X', 5), Ok(()), "the fetch finds out");
    }

    /// The add-ons read which clips are on their way from the file the app writes, and a file that
    /// lacks a field keeps what it does name.
    #[test]
    fn the_file_tells_the_add_ons_and_a_later_app_what_is_on_its_way() {
        let dir = std::env::temp_dir().join(format!("bsp-app-move-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clip-move.json");
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let text =
            format!(r#"{{"from":"cloud-s3","to":"share","current":"{a}","fetched":["{b}"]}}"#);
        std::fs::write(&file, text).unwrap();
        let (run, is_unread) = load(&file);
        let run = run.unwrap();
        assert!(!is_unread && run.current == Some(a) && run.fetched == [b] && !run.delete);
        save(&file, Some(&run)).unwrap();
        assert_eq!(on_the_way(&file), [b, a]);
        assert_eq!(load(&file), (Some(run), false));
        std::fs::write(&file, "{").unwrap();
        assert_eq!(load(&file), (None, true));
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
