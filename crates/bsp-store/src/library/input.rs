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
//!   a hidden name (`.….cut`) until that clip stands there. The program that writes it holds it
//!   all the time, so one that nobody holds was left by a program that died, and the next look at
//!   the folders deletes it. Only where the new clip was published with it, it becomes the track of
//!   that very clip (`super::proven`, Work under way).
//! - **No companion is a state**, not an error: clips from before the input layer, clips of a
//!   game whose input recording is off. A companion alone is no clip; the scan never looks at
//!   one.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;

#[cfg(test)]
use super::catalogue;
use super::catalogue::Catalogue;
use super::lock::{self, ClipLock};
use super::ops::{self, file_name};
use super::proven::{self, FileIdentity, HeldClip, HeldFile, Noted, UnderWay, held, read_own};
use super::{ClipEntry, NotProven};
use crate::{at_path, atomic};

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
pub fn remove_input(library: &Catalogue, entry: &ClipEntry) -> io::Result<ClipEntry> {
    let HeldClip { lock: _lock, entry: now, sidecar, .. } =
        HeldClip::of(entry.id, &entry.video_path)?;
    // It is written anew with the mark.
    drop(sidecar);
    // Held before the mark, so nothing keeps it after it.
    let track = held(&input_path(&now.video_path))?;
    let sidecar = lock::change_file(&now.sidecar_path, now.id, |sidecar| {
        sidecar.overlay = None;
        sidecar.input_removed = true;
    })?;
    let deleted = track.map_or(Ok(()), HeldFile::delete);
    library.step(&[&now.video_path]);
    deleted?;
    Ok(ClipEntry { sidecar, ..now })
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
    /// `None` once the clip has it.
    held: Option<HeldFile>,
}

impl Part {
    /// An empty one for the new clip at `video`; the caller writes it to [`Self::file`].
    pub fn new(video: &Path) -> io::Result<Self> {
        let path = staged_path(video)?;
        let new = HeldFile::open_to_write(&path, File::options().create_new(true));
        Ok(Self { held: Some(new.map_err(|error| at_path(error, &path))?) })
    }

    fn held(&self) -> &HeldFile {
        self.held.as_ref().expect("a part is held until its clip has it")
    }

    pub fn file(&self) -> &File {
        self.held().file()
    }

    pub fn path(&self) -> &Path {
        self.held().path()
    }

    /// It as it is written down, once it is whole.
    fn noted(&self) -> io::Result<Noted> {
        // The time of a file that is still open for a write is not told for good yet, unless
        // somebody sets it \[docs: `GetFileTime`, `SetFileTime`\].
        self.file().set_modified(self.file().metadata()?.modified()?)?;
        Noted::of(self.file())
    }

    /// Gives it the name `to`, where no file may be. It still goes with this ([`Self::stays`]).
    fn rename(&mut self, to: &Path) -> io::Result<()> {
        let held = self.held.as_mut().expect("a part is held until its clip has it");
        held.rename(to).map_err(|error| at_path(error, to))
    }

    /// Its clip has it.
    fn stays(mut self) {
        self.held = None;
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Some(Err(error)) = self.held.take().map(HeldFile::delete) {
            tracing::warn!("A part of an input track stays in its clip's folder: {error}");
        }
    }
}

/// The name of a new [`Part`] for the clip at `video`: `.<stem>.bspinput.<process>-<number>.cut`.
fn staged_path(video: &Path) -> io::Result<PathBuf> {
    Ok(atomic::temp_path(&input_path(video))?.with_extension(STAGED))
}

/// The stem of the clip that the [`Part`] called `name` is for; `None` for every name [`staged_path`]
/// does not give, which is somebody else's file.
pub(super) fn part_of(name: &str) -> Option<&str> {
    let (name, written) =
        name.strip_prefix('.')?.strip_suffix(STAGED)?.strip_suffix('.')?.rsplit_once('.')?;
    let stem = name.strip_suffix(EXTENSION)?.strip_suffix('.')?;
    (!stem.is_empty() && is_a_writers(written)).then_some(stem)
}

/// Whether `written` is `<process>-<number>` as a hidden name of ours says who made it.
fn is_a_writers(written: &str) -> bool {
    let is_ours = |own: &str| own.parse::<u64>().is_ok_and(|number| number.to_string() == own);
    written.split_once('-').is_some_and(|(process, number)| is_ours(process) && is_ours(number))
}

/// [`super::write_new`] for a clip made of the clip of `source`, with `part` as its input track. The
/// new clip is one nothing marks as without input, so it gets the part only while the other clip
/// has the track ([`Source`]), and what was drawn of a track goes where there is none; an overlay that
/// is off stays so, or the clip would follow its game's. No one can remove the track until the new
/// clip stands with it, and nobody changes the new clip until its own track stands: both locks are
/// held, the one of the clip that nobody knows yet last.
pub fn write_new_with(
    mut sidecar: Sidecar,
    video: &Path,
    (source, part): (&mut Source, Option<Part>),
) -> io::Result<ClipEntry> {
    let _source = source.ask()?;
    let part = part.filter(|_| matches!(source.track, Track::Open(_)));
    let Some(mut part) = part else {
        if !matches!(source.track, Track::None) {
            tracing::info!("{} gets no input track: its clip has none.", file_name(video));
            sidecar.overlay = sidecar.overlay.filter(|own| !own.on);
        }
        return super::write_new(&source.library, &sidecar, video);
    };
    // Only a look can have it, for a moment.
    let _own = ClipLock::take_within(sidecar.id, None)?;
    // The sidecar first: when the program dies in between, the next look gives the clip its track.
    let under_way = UnderWay::track(sidecar.id, video, part.path())?;
    let published = ops::publish(&sidecar, video).and_then(|entry| {
        #[cfg(test)]
        catalogue::seams::at(catalogue::seams::Moment::Published);
        part.rename(&input_path(video)).inspect_err(|_| withdraw(&entry))?;
        part.stays();
        Ok(entry)
    });
    under_way.over();
    let entry = published?;
    source.library.step(&[video]);
    Ok(entry)
}

