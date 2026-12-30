//! A clip's input track: the companion file `<stem>.bspinput` beside its video (rule `desktop`,
//! Clip library), the user's mouse movement and key presses for the editor's input
//! overlay.
//!
//! - **Who writes it.** The recorder: the disk thread for a clip, the recording writer fragment
//!   by fragment for a long recording. What is made of a clip gets its part of the clip's
//!   ([`Source`]).
//! - **The library only carries it.** A rename takes it along ([`super::rename`]), a delete
//!   deletes it for good with the clip, and a cut swaps the cut companion in with the
//!   video or removes one that no longer fits it ([`super::cut_video`]). A recording a
//!   crash left behind keeps the one beside its video. The library never reads the file: the
//!   format's home is `bsp_input::file`, a crate of this crate's layer that it cannot name, so
//!   the extension is stated here and a test of the engine holds the two together.
//! - **Removed for good, or lost.** A track that is merely missing here comes back from the clip's
//!   copy; one the user removed, or that a new video left without its times, never does. The
//!   sidecar tells the two apart (`bsp_model::clip::Sidecar::input_removed`), and only the app
//!   writes the mark: [`remove_input`] and [`super::cut_video`]. Nothing takes it back, because
//!   every companion a clip gets after it was saved is made from the one it has. So a removal
//!   writes the mark first and deletes second: a process that dies in between leaves a marked clip
//!   with its file, which no add-on sends or brings back, and the next look at the folders deletes
//!   the file.
//! - **What is cut of a track goes with it** ([`Part`]). A part lies in its new clip's folder under
//!   a hidden name (`.….cut`) until that clip stands there. The program that writes it has it open
//!   all the time, so one that nobody has open was left by a program that died, and the next look at
//!   the folders ends what it began ([`end_part`]). Where the new clip stands and only its track has
//!   not its name yet, it gets it: the clip was published with it. Any other part goes: the user may
//!   have removed the track since, and would not know of it.
//! - **No companion is a state**, not an error: clips from before the input layer, clips of a
//!   game whose input recording is off. A companion alone is no clip; the scan never looks at
//!   one.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use windows::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ};

use super::catalogue::{self, Catalogue};
use super::lock::{self, ClipLock, Held};
use super::ops::file_name;
use super::{ClipEntry, FileIdentity, ops, read_entry};
use crate::{at_path, atomic, platform};

/// The companion's file extension, without the dot (module doc).
pub const EXTENSION: &str = "bspinput";
/// The one of a [`Part`].
const STAGED: &str = "cut";

/// Where the input track of the clip whose video is `video_path` lies: `<stem>.bspinput` beside
/// it.
pub fn input_path(video_path: &Path) -> PathBuf {
    video_path.with_extension(EXTENSION)
}

/// "Remove input data": deletes the companion of `entry` for good and takes the clip's own overlay
/// out of its sidecar; the video stays (module doc, Removed for good). A companion that cannot be
/// deleted, because a program holds it, leaves the clip as it was.
pub fn remove_input(entry: &ClipEntry) -> io::Result<ClipEntry> {
    let _lock = ClipLock::take(entry.id)?;
    let before = Held::read(&entry.sidecar_path, entry.id)?;
    let sidecar = lock::change_file(&entry.sidecar_path, entry.id, |sidecar| {
        sidecar.overlay = None;
        sidecar.input_removed = true;
    })?;
    if let Err(error) = delete(&input_path(&entry.video_path)) {
        if let Err(kept) = before.write(&entry.sidecar_path) {
            tracing::warn!("The clip stays marked as one without input: {kept}");
        }
        return Err(error);
    }
    catalogue::step(&[&entry.video_path]);
    Ok(ClipEntry { sidecar, ..entry.clone() })
}

