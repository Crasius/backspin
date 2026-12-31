//! What lies in the clip folders, by one listing of each folder: the names with their sizes and
//! times, without a question per file. It says which clips may have changed ([`super::look`]);
//! what they hold now is read from the files themselves ([`super::disk`]).
//!
//! A folder's listing gives a file's size and time as of its last close, so a file somebody still
//! writes may show older ones; the listing after its close shows the right ones.
//!
//! **A root** is the user's clips folder or the fallback folder: the folder itself and its direct
//! subfolders, one per game. A root that cannot be listed is away, whatever the reason: its drive
//! is out, or the folder does not exist. A root that is another volume after its listing than
//! before it was swapped underneath and counts as away too, since nobody knows which of the two
//! the names are of. A subfolder that fails midway keeps what is known of it ([`Folder::is_whole`]).
//!
//! **What dead programs left** is ended here (`super::super::proven`, Work under way), from the
//! files alone: whoever lists the folders does it, with a catalogue or without one. So are the files that
//! were to become a clip's, unless somebody has them open: a part of an input track
//! (`super::super::input`), and a video that was written (`bsp_model::unfinished`).
//!
//! **Two names that differ only in case** are one for Windows and for the catalogue. A folder that
//! another system made may tell them apart; the second file is then a problem the library names.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use bsp_model::time::WallTime;
use bsp_model::unfinished;
use bsp_model::units::ByteSize;

use super::super::proven::KnownFile;
use super::super::{ScanNote, ScanProblem, input, picture, proven};
use super::names::{self, Root};
#[cfg(test)]
use super::seams::{self, volume_serial};
use crate::platform::FileFacts;
#[cfg(not(test))]
use crate::platform::volume_serial;

/// What tells a changed file from an unchanged one: its length and its last write in the ticks of
/// Windows (100 ns since 1601). Every write of ours replaces the file through a rename, which
/// gives it a new time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileStamp {
    pub len: u64,
    pub ticks: u64,
}

impl FileStamp {
    pub const fn of(file: &FileFacts) -> Self {
        Self { len: file.len, ticks: file.written }
    }

    pub const fn of_known(file: KnownFile) -> Self {
        Self { len: file.noted.len, ticks: file.noted.written }
    }

    pub fn of_listed(file: &Metadata) -> Self {
        Self { len: file.file_size(), ticks: file.last_write_time() }
    }

    pub fn size(self) -> ByteSize {
        ByteSize::from_bytes(self.len)
    }