/// Takes the sidecar of a new clip back that did not get all of its files: without it, it is none.
/// The caller holds the clip's lock.
fn withdraw(entry: &ClipEntry) {
    let own = proven::held_sidecar(entry.id, &entry.video_path).map_err(io::Error::from);
    if let Err(error) = own.and_then(|(own, _)| own.delete()) {
        tracing::warn!("The sidecar of a clip that was not made stays: {error}");
    }
}

/// Deletes the companion a removal left when its process died (module doc, Removed for good). A
/// clip another writer holds, or a file that cannot go, is the next look's.
pub(super) fn finish_removal(clip: ClipId, video: &Path) {
    let finished =
        ClipLock::take_within(clip, Some(Duration::ZERO)).and_then(|_lock| {
            match read_own(clip, video) {
                Ok(now) if now.input_removed => {
                    held(&input_path(video))?.map_or(Ok(()), HeldFile::delete)
                }
                Ok(_) | Err(NotProven::NotThere | NotProven::Anothers) => Ok(()),
                Err(NotProven::CannotTell(error)) => Err(error),
            }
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
    // The track may wait under a hidden name.
    proven::end_of(entry.id, &entry.video_path)?;
    if read_own(entry.id, &entry.video_path)?.input_removed {
        return Ok(false);
    }
    match atomic::write_new(&input_path(&entry.video_path), bytes) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        written => written.map(|()| true),
    }
}

/// A clip's companion while its video is cut (`super::replace`): the cut companion in the old one's
/// place, the old one kept beside it until the replace is through. Both are held all the time.
pub(super) struct InputSwap {
    /// The clip's companion.
    path: PathBuf,
    /// The one before the swap, and the hidden name it waits under.
    old: Option<(HeldFile, PathBuf)>,
    /// The cut one, and the hidden name it comes from. It goes with this until the swap is through.
    new: Option<(Part, PathBuf)>,
}

impl InputSwap {
    /// Holds the companion of the clip at `video_path` and `cut`, which is to take its place. Without
    /// one the clip will have none: the old track is of the old video. Nothing has moved yet.
    pub(super) fn of(video_path: &Path, cut: Option<Part>) -> io::Result<Self> {
        let path = input_path(video_path);
        let aside = atomic::temp_path(&path)?;
        let old = held(&path)?.map(|old| (old, aside));
        let new = cut.map(|cut| {
            let from = cut.path().to_owned();
            (cut, from)
        });
        Ok(Self { path, old, new })
    }

    /// Whether the clip will have a companion.
    pub(super) const fn has_track(&self) -> bool {
        self.new.is_some()
    }

    /// Whether the clip had one before.
    pub(super) const fn had_track(&self) -> bool {
        self.old.is_some()
    }

    /// The old one and the new one as they are written down before they move, each with its hidden name.
    pub(super) fn noted(&self) -> io::Result<[Option<(&Path, Noted)>; 2]> {
        let old = self
            .old
            .as_ref()
            .map(|(old, aside)| Ok::<_, io::Error>((&**aside, Noted::of(old.file())?)));
        let new = self.new.as_ref().map(|(new, from)| Ok::<_, io::Error>((&**from, new.noted()?)));
        Ok([old.transpose()?, new.transpose()?])
    }

    /// Moves the clip's companion aside and the cut one into its place; the caller ends a failure with
    /// [`Self::undo`].
    pub(super) fn swap(&mut self) -> io::Result<()> {
        if let Some((old, aside)) = &mut self.old {
            old.rename(aside).map_err(|error| at_path(error, &self.path))?;
            #[cfg(test)]
            catalogue::seams::at(catalogue::seams::Moment::Moved);
        }
        if let Some((new, _)) = &mut self.new {
            new.rename(&self.path)?;
            #[cfg(test)]
            catalogue::seams::at(catalogue::seams::Moment::Moved);
        }
        Ok(())
    }

    /// Puts the clip's companion back where it was; whether it is there. The cut one goes, under its
    /// own name: it is still open, and on some drives its place would not be free yet.
    pub(super) fn undo(self) -> bool {
        if let Some((mut new, from)) = self.new
            && new.path() == self.path
            && let Err(error) = new.rename(&from)
        {
            tracing::warn!("{} stays in the clip's place: {error}", from.display());
        }
        let Some((mut old, aside)) = self.old.filter(|(old, _)| old.path() != self.path) else {
            return true;
        };
        let back = old.rename(&self.path);
        if let Err(error) = &back {
            tracing::error!(
                "The clip's input track before the trim is {} and could not take its name back: \
                 {error}",
                aside.display()
            );
        }
        back.is_ok()
    }

    /// The replace is through: the companion before it goes. Whether it did.
    pub(super) fn finish(self) -> bool {
        self.new.into_iter().for_each(|(new, _)| new.stays());
        let gone = self.old.map_or(Ok(()), |(old, _)| old.delete());
        if let Err(error) = &gone {
            tracing::warn!("The input track before the trim stays under a hidden name: {error}");
        }
        gone.is_ok()
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
