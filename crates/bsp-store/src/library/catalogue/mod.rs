//! The catalogue: what the library knows of every clip, in one file all of Backspin's programs
//! share (`crate::AppPaths::catalogue_file`), so none of them reads the clips folder to know it.
//!
//! **The sidecars are the truth.** A row is what the disk said of one clip at one moment
//! ([`disk`]), and nothing is only in the catalogue: losing it loses nothing, and the next look
//! fills it again.
//!
//! # What a row holds
//! The stamps of the clip's sidecar, video and picture ([`listing::FileStamp`]), the sidecar's own
//! words, and what is asked for without reading those: the id, when it was made, its kind and its
//! game, and whether it needs a picture. The words are the file's, so a field a later Backspin
//! adds to a sidecar is there without a new layout.
//!
//! # Steps
//! A change of the library is a step: the writer writes the sidecar and then has the clip's files
//! read into its row ([`step`]), in one short transaction with a number of its own. Whoever knows
//! the library up to a step reads what came after it ([`Catalogue::read`]), and nothing else. The
//! step rings the readers' bells ([`bell`]).
//!
//! **Nobody's step hides another's.** A writer notes the catalogue's last step, reads the disk and
//! writes the row; when somebody else wrote the row in between, it reads the disk again. So the
//! last row written was read after every write before it, whoever was faster. **No file is touched
//! inside a transaction**: a drive that has to wake up holds nobody else up.
//!
//! **A picture is no news.** What a clip's picture was made for is in its row, so the one pass that
//! makes the missing ones asks for them ([`Catalogue::without_picture`]) instead of looking into
//! every file. No reader lists a clip otherwise for it, so no bell rings.
//!
//! **A step that does not reach the catalogue** (the disk of the local folder is full, the program
//! dies in between) fails no save: the sidecar stands, and the next look finds it.
//!
//! # A look
//! What Explorer, a sync program or a hand do to the folders no step says. A look
//! ([`Catalogue::look`]) lists the folders and reads the clips whose files are not as their rows
//! say. The app looks at its start and each time its window gets the focus. What a listing cannot
//! tell is a file that was replaced by one of the same length and the same time to 100 ns, as a
//! restored backup may be; deleting the catalogue's file reads everything anew. Every look rings the
//! bells, also one that found nothing: a writer may have died between its step and its ring.
//!
//! **A folder that is away** (its drive is out) keeps its rows, and none of them is the library's
//! until it is back ([`rows::Shelf`]). Another volume under the same letter is another place with rows
//! of its own.
//!
//! **What is compared without case** are the names of folders and clips ([`names`]); what is shown is how
//! the disk spells them.
//!
//! # Without a catalogue
//! When the file does not open, somebody holds it for longer than a wait, or a damaged one cannot be made
//! anew because another program has it open, the answer to that question comes from the files
//! themselves. Nothing is concluded from it: the next question tries the catalogue again. A look or a
//! step that failed is made up for by a look before the next reading, and as long as that fails too,
//! each reading is of the files. No process keeps a catalogue of its own, which nobody else would
//! see.
//!
//! # Bounds
//! The file takes about 1.5 KB for a clip, also for those of clips folders and drives of before. In
//! memory a process holds the connection and its page cache, 1 MB at most ([`database`]); clips are
//! in memory only where a caller keeps them.

mod bell;
mod database;
mod disk;
mod listing;
mod look;
pub(super) mod names;
mod rows;
#[cfg(test)]
pub(super) mod seams;
mod step;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_sqlite::{Database, Error};

use super::lock::ClipLock;
use super::view::sort_newest_first;
use super::{ClipEntry, LibraryScan, ScanNote, ScanProblem, scan};
use crate::{AppPaths, settings_file};
use disk::{OnDisk, Read};
use listing::Place;
use names::{Name, Root};
use rows::{Clips, Shelf, State, Stored};
use step::{Put, Step};

pub use bell::{Bell, Reader};
pub(crate) use database::LAYOUT;
pub use rows::Mark;

/// How often what others wrote meanwhile is read again before a step or a look gives up. Each time
/// somebody else came to an end, so many in a row are a fault and not a race.
const TRIES: usize = 16;

