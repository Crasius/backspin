//! The catalogue: what the library knows of every clip, in one file all of Backspin's programs
//! share (`crate::AppPaths::catalogue_file`), so none of them reads the clips folder to know it.
//!
//! **The sidecars are the truth.** A row is what the disk said of one clip at one moment
//! (`disk`), and nothing is only in the catalogue: losing it loses nothing, and the next look
//! fills it again.
//!
//! # What a row holds
//! The stamps of the clip's sidecar, video and picture (`listing::FileStamp`), the sidecar's own
//! words, and what is asked for without reading those: the id, when it was made, its kind and its
//! game, and whether it needs a picture. The words are the file's, so a field a later Backspin
//! adds to a sidecar is there without a new layout.
//!
//! # Steps
//! A change of the library is a step: the writer writes the sidecar and then has the clip's files
//! read into its row (`step`), in one short transaction with a number of its own. Whoever knows
//! the library up to a step reads what came after it ([`Catalogue::read`]), and nothing else. The
//! step rings the readers' bells (`bell`).
//!
//! **Every writer has the catalogue in its hand.** A program takes its hold of it once, where it starts
//! ([`Catalogue::of`]), and hands it to everybody in it who reads or writes clips; each function of this
//! crate that changes a clip asks for it. So there is no change that nobody hears of, also in a program
//! that reads no clip itself.
//!
//! **Nobody's step hides another's.** A writer notes the catalogue's last step, reads the disk and
//! writes the row; when somebody else wrote the row in between, it reads the disk again. So the
//! last row written was read after every write before it, whoever was faster. A step of a clip whose files are
//! as they were counts as well: they may have been others in between, and somebody has read those. **No file is touched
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
//! restored backup may be; deleting the catalogue's file reads everything anew. Every look that comes to
//! its end rings the bells, also one that found nothing: a writer may have died between its step and its
//! ring.
//!
//! **A folder that is away** (its drive is out) keeps its rows, and none of them is the library's
//! until it is back (`rows::Shelf`). Another volume under the same letter is another place with rows
//! of its own.
//!
//! **What is compared without case** are the names of folders and clips (`names`); what is shown is how
//! the disk spells them.
//!
//! # Without a catalogue
//! When the file does not open, somebody holds it for longer than a wait, or a damaged one cannot be made
//! anew because another program has it open, the answer to that question comes from the files
//! themselves. Nothing is concluded from it: the next question tries the catalogue again. A look or a
//! step that failed is made up for by a look before the next reading, and as long as that fails too,
//! each reading is of the files. Such a look rings nobody, for who hears it would only fail again. No process
//! keeps a catalogue of its own, which nobody else would see.
//!
//! # Bounds
//! The file takes about 1.5 KB for a clip, also for those of clips folders and drives of before. In
//! memory a process holds the connection and its page cache, 1 MB at most (`database`); clips are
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
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_model::ids::ClipId;
use bsp_model::settings::StorageSettings;
use bsp_model::time::WallTime;
use bsp_sqlite::{Database, Error};

use super::lock::ClipLock;
use super::view::sort_newest_first;
use super::{ClipEntry, LibraryScan, ScanNote, ScanProblem, scan};
#[cfg(not(test))]
use crate::platform::volume_serial;
use crate::{AppPaths, settings_file};
use disk::{OnDisk, Read, Under};
use listing::{FileStamp, Found};
use names::{Name, Root};
use rows::{Clips, Shelf, State, Stored};
#[cfg(test)]
use seams::volume_serial;
use step::{Put, Step};

pub use bell::{Bell, Reader};
pub(crate) use database::LAYOUT;
#[cfg(any(test, feature = "test-support"))]
pub(super) use database::key;
pub use rows::Mark;

/// How often what others wrote meanwhile is read again before a step or a look gives up. Each time
/// somebody else came to an end, so many in a row are a fault and not a race.
const TRIES: usize = 16;

/// This process's hold of the library's catalogue (module doc).
#[derive(Debug)]
pub struct Catalogue {
    file: PathBuf,
    place: Mutex<Place>,
    hold: Mutex<Hold>,
    /// A test's folder goes after the file that is open in it.
    #[cfg(any(test, feature = "test-support"))]
    _folder: Option<bsp_model::scratch::Folder>,
}

/// Where the library is; the user may choose another clips folder.
#[derive(Debug)]
struct Place {
    paths: AppPaths,
    roots: Arc<[Root]>,
}

impl Place {
    fn of(paths: AppPaths) -> Self {
        let clips = Root::of(paths.clips_dir());
        let fallback = Root::of(&paths.fallback_clips_dir());
        let roots = if fallback.key == clips.key { vec![clips] } else { vec![clips, fallback] };
        Self { paths, roots: roots.into() }
    }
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
    /// A program's hold of the library at `paths` (module doc, Steps). Nothing is opened yet.
    pub fn of(paths: &AppPaths) -> Arc<Self> {
        let file = paths.catalogue_file();
        Arc::new(Self {
            place: Mutex::new(Place::of(paths.clone())),
            hold: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            _folder: bsp_model::scratch::Folder::around(&file),
            file,
        })
    }

