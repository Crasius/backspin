//! The state of a running upload on disk (`docs/architecture.md`, Cloud, The upload, safe
//! against a crash).
//!
//! One file per clip that is on its way, `<local folder>\cloud\uploads\<clip id>.json`
//! (`crate::files::journal_file`): the target, the object, the upload id, the
//! part size, the file's length and modified time when reading began, and each finished part
//! with its number, length, the sums its proof asks for ([`crate::target::Proof`]), and the `ETag`
//! the target answered. It is written atomically (`bsp_store::atomic`) when the upload begins,
//! so a crash right after leaves a file that names the upload, and again after every part. The
//! caller deletes it once the copy is recorded in the clip's sidecar ([`remove`]).
//!
//! # A set of parts
//! Parts go up side by side (`crate::transfer::upload`), so they finish in any order: the
//! journal holds the set of finished parts, kept by number, with gaps while the upload runs.
//! The whole object's checksum is not kept: it follows from the parts' own
//! (`crate::verify::crc64_of_parts`). Version 1 held the parts up to a number and a running
//! checksum; a journal of that version is no journal (below), and its upload starts over.
//!
//! # Resume
//! A journal found at start may be picked up only when it still describes this upload
//! ([`Journal::describes`]): the same target, place and object, the file's length and time unchanged,
//! not older than [`MAX_AGE`], its parts proven as the target proves them now. The transfer then asks the target which parts it holds
//! ([`Journal::agrees_with`]) and sends exactly the parts the journal lacks. Anything else
//! aborts the upload at the target and starts over.
//!
//! # Rounds without progress
//! A target may refuse the parts of one upload for good while it answers its other calls
//! (`crate::transfer::upload`, A stuck upload). The journal counts the rounds in a row that
//! reached the parts and landed none, or had them all and could not finish ([`Journal::stalled`]); a
//! landed part sets it back to zero. A journal of an earlier build has no count and starts at zero.
//!
//! # Whose the object is
//! Under a name that was given once an object that is whole is this upload's, whether its last answer came
//! or not (`crate::target`, A name that is given once). In a folder on a share it is only when the share
//! said so and it is still the very file it named then ([`Journal::made`]). One with the very same bytes
//! proves nothing there: another PC with the same clip may have put it there, and deletes it when its own
//! clip is cut. So an upload whose last answer was lost goes there a second time, under another name.
//!
//! # A receipt
//! An upload that has to be a certain copy's video names that copy ([`Journal::like`]), and says whether its
//! own name was given once. So the journal of a finished one says that this PC made the object, and of which
//! video ([`Journal::is_receipt`]). A move of clips deletes a copy only on such a word, so it keeps the
//! journal until then (`bsp_storage::carry`).
//!
//! # What it leaves
//! A journal never deletes an object that is whole, not even one its own upload made: another PC with
//! the same clip may have found it there since, taken it for its copy and let its video go. So an upload
//! that is given up leaves it, and the log names it ([`Journal::say_left`]).
//!
//! # Versions
//! Version 3 has the fields of version 2 and names an object that is called otherwise than its clip. 0.7.3
//! would finish such an upload and put the clip's sidecar beside another name, so it must not read one. A
//! journal of version 2 is read here and stays one: whether its upload goes on is asked of its object
//! (`crate::target::Target::may_go_on`).
//!
//! A journal that cannot be read (a damaged file, another version) is no journal: the upload
//! starts over, and the upload the lost journal named is aborted by the sweep of unfinished
//! uploads (`crate::transfer::leftovers`).
//!
//! No key, signature or signed URL is ever written here; an upload id is no secret.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};

use crate::target::{HeldPiece, PieceDone, Proof, Recorded, RemoteRef, RemoteStat, Session};
use crate::verify::{FileStamp, bare_etag};

/// The version this build writes.
const VERSION: u32 = 3;
/// The oldest one it reads (module doc, Versions).
const OLDEST: u32 = 2;

/// A journal older than this is not resumed (our own: a target may forget an unfinished upload
/// after seven days \[docs: R2\]).
pub const MAX_AGE: TimeSpan = TimeSpan::from_secs(6 * 86_400);

/// Rounds in a row without a landed part after which an upload that holds parts starts over
/// (our own; `crate::transfer::upload`, A stuck upload).
pub const MAX_STALLED: u32 = 3;

