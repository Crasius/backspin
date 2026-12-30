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
//! last row written was read after every write before it, whoever was faster.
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
//! restored backup may be; deleting the catalogue's file reads everything anew.
//!
//! **A folder that is away** (its drive is out) keeps its rows, and none of them is the library's
//! until it is back. Another volume under the same letter is another place: its rows are read anew.
//!
//! # Without a catalogue
//! When the file cannot be opened, or a damaged one cannot be made anew because another program
//! has it open, this process reads the files themselves each time it is asked
//! ([`Catalogue::read`]), and its own steps go nowhere. It never keeps a catalogue of its own,
//! which nobody else would see.
//!
//! # Bounds
//! The file takes about 1.5 KB for a clip. In memory a process holds the connection and its page
//! cache, 1 MB at most ([`database`]); clips are in memory only where a caller keeps them.

mod bell;
mod database;
mod disk;
mod listing;
mod look;
mod rows;
#[cfg(test)]
pub(super) mod seams;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bsp_model::ids::ClipId;
use bsp_sqlite::{Database, Error};

use super::lock::ClipLock;
use super::view::sort_newest_first;
use super::{ClipEntry, LibraryScan, ScanNote, ScanProblem, input, scan};
#[cfg(not(test))]
use crate::platform::volume_serial;
use crate::{AppPaths, settings_file};
use disk::OnDisk;
use listing::Place;
use rows::{Put, Step, Stored};
#[cfg(test)]
use seams::volume_serial;

pub use bell::{Bell, Reader};
pub(crate) use database::LAYOUT;
pub use rows::Mark;

/// How often a step reads a clip while others keep writing it, before it holds everybody off.
const FREE_READS: usize = 3;

/// The catalogues this process has open, for its writers ([`step`]).
static OPEN: Mutex<Vec<Weak<Catalogue>>> = Mutex::new(Vec::new());

/// This process's hold of the library's catalogue (module doc).
#[derive(Debug)]
pub struct Catalogue {
    file: PathBuf,
    /// The clips folder and the fallback folder, once when they are one.
    roots: Vec<PathBuf>,
    hold: Mutex<Hold>,
}

#[derive(Debug)]
enum Hold {
    /// Not opened yet, or let go ([`Catalogue::rest`]).
    Closed,
    Open(Database),
    /// Module doc, Without a catalogue.
    Without,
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

/// A clip to be read into its row, by the path of its video.
#[derive(Clone, Debug)]
enum Asked {
    Read(PathBuf),
    /// No clip has this name any more, whatever Windows answers to it: the name is spelled in
    /// another case now.
    Gone(PathBuf),
}

impl Asked {
    fn video(&self) -> &Path {
        match self {
            Self::Read(video) | Self::Gone(video) => video,
        }
    }

    fn read(&self) -> OnDisk {
        match self {
            Self::Read(video) => disk::read(video),
            Self::Gone(_) => OnDisk::Nothing,
        }
    }
}

/// What a step did.
#[derive(Debug, Default)]
struct Written {
    has_changed: bool,
    /// A clip lies under a root that the last look did not find.
    is_away: bool,
    /// The clips somebody else was faster with.
    overtaken: Vec<Asked>,
    /// Each clip asked for is one.
    are_clips: bool,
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
        let mut roots = vec![paths.clips_dir().to_owned()];
        let fallback = paths.fallback_clips_dir();
        if fallback != roots[0] {
            roots.push(fallback);
        }
        let file = paths.catalogue_file();
        let mut open = lock(&OPEN);
        open.retain(|own| own.strong_count() > 0);
        let known = open.iter().filter_map(Weak::upgrade);
        if let Some(own) = known.into_iter().find(|own| own.file == file && own.roots == roots) {
            return own;
        }
        let own = Arc::new(Self { file, roots, hold: Mutex::new(Hold::Closed) });
        open.push(Arc::downgrade(&own));
        own
    }