/// The catalogues this process has open, for its writers ([`step`]).
static OPEN: Mutex<Vec<Weak<Catalogue>>> = Mutex::new(Vec::new());

/// This process's hold of the library's catalogue (module doc).
#[derive(Debug)]
pub struct Catalogue {
    file: PathBuf,
    /// The clips folder and the fallback folder, once when they are one.
    roots: Vec<Root>,
    hold: Mutex<Hold>,
}

#[derive(Debug, Default)]
struct Hold {
    /// `None` when it was not opened yet, was let go ([`Catalogue::rest`]) or did not open.
    open: Option<Database>,
    /// A look or a step of this process did not come to its end, so the rows may be behind the files
    /// (module doc, Without a catalogue).
    is_behind: bool,
    /// The log said that it does not open; it says so once for each time.
    has_failed: bool,
}

/// A clip as the library lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub entry: ClipEntry,
    /// Its video is on this PC; else it is only on a copy.
    pub is_here: bool,
}

/// What a reader gets ([`Catalogue::read`]).
#[derive(Debug, Default)]
pub struct Reading {
    /// Where the reader is now; `None` without a catalogue, and then every read is whole.
    pub mark: Option<Mark>,
    /// `clips` is the whole library, in no order; else only the clips that changed.
    pub is_whole: bool,
    pub clips: Vec<Listed>,
    /// The clips that are the library's no more; none in a whole reading.
    pub gone: Vec<ClipId>,
    /// The files a whole reading left out.
    pub notes: Vec<ScanNote>,
}

/// What a step did.
#[derive(Debug, Default)]
struct Written {
    has_changed: bool,
    /// The clips somebody else was faster with.
    overtaken: Vec<PathBuf>,
    /// Each clip asked for is one.
    are_clips: bool,
}

/// The last clip of a [`Pictureless`] answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind((WallTime, ClipId));

/// Clips without a picture ([`Catalogue::without_picture`]).
#[derive(Debug, Default)]
pub struct Pictureless {
    pub clips: Vec<ClipEntry>,
    /// Where the next ones are; `None` after the last.
    pub behind: Option<Behind>,
}

impl Reading {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        !self.is_whole && self.clips.is_empty() && self.gone.is_empty()
    }
}

impl Catalogue {
    /// The catalogue of the library at `paths`, the one this process has already when it has one.
    /// While it is held, the writes of this process step into it. Nothing is opened yet.
    pub fn of(paths: &AppPaths) -> Arc<Self> {
        let mut roots = vec![Root::of(paths.clips_dir())];
        let fallback = Root::of(&paths.fallback_clips_dir());
        if fallback.key != roots[0].key {
            roots.push(fallback);
        }
        let file = paths.catalogue_file();
        let mut open = lock(&OPEN);
        open.retain(|own| own.strong_count() > 0);
        let known = open.iter().filter_map(Weak::upgrade);
        if let Some(own) = known.into_iter().find(|own| own.file == file && own.roots == roots) {
            return own;
        }
        let own = Arc::new(Self { file, roots, hold: Mutex::default() });
        open.push(Arc::downgrade(&own));
        own
    }

    /// The catalogue of the library where the settings at `paths` have it now.
    pub fn now(paths: &AppPaths) -> Arc<Self> {
        let storage = settings_file::load(paths).settings.storage;
        Self::of(&paths.clone().with_storage(&storage))
    }

    /// Looks at the folders (module doc, A look) and wakes every reader; what did not read. A look that
    /// did not come to its end is made up for by the next reading.
    pub fn look(&self) -> Vec<ScanNote> {
        self.looked().unwrap_or_default().notes
    }

    /// [`Self::look`] with all it found; `None` when it did not come to its end.
    fn looked(&self) -> Option<look::Look> {
        let look = look::at_folders(self);
        lock(&self.hold).is_behind = look.is_none();
        bell::ring(&self.file);
        look
    }