/// A running upload (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    version: u32,
    pub clip: ClipId,
    pub target: TargetId,
    /// Where the target was ([`crate::target::Target::place`]). What lies under the same name in another
    /// folder, such as a mirror of this one, is not this upload's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// The object's name under the target's root, as the upload was asked for.
    pub name: String,
    /// The object's full name on the target.
    pub object: String,
    /// `None` for a file that goes up as one piece.
    pub upload_id: Option<String>,
    pub part_size: u64,
    /// The file's length when reading began.
    pub file_size: u64,
    /// The file's modified time when reading began.
    pub file_modified: WallTime,
    /// The video of another target's copy that this one has to be (module doc, A receipt).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<Recorded>,
    pub started: WallTime,
    /// The upload sends a CRC64NVME with every part and for the whole object.
    pub checksum: bool,
    /// What proves the parts, and so which sums they carry.
    #[serde(default)]
    pub proof: Proof,
    /// The finished parts by rising number, each once (module doc, A set of parts).
    pub parts: Vec<PieceDone>,
    /// The name of the object was given to this upload alone ([`crate::Target::is_once`]).
    #[serde(default)]
    pub is_once: bool,
    /// Which file a share said the parts became ([`crate::target::RemoteStat::version`]; module doc, Whose
    /// the object is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    /// Rounds in a row that reached the parts and landed none (module doc, Rounds without
    /// progress).
    #[serde(default)]
    pub stalled: u32,
    /// The objects stored beside the video so far, by their extension, on a target that names
    /// objects by itself (`crate::CloudCopy::beside`): the next try stores no second one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub beside: BTreeMap<String, String>,
    /// The same on any other target, as it said of each (`crate::Objects::beside`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub objects: BTreeMap<String, Recorded>,
    /// What of the files here they hold (`crate::CloudCopy::sent`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent: BTreeMap<String, u64>,
}

/// What a new journal starts with.
#[derive(Clone, Debug)]
pub struct Opening {
    pub clip: ClipId,
    pub target: TargetId,
    pub place: Option<String>,
    pub name: String,
    pub object: String,
    pub is_once: bool,
    pub upload_id: Option<String>,
    pub part_size: u64,
    pub file: FileStamp,
    pub like: Option<Recorded>,
    pub started: WallTime,
    pub checksum: bool,
    pub proof: Proof,
}

impl Journal {
    /// The journal of an upload that just began.
    pub fn open(opening: Opening) -> Self {
        Self {
            version: VERSION,
            clip: opening.clip,
            target: opening.target,
            place: opening.place,
            name: opening.name,
            object: opening.object,
            upload_id: opening.upload_id,
            part_size: opening.part_size,
            file_size: opening.file.size.as_bytes(),
            file_modified: opening.file.modified,
            like: opening.like,
            started: opening.started,
            checksum: opening.checksum,
            proof: opening.proof,
            parts: Vec::new(),
            is_once: opening.is_once,
            file: None,
            stalled: 0,
            beside: BTreeMap::new(),
            objects: BTreeMap::new(),
            sent: BTreeMap::new(),
        }
    }