    /// The catalogue of the library where the settings at `paths` have it now.
    pub fn now(paths: &AppPaths) -> Arc<Self> {
        let storage = settings_file::load(paths).settings.storage;
        Self::of(&paths.clone().with_storage(&storage))
    }

    /// Looks at the folders (module doc, A look) and wakes every reader; what did not read.
    pub fn look(&self) -> Vec<ScanNote> {
        let look = look::at_folders(self).unwrap_or_default();
        bell::ring(&self.file);
        look.notes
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
        let asked: Vec<Asked> =
            (1..).zip(videos).map(|(next, video)| asked(video, &videos[next..])).collect();
        let written = self.refresh(&asked)?;
        #[cfg(test)]
        seams::at(seams::Moment::Written);
        if written.is_away {
            self.look();
        } else if written.has_changed {
            bell::ring(&self.file);
        }
        Some(written)
    }

    /// What the library holds, or only what changed since `since`, the mark of the caller's last
    /// reading. It is whole when nobody can say what changed: for a first reading, after the
    /// catalogue was made anew, and for a reader too far behind. A library the catalogue does not
    /// know yet is looked at first.
    pub fn read(&self, since: Option<Mark>) -> Reading {
        for has_looked in [false, true] {
            match self.with(|own| own.read(|own| self.read_within(own, since))) {
                Some(Some(reading)) => return reading,
                Some(None) if !has_looked => drop(look::at_folders(self)),
                _ => break,
            }
        }
        self.read_the_files()
    }