/// A clip that others are made of, by its id: its video, and its input track while that is the clip's.
/// The user may rename the clip at any time and give its old name to another one, or remove the
/// track, which leaves the open file readable. So each part asks for the track anew
/// ([`Self::track`]), and again when it is published ([`write_new_with`]). Once it was not the
/// clip's, it is nobody's. Whoever asks waits until nobody writes to the clip any more, as
/// [`Catalogue::find`] does: a wait with an end would be taken for a clip without a track.
#[derive(Debug)]
pub struct Source {
    library: Arc<Catalogue>,
    clip: ClipId,
    /// Its video, where it was last.
    video: PathBuf,
    track: Track,
}

#[derive(Debug)]
enum Track {
    /// The clip had none so far.
    None,
    Open(File),
    /// It was removed, is another one now, or the clip is gone.
    Lost,
}

impl Source {
    /// The track of the clip `clip` of `library`, whose video was at `video`. Nothing is opened yet.
    pub fn of(library: Arc<Catalogue>, clip: ClipId, video: &Path) -> Self {
        Self { library, clip, video: video.to_owned(), track: Track::None }
    }

    /// Opens the clip's video and says where it lies. The clip keeps its name meanwhile, so no other
    /// one's video is there.
    pub fn video(&mut self) -> io::Result<(File, &Path)> {
        let (_lock, clip) = self.library.find_locked(self.clip, &self.video)?;
        let clip = clip.ok_or_else(|| at_path(io::ErrorKind::NotFound.into(), &self.video))?;
        self.video = clip.entry.video_path;
        let video = File::open(&self.video).map_err(|error| at_path(error, &self.video))?;
        Ok((video, &self.video))
    }

    /// The track, always the same open file, while the clip has it. It is read without a lock,
    /// however long that takes.
    pub fn track(&mut self) -> io::Result<Option<&File>> {
        drop(self.ask()?);
        Ok(match &self.track {
            Track::Open(track) => Some(track),
            Track::None | Track::Lost => None,
        })
    }

    /// Looks whether the clip has the track. That holds as long as the caller keeps the clip's lock.
    fn ask(&mut self) -> io::Result<ClipLock> {
        let (lock, clip) = self.library.find_locked(self.clip, &self.video)?;
        self.look(clip.map(|own| own.entry))?;
        Ok(lock)
    }

    /// [`Self::ask`] of the clip as its files are now; the caller holds its lock.
    fn look(&mut self, clip: Option<ClipEntry>) -> io::Result<()> {
        if matches!(self.track, Track::Lost) {
            return Ok(());
        }
        let Some(clip) = clip.filter(|own| !own.sidecar.input_removed) else {
            self.track = Track::Lost;
            return Ok(());
        };
        self.video = clip.video_path;
        let path = input_path(&self.video);
        let now = match File::open(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            now => Some(now.map_err(|error| at_path(error, &path))?),
        };
        match (&self.track, now) {
            (Track::Open(own), Some(now)) if FileIdentity::of(own)? == FileIdentity::of(&now)? => {}
            (Track::Open(_), _) => self.track = Track::Lost,
            (_, Some(now)) => self.track = Track::Open(now),
            (_, None) => {}
        }
        Ok(())
    }
}

/// A part of a clip's input track on its way to a clip of its own (module doc): a file no one else
/// knows, which goes with this unless the new clip got it.
#[derive(Debug)]
pub struct Part {
    path: PathBuf,
    file: File,
}

impl Part {
    /// An empty one for the new clip at `video`; the caller writes it to [`Self::file`].
    pub fn new(video: &Path) -> io::Result<Self> {
        let path = staged_path(video)?;
        let mut file = OpenOptions::new();
        // Nobody writes it or takes it away meanwhile, but this may give it its name.
        file.write(true).create_new(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0);
        let file = file.open(&path).map_err(|error| at_path(error, &path))?;
        Ok(Self { path, file })
    }

    pub const fn file(&self) -> &File {
        &self.file
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Err(error) = delete(&self.path) {
            tracing::warn!("A part of an input track stays in its clip's folder: {error}");
        }
    }
}

/// The name of a new [`Part`] for the clip at `video`: `.<stem>.bspinput.<process>-<number>.cut`.
fn staged_path(video: &Path) -> io::Result<PathBuf> {
    Ok(atomic::temp_path(&input_path(video))?.with_extension(STAGED))
}