    /// The journal at `path`; `None` when there is none or it cannot be read (module doc).
    pub fn load(path: &Path) -> Option<Self> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::warn!(
                    "An upload journal could not be read, the upload starts over: {error}"
                );
                return None;
            }
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(journal) if (OLDEST..=VERSION).contains(&journal.version) && journal.is_whole() => {
                Some(journal)
            }
            Ok(_) | Err(_) => {
                tracing::warn!(
                    "An upload journal is damaged or of another version; the upload starts over."
                );
                None
            }
        }
    }

    /// Writes the journal atomically.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        bsp_store::atomic::write_json(path, self)
    }

    /// The parts count from 1 and stand by rising number, each once.
    fn is_whole(&self) -> bool {
        self.part_size > 0
            && self.parts.first().is_none_or(|part| part.number >= 1)
            && self.parts.is_sorted_by(|before, after| before.number < after.number)
    }

    /// Whether the journal is of the upload of `file` as `name` to `target`, young enough to
    /// go on (module doc, Resume).
    pub fn describes(&self, target: &TargetId, name: &str, file: FileStamp, now: WallTime) -> bool {
        &self.target == target
            && self.name == name
            && self.file_size == file.size.as_bytes()
            && self.file_modified == file.modified
            && (0..=MAX_AGE.as_millis()).contains(&self.age_ms(now))
    }

    /// Whether the journal is older than [`MAX_AGE`] at `now`: its upload is not resumed. One
    /// from the future (the clock went back) is not resumed either, but is not expired.
    pub fn expired(&self, now: WallTime) -> bool {
        self.age_ms(now) > MAX_AGE.as_millis()
    }

    fn age_ms(&self, now: WallTime) -> i64 {
        now.as_unix_millis().saturating_sub(self.started.as_unix_millis())
    }

    /// Whether the target holds every part of the journal as the journal knows it: the same
    /// number, length and `ETag`. Parts the target holds beyond them are sent again.
    pub fn agrees_with(&self, held: &[HeldPiece]) -> bool {
        self.parts.iter().all(|part| {
            held.iter().any(|piece| {
                piece.number == part.number
                    && piece.len == part.len
                    && bare_etag(&piece.etag) == bare_etag(&part.etag)
            })
        })
    }

    /// Records a finished part at its place by number; a part recorded before is replaced.
    /// The round is no longer one without progress.
    pub fn record(&mut self, part: PieceDone) {
        place(&mut self.parts, part);
        self.stalled = 0;
    }

    /// Records which file the share said it made (module doc, Whose the object is).
    pub fn made(&mut self, own: &RemoteRef) {
        self.file.clone_from(&own.version);
    }

    /// Whether `now`, which lies in a folder under the object's name, is the very file the share said this
    /// upload became.
    pub fn is_made(&self, now: &RemoteStat) -> bool {
        self.file.is_some() && self.file == now.version
    }

    /// Whether this upload made `copy` (module doc, Whose the object is).
    pub fn is_of(&self, copy: &CloudCopy) -> bool {
        let is_its_file = || self.file.is_some() && self.file == copy.objects.version;
        let is_named = self.target == copy.target && self.object == copy.object;
        is_named && (self.is_once || is_its_file())
    }

    /// Whether this upload made `copy`, and made it of the very video `like` (module doc, A receipt).
    pub fn is_receipt(&self, copy: &CloudCopy, like: &Recorded) -> bool {
        self.like.as_ref() == Some(like) && self.is_of(copy)
    }

    /// Whether part `number` is finished.
    pub fn has(&self, number: u32) -> bool {
        holds(&self.parts, number)
    }

    /// Names in the log what the upload may leave at the target when nobody goes on with it (module
    /// doc, What it leaves).
    pub fn say_left(&self) {
        if self.bytes_done() == self.file_size && !self.parts.is_empty() {
            let beside: Vec<&str> = self.objects.values().map(|own| own.object.as_str()).collect();
            tracing::warn!(
                "Clip {}: {} stays at the target if its upload made it, with {beside:?} beside it.",
                self.clip,
                self.object
            );
        }
    }

    /// Bytes of the finished parts.
    pub fn bytes_done(&self) -> u64 {
        self.parts.iter().fold(0, |sum, part| sum.saturating_add(part.len))
    }
}

/// Puts `part` into `parts`, which stand by rising number, at its place; a part of the same
/// number is replaced.
pub(crate) fn place(parts: &mut Vec<PieceDone>, part: PieceDone) {
    match parts.binary_search_by_key(&part.number, |held| held.number) {
        Ok(at) => {
            if let Some(held) = parts.get_mut(at) {
                *held = part;
            }
        }
        Err(at) => parts.insert(at, part),
    }
}

/// Whether `parts`, which stand by rising number, hold part `number`.
pub(crate) fn holds(parts: &[PieceDone], number: u32) -> bool {
    parts.binary_search_by_key(&number, |held| held.number).is_ok()
}

/// Deletes the journal at `path`; a missing one is fine.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The upload ids the journals in `dir` name: the unfinished uploads the sweep must keep.
pub fn upload_ids(dir: &Path) -> BTreeSet<String> {
    journals(dir).filter_map(|(_, journal)| journal.upload_id).collect()
}

/// Deletes the journals in `dir` that are [`Journal::expired`] at `now`: no upload resumes from
/// one, so the sweep may abort the uploads they name (`crate::transfer::leftovers`). Returned are those to
/// `place` ([`Journal::place`]): what lies under the same name and id in another folder is not theirs. One
/// that could not be deleted is logged and stays.
pub fn remove_expired(dir: &Path, place: Option<&str>, now: WallTime) -> Vec<Session> {
    let mut removed = Vec::new();
    for (path, journal) in journals(dir).filter(|(_, journal)| journal.expired(now)) {
        match remove(&path) {
            Ok(()) => {
                journal.say_left();
                // One piece leaves no upload behind.
                if journal.upload_id.is_some() && journal.place.as_deref() == place {
                    removed.push(Session {
                        object: journal.object,
                        upload_id: journal.upload_id,
                        held: Vec::new(),
                        checksum: false,
                        over: None,
                    });
                }
            }
            Err(error) => {
                tracing::warn!("The expired journal of clip {} stays: {error}", journal.clip);
            }
        }
    }
    removed
}

/// Every journal in `dir` that can be read, with its path.
fn journals(dir: &Path) -> impl Iterator<Item = (PathBuf, Journal)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")))
        .filter_map(|path| Journal::load(&path).map(|journal| (path, journal)))
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