    /// The last write as `super::super::scan::wall_time` says it: times before 1970 are the epoch.
    pub fn modified(self) -> WallTime {
        /// From 1601 to 1970, in milliseconds.
        const TO_UNIX: u64 = 11_644_473_600_000;
        let millis = (self.ticks / 10_000).saturating_sub(TO_UNIX);
        WallTime::from_unix_millis(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

/// What lies in a folder under one name of a clip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Files {
    /// The sidecar's name, as the folder spells it; empty without one.
    pub name: String,
    pub sidecar: Option<FileStamp>,
    pub video: Option<FileStamp>,
    pub picture: Option<FileStamp>,
    pub input: Option<FileStamp>,
}

/// One folder of clips as it was listed.
#[derive(Debug)]
pub(super) struct Folder {
    pub path: PathBuf,
    pub key: String,
    /// By the key of the files' stem ([`names`]): Windows finds a clip's files in any case.
    pub clips: HashMap<String, Files>,
    /// Files that may never become a clip's, parts of input tracks and videos that somebody writes, and
    /// the notes of work under way.
    parts: Vec<PathBuf>,
    notes: Vec<PathBuf>,
    /// Files of clips whose name another one has in another case (module doc).
    twins: Vec<PathBuf>,
    /// The listing came to its end: a name that is not in it is not in the folder.
    pub is_whole: bool,
}

impl Folder {
    fn new(path: &Path, is_whole: bool) -> Self {
        let (parts, notes, twins) = (Vec::new(), Vec::new(), Vec::new());
        let Root { path, key } = Root::of(path);
        Self { path, key, clips: HashMap::new(), parts, notes, twins, is_whole }
    }
}

/// A root as it was found.
#[derive(Debug)]
pub(super) enum Found {
    Here { volume: u32, folders: Vec<Folder> },
    Away,
}

/// Lists the folder `root`, one of `roots`, and its game folders, after what dead programs left there was
/// ended (module doc); the videos of the clips that were ended are in `ended`, and what failed in `notes`. A
/// folder that is a root itself is listed as that one only.
pub(super) fn of_root(
    root: &Root,
    roots: &[Root],
    (notes, ended): (&mut Vec<ScanNote>, &mut Vec<PathBuf>),
) -> Found {
    let mut own = Vec::new();
    let mut place = list_root(root, roots, &mut own);
    if let Found::Here { folders, .. } = &place {
        #[cfg(test)]
        seams::at(seams::Moment::Listed);
        let (mut changed, mut left) = (Vec::new(), Vec::new());
        for folder in folders {
            changed.append(&mut proven::end_all(&folder.notes, &folder.parts, &mut left));
        }
        if !changed.is_empty() {
            // Files have other names now.
            own.clear();
            place = list_root(root, roots, &mut own);
            ended.append(&mut changed);
        }
        own.append(&mut left);
    }
    notes.append(&mut own);
    place
}

fn list_root(Root { path: root, key }: &Root, roots: &[Root], notes: &mut Vec<ScanNote>) -> Found {
    let mut note = |path: &Path, error: &io::Error| {
        if error.kind() != io::ErrorKind::NotFound {
            let problem = ScanProblem::Unreadable(error.to_string());
            notes.push(ScanNote { path: path.to_owned(), problem });
        }
    };
    let listed = volume_serial(root).and_then(|volume| {
        let mut games = Vec::new();
        let own = list(root, Some(&mut games))?;
        Ok((volume, own, games))
    });
    let (volume, own, games) = match listed {
        Ok(listed) => listed,
        Err(error) => {
            note(root, &error);
            return Found::Away;
        }
    };
    #[cfg(test)]
    seams::at(seams::Moment::RootListed);
    let mut folders = vec![own];
    let is_a_root = |game: &PathBuf| {
        let own = names::key_of(game);
        roots.iter().any(|root| root.key != *key && Some(&root.key) == own.as_ref())
    };
    for game in games.into_iter().filter(|game| !is_a_root(game)) {
        match list(&game, None) {
            Ok(folder) => folders.push(folder),
            // Gone since the root was listed: its clips are looked up one by one.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                note(&game, &error);
                folders.push(Folder::new(&game, false));
            }
        }
    }
    if volume_serial(root).ok() != Some(volume) {
        return Found::Away;
    }
    for path in folders.iter_mut().flat_map(|own| std::mem::take(&mut own.twins)) {
        notes.push(ScanNote { path, problem: ScanProblem::SameName });
    }
    Found::Here { volume, folders }
}

/// Lists the folder at `path`; its subfolders go to `subfolders`, where the caller wants them.
/// Fails when the listing does not begin.
fn list(path: &Path, mut subfolders: Option<&mut Vec<PathBuf>>) -> io::Result<Folder> {
    let mut folder = Folder::new(path, true);
    let mut last = Last::default();
    for item in fs::read_dir(path)? {
        let Ok((item, file)) = item.and_then(|item| item.metadata().map(|file| (item, file)))
        else {
            folder.is_whole = false;
            break;
        };
        // A game's folder may be the door to one elsewhere: a junction.
        let leads_on = || fs::metadata(item.path()).is_ok_and(|own| own.is_dir());
        if file.is_dir() || file.is_symlink() && leads_on() {
            if let Some(subfolders) = &mut subfolders {
                subfolders.push(item.path());
            }
        } else if file.is_file() {
            let name = item.file_name();
            // A name that is no Unicode is none a program of Windows writes, and no message to another
            // process could say it.
            let Some(name) = name.to_str() else { continue };
            if input::part_of(name).is_some() || unfinished::is_one(name) {
                folder.parts.push(item.path());
            } else if proven::is_note(name) {
                folder.notes.push(item.path());
            } else if !take(&mut folder.clips, &mut last, (name, &file)) {
                folder.twins.push(item.path());
            }
        }
    }
    Ok(folder)
}

/// The clip of the last file, with its key: a folder lists the files of one clip together, mostly.
#[derive(Default)]
struct Last {
    stem: String,
    key: String,
}

/// Files the file `name` under its clip, when it is one of a clip's. False for a video or a sidecar whose
/// place another one has already.
fn take(
    clips: &mut HashMap<String, Files>,
    last: &mut Last,
    (name, file): (&str, &Metadata),
) -> bool {
    let Some((stem, kind)) = name.rsplit_once('.') else { return true };
    // What a Mac writes beside each file of a shared drive. Our own hidden files have other endings.
    if stem.is_empty() || stem.starts_with("._") {
        return true;
    }
    let is = |own: &str| kind.eq_ignore_ascii_case(own);
    if !["json", "mp4", picture::EXTENSION, input::EXTENSION].into_iter().any(is) {
        return true;
    }
    if last.stem != stem {
        *last = Last { stem: stem.to_owned(), key: names::key(stem) };
    }
    let own = match clips.get_mut(&last.key) {
        Some(own) => own,
        None => clips.entry(last.key.clone()).or_default(),
    };
    let stamp = Some(FileStamp::of_listed(file));
    if is("json") && own.sidecar.is_some() || is("mp4") && own.video.is_some() {
        return false;
    }
    if is("json") {
        (own.sidecar, own.name) = (stamp, name.to_owned());
    } else if is("mp4") {
        own.video = stamp;
    } else if is(picture::EXTENSION) {
        own.picture = stamp;
    } else {
        own.input = stamp;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression (Astra, 30 December): in a folder that tells the case of names apart one of two clips
    /// was not in the library, and nobody heard of it.
    #[test]
    fn a_clip_whose_name_another_one_has_in_another_case_is_told_of() {
        let file = fs::metadata(std::env::current_exe().unwrap()).unwrap();
        let (mut clips, mut last) = (HashMap::new(), Last::default());
        let names = ["Ace.json", "Ace.mp4", "ace.json", "ACE.mp4", "ace.jpg", "ace.txt", "b.mp4"];
        let taken = names.map(|name| take(&mut clips, &mut last, (name, &file)));
        assert_eq!(taken, [true, true, false, false, true, true, true]);
        assert_eq!((clips.len(), clips[&names::key("ace")].name.as_str()), (2, "Ace.json"));
    }
}
