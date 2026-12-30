//! A move as it is on the disk ([`Run`], `AppPaths::clip_move_file`), and the worker's part of a
//! step ([`look`]): it reads the clip's files, decides (`super::step`) and writes down what has to
//! be known after a crash before the app asks an add-on for anything.
//!
//! What has to be known is little, because the clips' own files tell how far each one is: which
//! clips are left, and whose video the move fetched ([`Run::fetched`]). A clip is entered there
//! before its fetch is asked for and leaves it once its video left this PC, or once the clip is
//! marked as brought back to stay here. A clip that leaves the library with a move to a folder is
//! noted first ([`Run::leaving`]), so a crash after it does not count it as lost.
//!
//! **The last video.** Before the copy in the first place goes, what stays here is made safe from the
//! limits of Storage and from the add-ons' own rules, in an order that leaves no gap
//! (`bsp_store::retention`, Decided again): the mark is written ([`keep`]), then the video is looked
//! for once more, and only then the delete is asked for. A video that went between the look and the
//! mark went on the word of a copy that is still there, so the next look starts over from it.
//!
//! - To this PC every video that is here is marked.
//! - To a folder a video the move did not fetch is marked, unless another place has a copy of it.
//!   A fetched one leaves with the move and is guarded by [`Run::fetched`] until then.
//! - A clip that is given up, and every clip of a move the user closes ([`settle`]), is marked when
//!   the move fetched its video and no copy stands for it any more.
//!
//! Where a move goes is a [`Goes`]: a file of a version that knew only storage places names one by
//! its id, as this one does.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::json_file;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::folder::{CopyError, find_in_folder};
use bsp_store::library::{ClipEntry, patch_brought_back, read_entry, read_listed, update_sidecar};
use serde::{Deserialize, Serialize};
use ui_settings::FreeSpace;

use super::super::ui::places::size;
use super::step::{Case, Facts, Goal, Held, Step};

/// What the user reads when the move the last start left does not read.
pub const UNREAD: Text = text!("moves.unread");

/// What stays free on this PC's drive beside the clip being moved (our own): the recorder writes there.
pub const RESERVE: u64 = 1_000_000_000;

/// Where a move goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Goes {
    /// To the storage place of this add-on.
    Place(AddonId),
    Out(Out),
}

/// A goal that is no storage place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Out {
    /// Back into the library's folder.
    ThisPc {},
    /// Into this folder, outside the library.
    Folder(PathBuf),
}

impl Goes {
    pub const THIS_PC: Self = Self::Out(Out::ThisPc {});

    pub fn goal(&self) -> Goal {
        match self {
            Self::Place(_) => Goal::Place,
            Self::Out(Out::ThisPc {}) => Goal::ThisPc,
            Self::Out(Out::Folder(_)) => Goal::Folder,
        }
    }

    pub fn place(&self) -> Option<&AddonId> {
        if let Self::Place(id) = self { Some(id) } else { None }
    }

    pub fn folder(&self) -> Option<&Path> {
        if let Self::Out(Out::Folder(folder)) = self { Some(folder) } else { None }
    }
}

/// A move from one place to another (module doc). A field an older or damaged file lacks has its
/// default, so the clips and the fetched videos the file does name are not lost with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub from: AddonId,
    pub to: Goes,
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
    /// The clip on its way leaves the library now, and its size.
    #[serde(default)]
    pub leaving: Option<(ClipId, u64)>,
    #[serde(default)]
    pub failed: Vec<Failed>,
    /// Why it waits for the user's "Continue".
    #[serde(default)]
    pub held: Option<Kept>,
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
    pub reason: Kept,
}