    /// The clips are where `storage` has them from now on. Whoever reads gets the whole library there.
    pub fn follow(&self, storage: &StorageSettings) {
        let mut place = lock(&self.place);
        let paths = place.paths.clone().with_storage(storage);
        if paths != place.paths {
            *place = Place::of(paths);
        }
    }

    /// [`Self::follow`] what the settings say now, for a program that nobody tells of a change.
    pub fn now(&self) -> &Self {
        self.follow(&settings_file::load(&self.paths()).settings.storage);
        self
    }

    /// The data folders, with the clips folder as it is now.
    pub fn paths(&self) -> AppPaths {
        lock(&self.place).paths.clone()
    }

    /// The clips folder and the fallback folder, once when they are one. Who works on it for longer keeps
    /// to these, whatever the user chooses meanwhile.
    fn roots(&self) -> Arc<[Root]> {
        Arc::clone(&lock(&self.place).roots)
    }

    /// Looks at the folders (module doc, A look) and wakes every reader; what did not read. A look that
    /// did not come to its end is made up for by the next reading.
    pub fn look(&self) -> Vec<ScanNote> {
        self.looked().unwrap_or_default().notes
    }

    /// [`Self::look`] with all it found; `None` when it did not come to its end.
    fn looked(&self) -> Option<look::Look> {
        let mut left = database::end_before(&self.file);
        let mut look = look::at_folders(self);
        lock(&self.hold).is_behind = look.is_none();
        if let Some(look) = &mut look {
            look.notes.append(&mut left);
            bell::ring(&self.file);
        }
        look
    }

    /// Another program wrote these clips, or took them away, and may not know the catalogue: a step
    /// for it. Whether each of them is a clip now.
    pub fn written(&self, videos: &[PathBuf]) -> bool {
        self.step(&videos.iter().map(PathBuf::as_path).collect::<Vec<_>>())
    }