    /// Another program wrote these clips, or took them away, and may not know the catalogue: a step
    /// for it. Whether each of them is a clip now.
    pub fn written(&self, videos: &[PathBuf]) -> bool {
        let videos: Vec<&Path> = videos.iter().map(PathBuf::as_path).collect();
        let are_ours = videos.iter().all(|video| self.holds(video));
        are_ours && self.step(&videos).is_some_and(|written| written.are_clips)
    }

    /// Reads the clips at `videos` into their rows and says so.
    fn step(&self, videos: &[&Path]) -> Option<Written> {
        let videos = videos.iter().map(|video| (*video).to_owned()).collect();
        let written = self.refresh(videos);
        let Some(written) = written else {
            lock(&self.hold).is_behind = true;
            tracing::warn!("A change of the library waits for the next look at its folders.");
            return None;
        };
        #[cfg(test)]
        seams::at(seams::Moment::Written);
        if written.has_changed {
            bell::ring(&self.file);
        }
        Some(written)
    }

    /// What the library holds, or only what changed since `since`, the mark of the caller's last
    /// reading. It is whole when nobody can say what changed: for a first reading, after the
    /// catalogue was made anew, when a folder went away or came back, and for a reader too far behind. A
    /// library the catalogue does not know yet is looked at first.
    pub fn read(&self, since: Option<Mark>) -> Reading {
        let is_behind = lock(&self.hold).is_behind;
        for has_looked in [is_behind, true] {
            if has_looked && self.looked().is_none() {
                break;
            }
            match self.with(|own| own.read(|own| self.read_within(own, since))) {
                Some(Some(reading)) => return reading,
                Some(None) if !has_looked => {}
                _ => break,
            }
        }
        self.read_the_files()
    }

    /// The clip `id` as the library lists it.
    pub fn clip(&self, id: ClipId) -> Option<Listed> {
        match self.rows_of(id) {
            Some(stored) => settle(stored, &mut Vec::new()).pop().map(|(clip, _)| clip),
            None => self.read(None).clips.into_iter().find(|own| own.entry.id == id),
        }
    }

    /// The rows of the clip `id`; `None` without a catalogue, or before a look at the folders.
    fn rows_of(&self, id: ClipId) -> Option<Vec<Stored>> {
        if lock(&self.hold).is_behind {
            return None;
        }
        let find = |own: &Database| match Shelf::of(own, &self.roots)? {
            Some(ours) => Clips::of(own, &ours)?.find(id).map(Some),
            None => Ok(None),
        };
        self.with(|own| own.read(find))?
    }

    /// The clip `id` as the disk has it now, which had its video at `at` when somebody said so. `None`
    /// is the catalogue's word that it is gone: neither its files at `at` nor its row say so alone,
    /// for they may be on their way to another name. Such a rename is waited for, however long it
    /// takes (`library::lock`), and a name somebody gave it in Explorer is found by a look.
    pub fn find(&self, id: ClipId, at: &Path) -> Option<Listed> {
        let held = self
            .find_locked(id, at)
            .inspect_err(|error| tracing::warn!("The lock of clip {id}: {error}"));
        // The lock goes first. A clip whose files do not read now is still known.
        held.ok().and_then(|(_lock, found)| found).or_else(|| self.clip(id))
    }

    /// [`Self::find`] with the clip's lock, so what its files say holds while the caller has it. Only
    /// they count here. The look, which may read a whole library, runs without the lock: others
    /// write to the clip meanwhile, so its files are read again after it.
    pub(super) fn find_locked(
        &self,
        id: ClipId,
        at: &Path,
    ) -> io::Result<(ClipLock, Option<Listed>)> {
        let read = |video: &Path| {
            let entry = scan::read_listed(video).ok().filter(|entry| entry.id == id)?;
            Some(Listed { is_here: entry.video_path.exists(), entry })
        };
        let in_its_row =
            || read(&settle(self.rows_of(id)?, &mut Vec::new()).pop()?.0.entry.video_path);
        let lock = ClipLock::take_within(id, None)?;
        if let Some(found) = read(at).or_else(in_its_row) {
            return Ok((lock, Some(found)));
        }
        drop(lock);
        self.look();
        let known = self.clip(id);
        let lock = ClipLock::take_within(id, None)?;
        let found = known.and_then(|own| read(&own.entry.video_path).or_else(in_its_row));
        Ok((lock, found))
    }