impl Run {
    /// A move of `clips` of `bytes` in all from a place to a goal, which deletes there or not.
    pub fn of((from, to, delete): (AddonId, Goes, bool), clips: Vec<ClipId>, bytes: u64) -> Self {
        Self {
            from,
            to,
            delete,
            clips: clips.len(),
            bytes,
            done: 0,
            done_bytes: 0,
            waiting: clips.into(),
            current: None,
            fetched: Vec::new(),
            leaving: None,
            failed: Vec::new(),
            held: None,
            stopping: false,
            ended: false,
        }
    }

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
pub fn save(file: &Path, run: Option<&Run>) -> Result<(), Kept> {
    json_file::save_json(file, &run)
        .map_err(|error| kept!("moves.unsaved", error = error.to_string()))
}

/// What a worker needs for a look at the clip on its way.
pub struct Look {
    pub library: Arc<Catalogue>,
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
    Clip(Kept),
    /// The move cannot go on.
    Move(Kept),
    /// The next look decides: the user stopped a copy, or the video went meanwhile.
    Again,
}

/// Reads the clip, decides its next step and writes down what the step needs (module doc).
pub fn look(look: Look) -> Result<Looked, Unable> {
    let Look { library, mut run, file, clip, video, case, cache, free } = look;
    let entry = match read_listed(&video) {
        Ok(entry) => entry,
        // A clip given up that is gone has nothing left to put away.
        Err(_) if case.gives_up => {
            run.fetched.retain(|held| *held != clip);
            save(&file, Some(&run)).map_err(Unable::Move)?;
            return Ok(Looked { run, step: Step::Done, entry: None });
        }
        Err(error) => return Err(Unable::Clip(kept!("clip_unread", error = error.to_string()))),
    };
    let is_here = video.exists();
    let facts = facts(&run, (&entry, is_here), case)?;
    let step = facts.next(case);
    match step {
        Step::Fetch(size) => {
            let no_room = if run.to.goal() == Goal::Place { Unable::Clip } else { Unable::Move };
            room((&video, &cache), size, free).map_err(no_room)?;
            if !case.fetched {
                run.fetched.push(clip);
            }
        }
        Step::Delete => {
            mark(&library, &entry, &run.from, true).map_err(Unable::Clip)?;
            if run.to.goal() == Goal::Folder && !case.fetched && !is_elsewhere(&entry, &run.from) {
                keep(&library, &entry)?;
            }
        }
        Step::Leave => run.leaving = Some((clip, entry.size.as_bytes())),
        // The copy in X stays after all, so its add-on's own rules hold for the clip again.
        Step::Done | Step::Remove(_) if case.gives_up && facts.in_x.is_some() => {
            mark(&library, &entry, &run.from, false).map_err(Unable::Clip)?;
        }
        _ => {}
    }
    if let (Step::Fetch(size), Some(folder)) = (step, run.to.folder()) {
        folder_takes(folder, size, free)?;
    } else if let (Step::Copy, Some(folder)) = (step, run.to.folder()) {
        folder_takes(folder, entry.size, free)?;
    }
    let is_last = case.gives_up
        && case.fetched
        && step == Step::Done
        && entry.standing_copy_of_video().is_none();
    let stays = is_here && (is_last || (run.to.goal() == Goal::ThisPc && !case.gives_up));
    if stays {
        keep(&library, &entry)?;
    }
    if stays || (step == Step::Done && (!is_here || entry.sidecar.brought_back)) {
        run.fetched.retain(|held| *held != clip);
    }
    save(&file, Some(&run)).map_err(Unable::Move)?;
    Ok(Looked { run, step, entry: Some(entry) })
}

/// What the files of `entry` say for the move `run`; a folder is asked for its own copy, but not for
/// a clip that is only put away.
fn facts(run: &Run, (entry, is_here): (&ClipEntry, bool), case: Case) -> Result<Facts, Unable> {
    let to = run.to.place().map_or("", AddonId::as_str);
    let mut facts = Facts::of(entry, is_here, (run.from.as_str(), to));
    if let Some(folder) = run.to.folder().filter(|_| !case.gives_up) {
        let found = find_in_folder(folder, entry).map_err(|why| unable(folder, why))?;
        // It is there as the clip is now, whatever the drive made of its time.
        facts.in_y = found.map(|_| Held {
            size: entry.size,
            modified: entry.modified,
            recorded: entry.modified,
            stands: true,
        });
    }
    Ok(facts)
}

/// Why the work in `folder` did not go on.
pub fn unable(folder: &Path, why: CopyError) -> Unable {
    let name = folder.display().to_string();
    match why {
        CopyError::Away(error) => {
            tracing::info!("The folder of the move cannot be reached: {error}");
            Unable::Move(kept!("moves.folder_away", folder = name))
        }
        CopyError::Full => Unable::Move(kept!("moves.folder_full", folder = name)),
        CopyError::Stopped => Unable::Again,
        CopyError::Failed(error) => {
            Unable::Clip(kept!("moves.not_copied", folder = name, error = error.to_string()))
        }
    }
}

/// Whether the drive of `folder` takes a clip of `size`; one that does not say is left to the copy.
fn folder_takes(folder: &Path, size_of: ByteSize, free: FreeSpace) -> Result<(), Unable> {
    let needs = size_of.as_bytes();
    match free(folder) {
        Ok(free) if free.as_bytes() < needs => {
            let (free, needs) = (size(free.as_bytes()), size(needs));
            let name = folder.display().to_string();
            Err(Unable::Move(kept!("moves.too_full", name = name, free = free, needs = needs)))
        }
        _ => Ok(()),
    }
}

/// The sidecar the clip `entry` gets in the folder of `run`. It is marked as brought back, so no
/// limit removes the clip when the folder is opened as a clips folder, and a copy that is to go is
/// not named.
pub fn sidecar_there(run: &Run, entry: &ClipEntry) -> Sidecar {
    let mut sidecar = entry.sidecar.clone();
    sidecar.brought_back = true;
    if run.delete {
        sidecar.copies.retain(|copy| copy.addon != run.from);
    }
    sidecar
}

/// Whether the drives take a clip of `clip` bytes: the drive of `video` its video, and the drive of
/// `cache` the parts its add-on holds while it fetches it, which is all of the clip at the end.
fn room((video, cache): (&Path, &Path), clip: ByteSize, free: FreeSpace) -> Result<(), Kept> {
    let drive = |path: &Path| path.components().next().map(|drive| drive.as_os_str().to_owned());
    let folder = video.parent().unwrap_or(video);
    let clip = clip.as_bytes();
    if drive(folder) == drive(cache) {
        return fits(text!("moves.drive_clips"), folder, clip.saturating_mul(2), free);
    }
    fits(text!("moves.drive_clips"), folder, clip, free)?;
    fits(text!("moves.drive_own"), cache, clip, free)
}

/// Whether the drive of `folder`, which holds `what`, takes `bytes` and keeps [`RESERVE`].
fn fits(what: Text, folder: &Path, bytes: u64, free: FreeSpace) -> Result<(), Kept> {
    // A drive that does not say is left to the fetch, which fails without harm.
    let Ok(free) = free(folder) else { return Ok(()) };
    let needs = bytes.saturating_add(RESERVE);
    if free.as_bytes() >= needs {
        return Ok(());
    }
    let (free, needs) = (size(free.as_bytes()), size(needs));
    Err(kept!("moves.no_room", what = &Kept::from(what), free = free, needs = needs))
}

/// Marks the video of `entry` as one that stays on this PC, and looks whether it is still there
/// (module doc, The last video).
fn keep(library: &Catalogue, entry: &ClipEntry) -> Result<(), Unable> {
    patch_brought_back(library, &entry.sidecar_path, entry.id, true)
        .map_err(|error| Unable::Clip(kept!("moves.unmarked", error = error.to_string())))?;
    if entry.video_path.exists() { Ok(()) } else { Err(Unable::Again) }
}

/// Whether a place other than `from` has a checked copy of the video of `entry` as it is.
fn is_elsewhere(entry: &ClipEntry, from: &AddonId) -> bool {
    entry.sidecar.copies.iter().any(|copy| {
        &copy.addon != from
            && copy.stands_for_video
            && copy.matches_video(entry.size, entry.modified)
    })
}

/// Marks each of `videos`, which a move that is over had fetched, as one that stays when no copy
/// stands for it (module doc, The last video).
pub fn settle(library: &Catalogue, videos: &[PathBuf]) -> Result<(), Kept> {
    for video in videos {
        // One that is not here any more needs no mark.
        let Ok(entry) = read_entry(video) else { continue };
        if entry.standing_copy_of_video().is_none() {
            patch_brought_back(library, &entry.sidecar_path, entry.id, true)
                .map_err(|error| kept!("moves.unmarked", error = error.to_string()))?;
        }
    }
    Ok(())
}

/// Says in the clip's sidecar that the user moved it away from `addon`, so that add-on does not
/// upload it again by itself (`Sidecar::moved_from`), or takes that back.
fn mark(library: &Catalogue, entry: &ClipEntry, addon: &AddonId, left: bool) -> Result<(), Kept> {
    if entry.sidecar.moved_from.contains(addon) == left {
        return Ok(());
    }
    let changed = update_sidecar(library, entry, |sidecar| {
        sidecar.moved_from.retain(|held| held != addon);
        if left {
            sidecar.moved_from.push(addon.clone());
        }
    });
    changed.map(drop).map_err(|error| kept!("moves.unmarked", error = error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::io;

    use bsp_store::library::clip_move::on_the_way;

    use super::*;
    use crate::app::walkthrough::{Clip, World};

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
                .map_err(|why| why.said())
        };
        assert_eq!(
            (ask('C', 'C', 4), ask('D', 'C', 2), ask('C', 'D', 2)),
            (Ok(()), Ok(()), Ok(()))
        );
        let own = "The drive of your clips has 10\u{a0}GB free, and this clip needs 11\u{a0}GB.";
        assert_eq!(ask('C', 'C', 5), Err(own.to_owned()));
        assert!(ask('D', 'C', 3).unwrap_err().starts_with("The drive of your clips has 3"));
        let held = ask('C', 'D', 3).unwrap_err();
        assert!(held.starts_with("The drive of Backspin's own files has 3"), "{held}");
        assert_eq!(ask('X', 'X', 5), Ok(()), "the fetch finds out");
    }

    /// The limits took the video between the look and the mark, on the word of the copy that is to go:
    /// nothing is deleted, and the next look fetches the clip again.
    #[test]
    fn a_video_that_went_before_its_mark_is_looked_at_again() {
        let world = World::new("moving-keep");
        let library = Catalogue::of(&world.scratch.paths());
        let entry = Clip::new(1).write(&world.scratch.paths());
        assert!(keep(&library, &entry).is_ok());
        std::fs::remove_file(&entry.video_path).unwrap();
        assert!(matches!(keep(&library, &entry), Err(Unable::Again)));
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
        assert_eq!(
            run.to,
            Goes::Place(AddonId::new("share").unwrap()),
            "as the version before wrote"
        );
        let folder = Goes::Out(Out::Folder(PathBuf::from(r"\\nas\clips")));
        for to in [run.to.clone(), Goes::THIS_PC, folder] {
            let run = Run { to, ..run.clone() };
            save(&file, Some(&run)).unwrap();
            assert_eq!(on_the_way(&file), [b, a]);
            assert_eq!(load(&file), (Some(run), false));
        }
        std::fs::write(&file, "{").unwrap();
        assert_eq!(load(&file), (None, true));
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