/// The video of the clip that the [`Part`] at `path` is for; `None` for every name
/// [`staged_path`] does not give, which is somebody else's file.
pub(super) fn staged_for(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?.strip_prefix('.')?;
    let (name, written) = name.strip_suffix(STAGED)?.strip_suffix('.')?.rsplit_once('.')?;
    let stem = name.strip_suffix(EXTENSION)?.strip_suffix('.')?;
    let (process, number) = written.split_once('-')?;
    let is_ours = |own: &str| own.parse::<u64>().is_ok_and(|number| number.to_string() == own);
    let is_part = !stem.is_empty() && is_ours(process) && is_ours(number);
    is_part.then(|| path.with_file_name(format!("{stem}.mp4")))
}

/// Ends what a program that died began with the [`Part`] at `path` (module doc). One that somebody
/// still writes does not open for this, and one whose clip somebody writes is the next look's.
pub(super) fn end_part(path: &Path) {
    let Some(video) = staged_for(path) else { return };
    let mut nobody_writes = OpenOptions::new();
    nobody_writes.access_mode(DELETE.0).share_mode(FILE_SHARE_DELETE.0);
    let Ok(_held) = nobody_writes.open(path) else { return };
    let ended = match complete(path, &video) {
        Ok(true) => {
            tracing::info!("{} has its input track, whose program died.", file_name(&video));
            Ok(())
        }
        Ok(false) => delete(path),
        Err(error) => Err(error),
    };
    if let Err(error) = ended {
        tracing::warn!("A part of an input track is still in its clip's folder: {error}");
    }
}

/// Gives the part at `path` to the clip at `video` when that was published with it; whether it did.
fn complete(path: &Path, video: &Path) -> io::Result<bool> {
    let clip = match read_entry(video) {
        Ok(clip) => clip.id,
        Err(error)
            if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData) =>
        {
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    let _lock = ClipLock::take_within(clip, Some(Duration::ZERO))?;
    let now = lock::read_now(&video.with_extension("json"), clip)?;
    let track = input_path(video);
    // Only a clip made of another one gets a part.
    if now.source_clip.is_none() || now.input_removed || track.exists() {
        return Ok(false);
    }
    platform::rename_new(path, &track).map_err(|error| at_path(error, &track))?;
    Ok(true)
}

/// [`super::write_new`] for a clip made of the clip of `source`, with `part` as its input track. The
/// new clip is one nothing marks as without input, so it gets the part only while the other clip
/// has the track ([`Source`]), and what was drawn of a track goes where there is none; an overlay that
/// is off stays so, or the clip would follow its game's. No one can remove the track until the new
/// clip stands with it.
pub fn write_new_with(
    mut sidecar: Sidecar,
    video: &Path,
    (source, part): (&mut Source, Option<Part>),
) -> io::Result<ClipEntry> {
    let _lock = source.ask()?;
    let part = part.filter(|_| matches!(source.track, Track::Open(_)));
    let Some(part) = part else {
        if !matches!(source.track, Track::None) {
            tracing::info!("{} gets no input track: its clip has none.", file_name(video));
            sidecar.overlay = sidecar.overlay.filter(|own| !own.on);
        }
        return super::write_new(&sidecar, video);
    };
    let path = input_path(video);
    // The sidecar first: when the program dies in between, the next look gives the part its name.
    let publish = || {
        #[cfg(test)]
        catalogue::seams::at(catalogue::seams::Moment::Published);
        fs::rename(&part.path, &path).map_err(|error| at_path(error, &path))
    };
    ops::write_new_and(&sidecar, video, publish)
}

/// Deletes the companion a removal left when its process died (module doc, Removed for good). A
/// clip another writer holds, or a file that cannot go, is the next look's.
pub(super) fn finish_removal(clip: ClipId, video: &Path) {
    let finished = ClipLock::take_within(clip, Some(Duration::ZERO)).and_then(|_lock| {
        let now = lock::read_now(&video.with_extension("json"), clip)?;
        if now.input_removed { delete(&input_path(video)) } else { Ok(()) }
    });
    if let Err(error) = finished {
        tracing::warn!("The removed input track of clip {clip} is still here: {error}");
    }
}

/// Puts the track `bytes` a copy had back beside the video of `entry`; whether it went there. The
/// sidecar is read again under the clip's lock: a clip whose track was removed meanwhile gets none
/// (module doc, Removed for good), and one that has its track keeps it.
pub fn put_back(entry: &ClipEntry, bytes: &[u8]) -> io::Result<bool> {
    let _lock = ClipLock::take(entry.id)?;
    let path = input_path(&entry.video_path);
    if lock::read_now(&entry.sidecar_path, entry.id)?.input_removed || path.exists() {
        return Ok(false);
    }
    atomic::write(&path, bytes)?;
    Ok(true)
}

/// Deletes the file at `path`; one that is gone counts as deleted.
fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at_path(error, path)),
        _ => Ok(()),
    }
}