    /// The next clips whose video is here without a picture of it as it is now, newest first: about
    /// `most`, from the one behind `last` on, where the answer before ended.
    pub fn without_picture(&self, last: Option<Behind>, most: usize) -> Pictureless {
        let known = self.with(|own| own.read(|own| self.pictureless(own, last, most)));
        // Without a catalogue, all of them at once: nobody reads every file for each part.
        known.flatten().unwrap_or_else(|| {
            let mut clips = Vec::new();
            for (own, needs_picture) in self.listed_files(&mut Vec::new()) {
                let place = (own.entry.sidecar.created, own.entry.id);
                if needs_picture && last.is_none_or(|last| place < last.0) {
                    clips.push(own.entry);
                }
            }
            sort_newest_first(&mut clips);
            Pictureless { clips, behind: None }
        })
    }

    fn pictureless(
        &self,
        database: &Database,
        last: Option<Behind>,
        most: usize,
    ) -> Result<Option<Pictureless>, Error> {
        let Some(ours) = Shelf::of(database, &self.roots)? else { return Ok(None) };
        let mut find = Clips::of(database, &ours)?;
        let asked = rows::without_picture(database, last.map(|last| last.0), most)?;
        let behind = asked.last().filter(|_| asked.len() == most).map(|last| Behind(*last));
        let mut clips = Vec::new();
        for (created, id) in asked {
            // The one the library lists of the clip's copies, at its own place.
            match settle(find.find(id)?, &mut Vec::new()).pop() {
                Some((own, true)) if own.entry.sidecar.created == created => clips.push(own.entry),
                _ => {}
            }
        }
        Ok(Some(Pictureless { clips, behind }))
    }

    /// The bell of `reader`, the one of this session that reads this library as that.
    pub fn bell(&self, reader: Reader) -> io::Result<Bell> {
        Bell::of(reader, &self.file)
    }

    /// Lets go of the file and what is in memory of it, until the next question.
    pub fn rest(&self) {
        lock(&self.hold).open = None;
    }

    /// [`Self::read`] in one transaction, so the mark is the one of the rows; `None` while a root wants a
    /// look first.
    fn read_within(
        &self,
        database: &Database,
        since: Option<Mark>,
    ) -> Result<Option<Reading>, Error> {
        let Some(ours) = Shelf::of(database, &self.roots)? else { return Ok(None) };
        let state = rows::state(database)?;
        let mark = ours.mark(state);
        let follows = |since: &Mark| {
            (since.generation, since.epochs) == (mark.generation, mark.epochs)
                && (state.floor..=mark.seq).contains(&since.seq)
        };
        let mut reading = Reading { mark: Some(mark), ..Reading::default() };
        if let Some(since) = since.filter(follows) {
            let mut find = Clips::of(database, &ours)?;
            for id in rows::changed_since(database, since.seq)? {
                match settle(find.find(id)?, &mut Vec::new()).pop() {
                    Some((clip, _)) => reading.clips.push(clip),
                    None => reading.gone.push(id),
                }
            }
        } else {
            reading.is_whole = true;
            let clips = settle(rows::all(database, &ours)?, &mut reading.notes);
            reading.clips = clips.into_iter().map(|(clip, _)| clip).collect();
        }
        Ok(Some(reading))
    }

    /// The whole library from its files (module doc, Without a catalogue).
    fn read_the_files(&self) -> Reading {
        let mut reading = Reading { is_whole: true, ..Reading::default() };
        let clips = self.listed_files(&mut reading.notes);
        reading.clips = clips.into_iter().map(|(clip, _)| clip).collect();
        reading
    }

    /// Reads every clip under the roots from its files; with each whether it needs a picture.
    fn listed_files(&self, notes: &mut Vec<ScanNote>) -> Vec<(Listed, bool)> {
        let mut stored = Vec::new();
        for root in &self.roots {
            let place = listing::of_root(root, &self.roots, notes);
            let Place::Here { folders, .. } = place else { continue };
            for folder in folders {
                for files in folder.clips.values().filter(|files| files.sidecar.is_some()) {
                    let video = folder.path.join(format!("{}.mp4", files.stem));
                    let disk = disk::read(&video, &root.path).disk;
                    stored.extend(Stored::of_file((video, files.has_input), disk, notes));
                }
            }
        }
        settle(stored, notes)
    }