    /// Has what the disk says now of the clips whose videos are, or were, at `videos` read into their
    /// rows and says so (module doc, Steps); whether each of them is a clip now. Every writer of this
    /// crate calls it after its write. When it does not get there, the next reading finds the change.
    pub(super) fn step(&self, videos: &[&Path]) -> bool {
        let videos = videos.iter().map(|video| (*video).to_owned()).collect();
        let written = self.refresh(&self.roots(), videos);
        let Some(written) = written else {
            lock(&self.hold).is_behind = true;
            tracing::warn!("A change of the library waits for the next look at its folders.");
            return false;
        };
        #[cfg(test)]
        seams::at(seams::Moment::Written);
        if written.has_changed {
            bell::ring(&self.file);
        }
        written.are_clips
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
            let roots = self.roots();
            match self.with(|own| own.read(|own| read_within(own, &roots, since))) {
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
        let roots = self.roots();
        let find = |own: &Database| match Shelf::of(own, &roots)? {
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

    /// Whether somebody could see a clip at `video` now, whose files were on `volume`: a drive that is out,
    /// or another one under its letter, says nothing of the files that are not on it.
    pub(super) fn reaches(&self, video: &Path, volume: Option<u32>) -> bool {
        let roots = self.roots();
        let Some(name) = Name::of(video) else { return false };
        let Some(root) = roots.iter().find(|root| name.is_in(root)) else { return false };
        // A game's folder that is gone was one of the clips folder's, if it did not lead elsewhere.
        let mut now = [video.parent(), Some(&root.path)].into_iter().flatten().map(volume_serial);
        now.find_map(Result::ok).is_some_and(|now| volume.is_none_or(|was| was == now))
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
        let roots = self.roots();
        let known = self.with(|own| own.read(|own| pictureless(own, &roots, last, most)));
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

    /// The bell of `reader`, the one of this session that reads this library as that.
    pub fn bell(&self, reader: Reader) -> io::Result<Bell> {
        Bell::of(reader, &self.file)
    }

    /// Lets go of the file and what is in memory of it, until the next question.
    pub fn rest(&self) {
        lock(&self.hold).open = None;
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
        let roots = self.roots();
        for root in roots.iter() {
            let place = listing::of_root(root, &roots, (notes, &mut Vec::new()));
            let Found::Here { folders, .. } = place else { continue };
            let under = Under::of(&root.path);
            for folder in folders {
                for files in folder.clips.values().filter(|files| files.sidecar.is_some()) {
                    let video = folder.path.join(&files.name).with_extension("mp4");
                    let read = disk::read(&video, &under);
                    stored.extend(Stored::of_file(video, read, notes));
                }
            }
        }
        settle(stored, notes)
    }

    /// Reads the clips at `videos` from the disk into their rows, until nobody was faster (module
    /// doc, Steps); `None` when they did not get there.
    fn refresh(&self, roots: &[Root], videos: Vec<PathBuf>) -> Option<Written> {
        let mut all = Written { are_clips: true, ..Written::default() };
        // A rename that only changes the case of a name leaves nothing behind: one clip has both, and the
        // last one is how it is spelled now.
        let mut names = HashSet::with_capacity(videos.len());
        let mut left = videos;
        left.reverse();
        left.retain(|own| names.insert(Name::of(own)));
        left.reverse();
        for _ in 0..TRIES {
            if left.is_empty() {
                return Some(all);
            }
            let seen = self.with(rows::state)?;
            let read = read_disk(roots, &left);
            #[cfg(test)]
            seams::at(seams::Moment::Read);
            let written =
                self.with(|own| own.write(|own| write(own, roots, (&left, &read), seen)))?;
            all.has_changed |= written.has_changed;
            all.are_clips &= written.are_clips;
            left = written.overtaken;
        }
        tracing::warn!("Others were faster with a clip each time it was read.");
        None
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
}

/// What the disk says now of the clips at `videos`.
fn read_disk(roots: &[Root], videos: &[PathBuf]) -> Vec<Read> {
    let mut under: Vec<Option<Under<'_>>> = roots.iter().map(|_| None).collect();
    let read = |video: &PathBuf| {
        let name = Name::of(video);
        let is_over = |(root, _): &(&Root, _)| name.as_ref().is_some_and(|own| own.is_in(root));
        match roots.iter().zip(&mut under).find(is_over) {
            Some((root, under)) => {
                disk::read(video, under.get_or_insert_with(|| Under::of(&root.path)))
            }
            None => disk::read(video, &Under::of(video.parent().unwrap_or(video))),
        }
    };
    videos.iter().map(read).collect()
}

/// Writes what the disk said of the clips at `videos` as one step ([`Step::put`]); it was read after
/// the catalogue stood where `seen` says, and the caller holds the write lock.
fn write(
    own: &Database,
    roots: &[Root],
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
        let Some(name) = Name::of(video).filter(|name| roots.iter().any(|root| name.is_in(root)))
        else {
            written.are_clips = false;
            continue;
        };
        let put = step.put(&name, read, seen.seq)?;
        written.are_clips &= matches!(put, Put::Overtaken) || matches!(read.disk, OnDisk::Clip(_));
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

/// [`Catalogue::read`] in one transaction, so the mark is the one of the rows; `None` while a root wants a
/// look first.
fn read_within(
    database: &Database,
    roots: &[Root],
    since: Option<Mark>,
) -> Result<Option<Reading>, Error> {
    let Some(ours) = Shelf::of(database, roots)? else { return Ok(None) };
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

/// [`Catalogue::without_picture`] in one transaction; `None` while a root wants a look first.
fn pictureless(
    database: &Database,
    roots: &[Root],
    last: Option<Behind>,
    most: usize,
) -> Result<Option<Pictureless>, Error> {
    let Some(ours) = Shelf::of(database, roots)? else { return Ok(None) };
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

/// The clips of `stored`, each once: a copied sidecar is a duplicate of the first by its path,
/// and one beside its video wins over one without. A sidecar whose video is missing is a clip only
/// on a copy when it records one that stands for it. What is left out is in `notes`. With each whether it
/// needs a picture.
fn settle(mut stored: Vec<Stored>, notes: &mut Vec<ScanNote>) -> Vec<(Listed, bool)> {
    stored.sort_by(|a, b| {
        let is_away = |own: &Stored| own.files.video.is_none();
        is_away(a).cmp(&is_away(b)).then_with(|| a.video_path.cmp(&b.video_path))
    });
    let mut seen = HashSet::with_capacity(stored.len());
    let mut clips = Vec::with_capacity(stored.len());
    for own in stored {
        let sidecar_path = own.sidecar_path;
        let mut left_out = |path, problem| notes.push(ScanNote { path, problem });
        let sidecar = match own.sidecar {
            Ok(sidecar) => sidecar,
            Err(why) => {
                left_out(sidecar_path, ScanProblem::NotASidecar(why));
                continue;
            }
        };
        let video = own.files.video.map(FileStamp::of_known);
        let placed = match (video, sidecar.standing_copy()) {
            (Some(video), _) => (video.size(), video.modified(), own.files),
            (None, Some(copy)) => (copy.size, copy.file_modified, own.files),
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
        clips.push((Listed { entry, is_here: video.is_some() }, own.needs_picture));
    }
    clips
}

/// The whole library after a look at its folders.
pub(super) fn whole(catalogue: &Catalogue) -> LibraryScan {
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