/// Takes the companion along with a video that is renamed from `old_video` to `new_video`; a
/// clip without one has nothing to take.
pub(super) fn follow_rename(old_video: &Path, new_video: &Path) -> io::Result<()> {
    let (old, new) = (input_path(old_video), input_path(new_video));
    match fs::rename(&old, &new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at_path(error, &old)),
        _ => Ok(()),
    }
}

/// A clip's companion while its video is cut (`super::replace`): the cut companion in the old one's
/// place, the old one kept beside it until the replace is through.
pub(super) struct InputSwap {
    /// The clip's companion.
    path: PathBuf,
    /// The cut companion. It goes with this unless it has the clip's name.
    cut: Option<Part>,
    /// The companion before the swap, under a temp name.
    old: Option<PathBuf>,
    /// Whether the cut companion took the clip's name.
    swapped: bool,
}

impl InputSwap {
    /// Moves the clip's companion aside and `cut` into its place. Without one the clip has none any
    /// more: the old track is of the old video. On an error the clip's companion is where it was.
    pub(super) fn begin(video_path: &Path, cut: Option<Part>) -> io::Result<Self> {
        let mut swap = Self { path: input_path(video_path), cut, old: None, swapped: false };
        if swap.path.exists() {
            let old = atomic::temp_path(&swap.path)?;
            fs::rename(&swap.path, &old).map_err(|e| at_path(e, &swap.path))?;
            swap.old = Some(old);
        }
        if let Some(cut) = &swap.cut {
            if let Err(error) = fs::rename(&cut.path, &swap.path) {
                let error = at_path(error, &cut.path);
                swap.undo();
                return Err(error);
            }
            swap.swapped = true;
        }
        Ok(swap)
    }

    /// Whether the clip has a companion now.
    pub(super) const fn has_track(&self) -> bool {
        self.swapped
    }

    /// Whether the clip had one before.
    pub(super) const fn had_track(&self) -> bool {
        self.old.is_some()
    }

    /// Puts the clip's companion back where it was before [`InputSwap::begin`]. The cut one goes
    /// under its own name: it is still open, and on some drives its place would not be free yet.
    pub(super) fn undo(self) {
        if self.swapped
            && let Some(cut) = &self.cut
            && let Err(error) = fs::rename(&self.path, &cut.path)
        {
            tracing::warn!("{} stays in the clip's place: {error}", cut.path.display());
        }
        if let Some(old) = &self.old
            && let Err(error) = fs::rename(old, &self.path)
        {
            tracing::error!(
                "The clip's input track before the trim is {} and could not take its name back: \
                 {error}",
                old.display()
            );
        }
    }

    /// The replace is through: the companion before it goes.
    pub(super) fn finish(self) {
        if let Some(old) = &self.old
            && let Err(error) = fs::remove_file(old)
        {
            tracing::warn!("The input track before the trim stays as {}: {error}", old.display());
        }
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