    /// Reads the clips at `videos` from the disk into their rows, until nobody was faster (module
    /// doc, Steps); `None` when they did not get there.
    fn refresh(&self, videos: Vec<PathBuf>) -> Option<Written> {
        let mut all = Written { are_clips: true, ..Written::default() };
        // A rename that only changes the case of a name leaves nothing behind: one clip has both.
        let mut left: Vec<PathBuf> = Vec::new();
        for video in videos {
            let name = Name::of(&video);
            left.retain(|own| Name::of(own) != name);
            left.push(video);
        }
        for _ in 0..TRIES {
            if left.is_empty() {
                return Some(all);
            }
            let seen = self.with(rows::state)?;
            let read = self.read_disk(&left);
            #[cfg(test)]
            seams::at(seams::Moment::Read);
            let written =
                self.with(|own| own.write(|own| self.write(own, (&left, &read), seen)))?;
            all.has_changed |= written.has_changed;
            all.are_clips &= written.are_clips;
            left = written.overtaken;
        }
        tracing::warn!("Others were faster with a clip each time it was read.");
        None
    }

    /// What the disk says now of the clips at `videos`.
    fn read_disk(&self, videos: &[PathBuf]) -> Vec<Read> {
        let read = |video: &PathBuf| {
            let name = Name::of(video);
            let is_over = |root: &&Root| name.as_ref().is_some_and(|name| name.is_in(root));
            let root = self.roots.iter().find(is_over).map(|root| root.path.as_path());
            disk::read(video, root.unwrap_or(video.parent().unwrap_or(video)))
        };
        videos.iter().map(read).collect()
    }

    /// Writes what the disk said of the clips at `videos` as one step ([`Step::put`]); it was read after
    /// the catalogue stood where `seen` says, and the caller holds the write lock.
    fn write(
        &self,
        own: &Database,
        (videos, read): (&[PathBuf], &[Read]),
        seen: State,
    ) -> Result<Written, Error> {
        let mut written = Written { are_clips: true, ..Written::default() };
        if !seen.holds(rows::state(own)?) {
            written.overtaken = videos.to_vec();
            return Ok(written);
        }
        let mut step = Step::begin(own)?;
        // The folders of these clips by the volume that was asked.
        let mut folders = HashMap::new();
        for (video, read) in videos.iter().zip(read) {
            let Some(name) = Name::of(video).filter(|_| self.holds(video)) else {
                written.are_clips = false;
                continue;
            };
            let put = step.put(&name, read, seen.seq)?;
            written.are_clips &=
                matches!(put, Put::Overtaken) || matches!(read.disk, OnDisk::Clip(_));
            if matches!(put, Put::Overtaken) {
                written.overtaken.push(video.clone());
            }
            if let Some(volume) = read.volume {
                folders.insert((name.folder.clone(), volume), name);
            }
        }
        written.has_changed = step.end()?;
        for ((_, volume), name) in folders {
            written.has_changed |= step::wants_a_look(own, &name, volume)?;
        }
        Ok(written)
    }

    /// Runs `work` on the open catalogue, opening it first; `None` when it does not open now, or when
    /// the work failed, which the log says. A damaged file is made anew and the work runs once more.
    fn with<T>(&self, mut work: impl FnMut(&Database) -> Result<T, Error>) -> Option<T> {
        let mut hold = lock(&self.hold);
        if hold.open.is_none() {
            self.take(&mut hold, database::open(&self.file));
        }
        let error = match work(hold.open.as_ref()?) {
            Ok(done) => return Some(done),
            Err(error) => error,
        };
        tracing::warn!("The library's catalogue: {error}");
        if !error.is_damaged() {
            return None;
        }
        hold.open = None;
        self.take(&mut hold, database::make_anew(&self.file));
        let again = work(hold.open.as_ref()?);
        again.inspect_err(|error| tracing::warn!("The library's catalogue: {error}")).ok()
    }