    /// The clip `id` as the library lists it.
    pub fn clip(&self, id: ClipId) -> Option<Listed> {
        match self.with(|own| rows::of_clip(own, &self.roots, id)) {
            Some(stored) => settle(stored, &mut Vec::new()).pop(),
            None => self.read_the_files().clips.into_iter().find(|own| own.entry.id == id),
        }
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
        let in_its_row = || {
            let stored = self.with(|own| rows::of_clip(own, &self.roots, id))?;
            read(&settle(stored, &mut Vec::new()).pop()?.entry.video_path)
        };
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

    /// The next `most` clips whose video is here without a picture of it as it is now, newest
    /// first: all of them behind `last`, the last clip of the answer before.
    pub fn without_picture(&self, last: Option<&ClipEntry>, most: usize) -> Vec<ClipEntry> {
        let last = last.map(|own| (own.sidecar.created, own.id));
        let known = self.with(|own| rows::without_picture(own, &self.roots, last, most));
        let stored = known.unwrap_or_else(|| {
            let mut stored = Vec::new();
            self.each_file(&mut Vec::new(), |video_path, disk| {
                if let OnDisk::Clip(clip) = disk
                    && clip.needs_picture()
                    && last.is_none_or(|last| (clip.sidecar.created, clip.sidecar.id) < last)
                {
                    let (video, sidecar) = (clip.video, Ok(clip.sidecar));
                    stored.push(Stored { video_path, video, sidecar });
                }
            });
            stored
        });
        let clips = settle(stored, &mut Vec::new());
        let mut clips: Vec<ClipEntry> = clips.into_iter().map(|own| own.entry).collect();
        sort_newest_first(&mut clips);
        clips.truncate(most);
        clips
    }

    /// The bell of `reader`, the one of this session that reads this library as that.
    pub fn bell(&self, reader: Reader) -> io::Result<Bell> {
        Bell::of(reader, &self.file)
    }

    /// Lets go of the file and what is in memory of it, until the next question.
    pub fn rest(&self) {
        let mut hold = lock(&self.hold);
        if matches!(*hold, Hold::Open(_)) {
            *hold = Hold::Closed;
        }
    }

    /// [`Self::read`] in one transaction, so the mark is the one of the rows; `None` before the
    /// first look at the roots came to its end.
    fn read_within(&self, own: &Database, since: Option<Mark>) -> Result<Option<Reading>, Error> {
        let looked = own
            .prepare("SELECT count(*) FROM roots WHERE looked AND path IN (?1, ?2)")?
            .first(&rows::root_values(&self.roots), |row| row.integer(0))?;
        if looked != i64::try_from(self.roots.len()).ok() {
            return Ok(None);
        }
        let (mark, floor) = rows::mark(own)?;
        let follows = |since: &Mark| {
            since.generation == mark.generation && (floor..=mark.seq).contains(&since.seq)
        };
        let mut reading = Reading { mark: Some(mark), ..Reading::default() };
        if let Some(since) = since.filter(follows) {
            for id in rows::changed_since(own, since.seq)? {
                match settle(rows::of_clip(own, &self.roots, id)?, &mut Vec::new()).pop() {
                    Some(clip) => reading.clips.push(clip),
                    None => reading.gone.push(id),
                }
            }
        } else {
            reading.is_whole = true;
            reading.clips = settle(rows::all(own, &self.roots)?, &mut reading.notes);
        }
        Ok(Some(reading))
    }

    /// The whole library from its files (module doc, Without a catalogue).
    fn read_the_files(&self) -> Reading {
        let mut reading = Reading { is_whole: true, ..Reading::default() };
        let (mut stored, mut unread) = (Vec::new(), Vec::new());
        self.each_file(&mut reading.notes, |video_path, disk| match disk {
            OnDisk::Nothing => {}
            OnDisk::Unreadable(why) => unread.push(ScanNote {
                path: disk::sidecar_path(&video_path),
                problem: ScanProblem::Unreadable(why),
            }),
            OnDisk::Foreign { why, .. } => {
                stored.push(Stored { video_path, video: None, sidecar: Err(why) });
            }
            OnDisk::Clip(clip) => {
                stored.push(Stored { video_path, video: clip.video, sidecar: Ok(clip.sidecar) });
            }
        });
        reading.notes.append(&mut unread);
        reading.clips = settle(stored, &mut reading.notes);
        reading
    }

    /// Reads every clip under the roots, for `each` with the path of its video.
    fn each_file(&self, notes: &mut Vec<ScanNote>, mut each: impl FnMut(PathBuf, OnDisk)) {
        for root in &self.roots {
            let place = listing::of_root(root, &self.roots, notes);
            let Place::Here { folders, .. } = place else { continue };
            for folder in folders {
                for (stem, files) in &folder.clips {
                    if files.sidecar.is_none() {
                        continue;
                    }
                    let video = folder.path.join(format!("{stem}.mp4"));
                    let disk = disk::read(&video);
                    if let OnDisk::Clip(clip) = &disk
                        && clip.sidecar.input_removed
                        && files.has_input
                    {
                        input::finish_removal(clip.sidecar.id, &video);
                    }
                    each(video, disk);
                }
            }
        }
    }

    /// Reads the clips `asked` from the disk into their rows, until nobody was faster (module
    /// doc, Steps).
    fn refresh(&self, asked: &[Asked]) -> Option<Written> {
        let mut all = Written { overtaken: asked.to_vec(), are_clips: true, ..Written::default() };
        for free in (0..=FREE_READS).rev() {
            if all.overtaken.is_empty() {
                break;
            }
            let left = std::mem::take(&mut all.overtaken);
            let written = if free > 0 {
                let (mark, _floor) = self.with(rows::mark)?;
                let read: Vec<OnDisk> = left.iter().map(Asked::read).collect();
                #[cfg(test)]
                seams::at(seams::Moment::Read);
                self.with(|own| own.write(|own| self.write(own, &left, &read, Some(mark.seq))))?
            } else {
                self.with(|own| {
                    own.write(|own| {
                        let read: Vec<OnDisk> = left.iter().map(Asked::read).collect();
                        self.write(own, &left, &read, None)
                    })
                })?
            };
            all.has_changed |= written.has_changed;
            all.is_away |= written.is_away;
            all.are_clips &= written.are_clips;
            all.overtaken = written.overtaken;
        }
        Some(all)
    }

    /// Writes what the disk said of the clips `asked` as one step ([`Step::put`]); the caller
    /// holds the write lock.
    fn write(
        &self,
        own: &Database,
        asked: &[Asked],
        read: &[OnDisk],
        seen: Option<i64>,
    ) -> Result<Written, Error> {
        // A drive pulled out while it was read says of every clip that it is not there.
        let misses = read.iter().any(|disk| matches!(disk, OnDisk::Nothing));
        let volume_of = |root: &Path| {
            let is_ours = misses && self.roots.iter().any(|own| own == root);
            is_ours.then(|| volume_serial(root).ok()).flatten()
        };
        let mut step = Step::begin(own, volume_of)?;
        let mut written = Written { are_clips: true, ..Written::default() };
        for (asked, disk) in asked.iter().zip(read) {
            let put = step.put(asked.video(), disk, seen)?;
            written.are_clips &= matches!(put, Put::Overtaken) || matches!(disk, OnDisk::Clip(_));
            match put {
                Put::Overtaken => written.overtaken.push(asked.clone()),
                Put::Away => written.is_away = true,
                Put::Same | Put::Changed | Put::Pictured => {}
            }
        }
        written.has_changed = step.end()?;
        Ok(written)
    }

    /// Runs `work` on the open catalogue, opening it first; `None` when there is none, or when
    /// the work failed, which the log says. A damaged file is made anew and the work runs once more.
    fn with<T>(&self, mut work: impl FnMut(&Database) -> Result<T, Error>) -> Option<T> {
        let mut hold = lock(&self.hold);
        if matches!(*hold, Hold::Closed) {
            *hold = self.held(database::open(&self.file));
        }
        let Hold::Open(database) = &*hold else { return None };
        let error = match work(database) {
            Ok(done) => return Some(done),
            Err(error) => error,
        };
        tracing::warn!("The library's catalogue: {error}");
        if !error.is_damaged() {
            return None;
        }
        *hold = Hold::Closed;
        *hold = self.held(database::make_anew(&self.file));
        let Hold::Open(database) = &*hold else { return None };
        work(database).inspect_err(|error| tracing::warn!("The library's catalogue: {error}")).ok()
    }

    fn held(&self, opened: io::Result<Database>) -> Hold {
        match opened {
            Ok(database) => Hold::Open(database),
            Err(error) => {
                tracing::warn!(
                    "The library reads its files, without the catalogue {}: {error}",
                    self.file.display()
                );
                Hold::Without
            }
        }
    }

    /// Whether the clip whose video is at `video` is one of this library's.
    fn holds(&self, video: &Path) -> bool {
        let folder = video.parent();
        let above = folder.and_then(Path::parent);
        self.roots.iter().any(|root| {
            let root = Some(root.as_path());
            folder == root || above == root
        })
    }
}

/// The clips of `stored`, each once: a copied sidecar is a duplicate of the first by its path,
/// and one beside its video wins over one without. A sidecar whose video is missing is a clip only
/// on a copy when it records one that stands for it. What is left out is in `notes`.
fn settle(mut stored: Vec<Stored>, notes: &mut Vec<ScanNote>) -> Vec<Listed> {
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
        clips.push(Listed {
            entry: scan::listed(sidecar, (own.video_path, sidecar_path), placed),
            is_here: own.video.is_some(),
        });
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

/// How the clip at `video` is read when it has one of the names `later` now: a rename that only
/// changes the case of a name leaves nothing behind.
fn asked(video: &Path, later: &[&Path]) -> Asked {
    let spelled = |video: &Path| video.to_string_lossy().to_lowercase();
    if later.iter().any(|later| spelled(later) == spelled(video)) {
        Asked::Gone(video.to_owned())
    } else {
        Asked::Read(video.to_owned())
    }
}

/// The library at `paths` after a look at its folders.
pub(super) fn whole(paths: &AppPaths) -> LibraryScan {
    let catalogue = Catalogue::of(paths);
    let look = look::at_folders(&catalogue).unwrap_or_default();
    if look.has_changed {
        bell::ring(&catalogue.file);
    }
    let reading = catalogue.read(None);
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
#[path = "catalogue_tests.rs"]
mod tests;