    fn take(&self, hold: &mut Hold, opened: io::Result<Database>) {
        let had_failed = std::mem::replace(&mut hold.has_failed, opened.is_err());
        hold.open = opened
            .inspect_err(|error| {
                if !had_failed {
                    tracing::warn!(
                        "The library reads its files, without the catalogue {}: {error}",
                        self.file.display()
                    );
                }
            })
            .ok();
    }

    /// Whether the clip whose video is at `video` is one of this library's.
    fn holds(&self, video: &Path) -> bool {
        Name::of(video).is_some_and(|name| self.roots.iter().any(|root| name.is_in(root)))
    }
}

/// The clips of `stored`, each once: a copied sidecar is a duplicate of the first by its path,
/// and one beside its video wins over one without. A sidecar whose video is missing is a clip only
/// on a copy when it records one that stands for it. What is left out is in `notes`. With each whether it
/// needs a picture.
fn settle(mut stored: Vec<Stored>, notes: &mut Vec<ScanNote>) -> Vec<(Listed, bool)> {
    stored.sort_by(|a, b| {
        a.video.is_none().cmp(&b.video.is_none()).then_with(|| a.video_path.cmp(&b.video_path))
    });
    let mut seen = HashSet::with_capacity(stored.len());
    let mut clips = Vec::with_capacity(stored.len());
    for own in stored {
        let sidecar_path = disk::sidecar_path(&own.video_path);
        let mut left_out = |path, problem| notes.push(ScanNote { path, problem });
        let sidecar = match own.sidecar {
            Ok(sidecar) => sidecar,
            Err(why) => {
                left_out(sidecar_path, ScanProblem::NotASidecar(why));
                continue;
            }
        };
        let placed = match (own.video, sidecar.standing_copy()) {
            (Some(video), _) => (video.size(), video.modified()),
            (None, Some(copy)) => (copy.size, copy.file_modified),
            (None, None) => {
                left_out(sidecar_path, ScanProblem::VideoMissing);
                continue;
            }
        };
        if !seen.insert(sidecar.id) {
            left_out(sidecar_path, ScanProblem::DuplicateId(sidecar.id));
            continue;
        }
        let entry = scan::listed(sidecar, (own.video_path, sidecar_path), placed);
        clips.push((Listed { entry, is_here: own.video.is_some() }, own.needs_picture));
    }
    clips
}

/// Has what the disk says now of the clips whose videos are, or were, at `videos` read into the
/// catalogue this process holds of their library (module doc, Steps). Every writer of this crate
/// calls it after its write; without a catalogue the next look of any process finds the change.
pub(super) fn step(videos: &[&Path]) {
    for own in open_for(videos) {
        // Without a catalogue the next reading finds it in the files.
        let _written = own.step(videos);
    }
}

/// The catalogues this process has open of a library that holds one of `videos`.
fn open_for(videos: &[&Path]) -> Vec<Arc<Catalogue>> {
    let open = lock(&OPEN);
    let open = open.iter().filter_map(Weak::upgrade);
    open.filter(|own| videos.iter().any(|video| own.holds(video))).collect()
}

/// The library at `paths` after a look at its folders.
pub(super) fn whole(paths: &AppPaths) -> LibraryScan {
    let catalogue = Catalogue::of(paths);
    // What a look that did not come to its end left in the catalogue is no fresh answer.
    let (look, reading) = match catalogue.looked() {
        Some(look) => (look, catalogue.read(None)),
        None => (look::Look::default(), catalogue.read_the_files()),
    };
    let mut library =
        LibraryScan { notes: look.notes, parsed: look.parsed, ..LibraryScan::default() };
    library.notes.extend(reading.notes);
    for own in reading.clips {
        let list = if own.is_here { &mut library.entries } else { &mut library.remote_only };
        list.push(own.entry);
    }
    sort_newest_first(&mut library.entries);
    sort_newest_first(&mut library.remote_only);
    library
}

fn lock<T>(own: &Mutex<T>) -> MutexGuard<'_, T> {
    own.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod moment_tests;
#[cfg(test)]
#[path = "catalogue_tests.rs"]
mod tests;
