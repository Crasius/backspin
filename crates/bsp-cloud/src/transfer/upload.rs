//! The upload of one file and of one clip (`docs/architecture.md`, Cloud, The upload, safe
//! against a crash).
//!
//! # One file
//! [`Transfer::upload_file`]:
//! 1. stamps the file (length, modified time) and looks for a journal. A journal that still
//!    describes this upload is picked up when the target holds its parts as it recorded them;
//!    the upload goes on with exactly the parts the journal lacks, wherever the gaps are. Any
//!    other journal is aborted at the target and removed, and the upload starts over
//!    (`crate::journal`, Resume). An upload that starts fresh first aborts what is unfinished
//!    of its object (`super::leftovers`).
//! 2. sends the missing parts side by side (below, Side by side). The journal is written when
//!    the upload begins and after every part, in the order the parts finish.
//! 3. stamps the file again: a file that changed meanwhile is no copy; the upload is aborted.
//! 4. finishes the upload with the parts in their order and asks the target what it holds
//!    (`crate::verify`). A copy that is not what was sent is an error; an unverified one is
//!    returned as such.
//!
//! # Side by side
//! The thread that uploads the file walks the missing parts in rising order. For each it takes
//! a lane (`super::lanes`), then reads the part into a buffer of its own and hashes it (MD5,
//! and CRC64NVME for a target that stores it), then hands the buffer and the lane to a thread
//! (`bsp-upload-part`) that sends the part through the pace with its length and MD5, records it
//! and ends. So the file is read by one thread, front to back, and as many parts are on their
//! way as there are free lanes; a file with one part left sends it itself. Each part waits out
//! its own failures (`super::retry`), at most `TRIES` tries in a row, and keeps its lane and
//! its bytes meanwhile. A part that runs out of tries is the upload's failure: the journal and
//! the upload at the target stay, so the next try of the clip resumes with the parts that are
//! missing (`super::retry`, Giving up), unless it is stuck (below).
//!
//! # A stuck upload
//! A target can refuse the parts of one upload for good while it answers that upload's other calls
//! and takes the parts of uploads begun later. A B2 upload id names a storage unit (its
//! `_v<number>_` field); that every part of the upload goes to that unit is our reading of the ids
//! \[untested\]. The part sends of up to 12 uploads at once can fail with "connection aborted" or
//! "connection reset" within milliseconds, on every try and over restarts of the add-on, while
//! their resume (`ListParts`) passes; every journal without a part then names one and the same
//! unit, every journal with parts one of the other units \[measured\]. Resuming such an upload
//! never ends, so a resume does not always go on:
//! - A journal without a part starts over with a new upload, the old one aborted: nothing of it
//!   is lost, and the target places the new one anew.
//! - A journal holds the rounds in a row that reached the parts and landed none
//!   (`crate::journal`, Rounds without progress). One that holds parts starts over after
//!   `MAX_STALLED` such rounds: with `TRIES` and `SETTLE` a round and its wait take about 13
//!   minutes, so an upload that took parts and then stuck is given up after about 40 minutes,
//!   its parts sent again (our own).
//!
//! The rule looks at this upload alone, not at the uploads beside it: when every place holds a
//! stuck upload, nothing else lands to compare with. A round counts only once the target answered
//! its begin or resume, so a line that is down fails there and counts nothing. What B2 answered
//! before it closed the connection is not read (untested: the status of the refusal).
//!
//! What the parts' threads share is the book: the finished parts, the journal and the first
//! failure, under one lock. A part is recorded and the journal written while the lock is held,
//! so two parts that finish together write the journal one after the other, each whole
//! (`bsp_store::atomic`). After a failure no further part starts; those on their way finish or
//! fail, and the first failure is the upload's.
//!
//! The whole object's CRC64NVME follows from the parts' own, in their order
//! (`crate::verify::crc64_of_parts`), so no part has to wait for the one before it.
//!
//! The journal stays when the upload ends, with or without success of a kind a resume mends:
//! the caller removes it once the copy is in the clip's sidecar (`crate::journal::remove`). A
//! crash between the last part and that moment finds the journal with every part and the
//! target without the upload: the object is then checked against the journal instead of sent
//! again.
//!
//! A file within one part is one `PutObject`: nothing to resume, so it has no journal.
//!
//! # One clip
//! [`Transfer::upload_clip`] sends the video as above, then the picture, then the sidecar,
//! under `<game folder>/<file name>`, the names they have in the clips folder. The picture and
//! the sidecar are small and go up whole. It returns the [`CloudCopy`] of the video, with the
//! objects beside it when the target named them itself ([`CloudCopy::beside`]).
//!
//! A long recording that went up verified gets its layout object right after the video
//! (`crate::source::layout`), so the app opens it from the cloud without reading a fragment.
//! The layout is a help and not part of the copy: a video it cannot be made from goes up
//! without one and opens slower.
//!
//! # Memory
//! One buffer of the part size, 16 MiB for every file below 160 GiB, for each part on its way
//! (our own: `Content-MD5` must be known before a part's first byte is sent, so a part is read
//! whole). A buffer exists only while its part holds a lane, so every upload of the process
//! together holds at most lanes times the part size: 16 x 16 MiB = 256 MiB (`super::lanes`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use std::sync::Mutex;

use crate::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::book::{Book, Kept, Part, read_part};
use super::{PartPlan, Transfer, TransferError, abort_leftovers, stamp_of};
use crate::journal::{self, Journal, MAX_STALLED, Opening};
use crate::pace::Paced;
use crate::source::{LAYOUT_EXTENSION, layout_to_store};
use crate::target::{
    ErrorClass, ObjectPlan, Piece, PieceDone, Problem, RemoteRef, Resume, Session, TargetError,
};
use crate::transfer::Backoff;
use crate::verify::{
    Crc64Nvme, FileStamp, Md5, Sent, Verdict, crc64_of_parts, expected_etag, judge,
};

/// One file on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct FileUpload<'a> {
    /// The clip the file belongs to; the journal names it.
    pub clip: ClipId,
    pub target: &'a TargetId,
    pub path: &'a Path,
    /// The object's name under the target's root.
    pub name: &'a str,
    /// Where the journal of this upload lives (`crate::files::journal_file`).
    pub journal: &'a Path,
    /// The target stores a full-object CRC64NVME (its connection test said so).
    pub checksum: bool,
}

/// A clip on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct ClipUpload<'a> {
    pub clip: ClipId,
    pub target: &'a TargetId,
    pub video: &'a Path,
    /// The clip's picture, when it has one.
    pub picture: Option<&'a Path>,
    pub sidecar: &'a Path,
    /// A long recording: its layout object goes up beside a verified video (module doc).
    pub recording: bool,
    pub journal: &'a Path,
    pub checksum: bool,
}

/// A finished upload of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uploaded {
    /// The object with the `ETag` the target reports for it.
    pub remote: RemoteRef,
    /// The file as it was read.
    pub file: FileStamp,
    pub crc64nvme: Option<u64>,
    /// [`Verdict::Verified`] or [`Verdict::Unverified`].
    pub verdict: Verdict,
    /// Parts this call sent, and parts a resumed upload already had.
    pub parts_sent: u32,
    pub parts_kept: u32,
}

/// An upload between its begin and its finish.
struct Run {
    plan: PartPlan,
    session: Session,
    /// `None` for a file that goes up as one piece.
    journal: Option<Journal>,
    /// The finished parts by rising number.
    parts: Vec<PieceDone>,
    kept: u32,
}

impl Run {
    /// The whole object's CRC64NVME, for a session that sends checksums.
    fn crc64nvme(&self) -> Option<u64> {
        let parts = self.parts.iter().map(|part| (part.crc64nvme, part.len));
        crc64_of_parts(parts).filter(|_| self.session.checksum)
    }
}

/// What the look at the journal led to.
enum Start {
    Run(Box<Run>),
    /// The journal's upload was finished before; the object is there.
    Finished(Uploaded),
}

/// The uploads of a transfer: this module's half of what a [`Transfer`] does.
pub(super) struct Uploading<'t, 'a>(pub(super) &'t Transfer<'a>);

impl<'a> std::ops::Deref for Uploading<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        self.0
    }
}

impl Uploading<'_, '_> {
    /// Uploads one file (module doc, One file).
    pub(super) fn upload_file(&self, upload: &FileUpload<'_>) -> Result<Uploaded, TransferError> {
        let file = File::open(upload.path).map_err(TransferError::file("open the file"))?;
        let stamp = file
            .metadata()
            .and_then(|meta| stamp_of(&meta))
            .map_err(TransferError::file("read the file's length and time"))?;
        let mut backoff = self.backoff();
        let mut run = match self.start(upload, stamp, &mut backoff)? {
            Start::Run(run) => *run,
            Start::Finished(uploaded) => return Ok(uploaded),
        };
        self.progress.begin(run.parts.iter().map(|part| part.len).sum(), stamp.size.as_bytes());
        let held = run.parts.len();
        let sent = self.send_parts(upload, &file, stamp, &mut run);
        if let Err(error) = &sent
            && ran_out_of_tries(error)
            && run.parts.len() == held
        {
            note_stalled(upload, &mut run);
        }
        let finished = sent.and_then(|()| self.finish(upload, stamp, &run, &mut backoff));
        if let Err(error) = &finished
            && gives_up(error)
        {
            self.give_up(upload, &run.session, &mut backoff);
        }
        finished
    }

    /// Picks up the journal's upload or begins a new one (module doc, One file, step 1).
    fn start(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        backoff: &mut Backoff,
    ) -> Result<Start, TransferError> {
        if let Some(journal) = Journal::load(upload.journal) {
            if let Some(start) = self.resume(upload, stamp, journal, backoff)? {
                return Ok(start);
            }
            journal::remove(upload.journal).map_err(TransferError::file("remove the journal"))?;
        }
        let plan = PartPlan::cut(stamp.size, self.part_size.as_bytes());
        let object = object_plan(upload, &plan);
        if !plan.is_single() {
            self.abort_strays(upload, backoff)?;
        }
        let session = self.attempt_on_lane(backoff, "Beginning the upload", || {
            self.target.begin(&object, None)
        })?;
        let journal = session.upload_id.is_some().then(|| {
            Journal::open(Opening {
                clip: upload.clip,
                target: upload.target.clone(),
                name: upload.name.to_owned(),
                object: session.object.clone(),
                upload_id: session.upload_id.clone(),
                part_size: plan.part_size().as_bytes(),
                file: stamp,
                started: self.pace.clock.wall_now(),
                checksum: upload.checksum,
            })
        });
        if let Some(journal) = &journal {
            journal.save(upload.journal).map_err(TransferError::file("write the journal"))?;
        }
        Ok(Start::Run(Box::new(Run { plan, session, journal, parts: Vec::new(), kept: 0 })))
    }

    /// Aborts what is unfinished of this upload's object: uploads whose journal was lost
    /// (`super::leftovers`). No journal names one of them, since this upload starts fresh. A
    /// target that cannot list them keeps them until they expire there.
    fn abort_strays(
        &self,
        upload: &FileUpload<'_>,
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        let sweep = || abort_leftovers(self.target, Some(upload.name), &BTreeSet::new());
        match self.attempt_on_lane(backoff, "Aborting unfinished uploads", sweep) {
            Err(TransferError::Target(error)) if error.is(Problem::Unsupported) => Ok(()),
            other => other.map(|_aborted| ()),
        }
    }

    /// The journal's upload, when it may go on; `None` when the upload starts over. An upload
    /// that may not go on is aborted at the target first.
    fn resume(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let Some(upload_id) = journal.upload_id.clone() else {
            return Ok(None);
        };
        let stale = Session {
            object: journal.object.clone(),
            upload_id: Some(upload_id.clone()),
            held: Vec::new(),
            checksum: journal.checksum,
        };
        let now = self.pace.clock.wall_now();
        let plan = PartPlan::with_part_size(stamp.size, journal.part_size)
            .filter(|_| journal.describes(upload.target, upload.name, stamp, now))
            .filter(|_| journal.checksum == upload.checksum);
        let Some(plan) = plan else {
            tracing::info!(
                "The upload of clip {} starts over: its file or its journal changed.",
                upload.clip
            );
            self.abort(&stale, backoff)?;
            return Ok(None);
        };
        // Module doc, A stuck upload.
        let stuck = if journal.parts.is_empty() {
            Some("none of its parts landed".to_owned())
        } else if journal.stalled >= MAX_STALLED {
            Some(format!("{} rounds in a row landed no part", journal.stalled))
        } else {
            None
        };
        if let Some(why) = stuck {
            tracing::info!(
                "The upload of clip {} starts over with a new upload: {why} (upload {upload_id}).",
                upload.clip
            );
            self.abort(&stale, backoff)?;
            return Ok(None);
        }
        let object = object_plan(upload, &plan);
        let resume = Resume { upload_id };
        let begun = self.attempt_on_lane(backoff, "Resuming the upload", || {
            self.target.begin(&object, Some(&resume))
        });
        let session = match begun {
            Ok(session) => session,
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => {
                return self.finished_before(upload, stamp, &plan, &journal, backoff);
            }
            Err(error) => return Err(error),
        };
        if !journal.agrees_with(&session.held) {
            tracing::info!(
                "The upload of clip {} starts over: the target holds other parts than its journal.",
                upload.clip
            );
            self.abort(&session, backoff)?;
            return Ok(None);
        }
        let kept = u32::try_from(journal.parts.len()).unwrap_or(u32::MAX);
        if session.checksum && journal.parts.iter().any(|part| part.crc64nvme.is_none()) {
            tracing::info!(
                "The upload of clip {} starts over: its journal lacks a part's checksum.",
                upload.clip
            );
            self.abort(&session, backoff)?;
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} goes on with {kept} of {} parts done.",
            upload.clip,
            plan.count()
        );
        let parts = journal.parts.clone();
        let journal = Some(journal);
        Ok(Some(Start::Run(Box::new(Run { plan, session, journal, parts, kept }))))
    }

    /// A journal with every part whose upload the target no longer knows: the upload was
    /// finished and the journal outlived it (module doc). The object is held against the
    /// journal's parts; anything but a copy of them starts the upload over.
    fn finished_before(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        plan: &PartPlan,
        journal: &Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let whole = u32::try_from(journal.parts.len()).is_ok_and(|parts| parts == plan.count());
        if !whole {
            return Ok(None);
        }
        let remote = RemoteRef::named(journal.object.clone());
        let asked =
            self.attempt_on_lane(backoff, "Asking for the object", || self.target.stat(&remote));
        let stat = match asked {
            Ok(stat) => stat,
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => return Ok(None),
            Err(error) => return Err(error),
        };
        let md5s: Vec<Md5> = journal.parts.iter().map(|part| part.md5).collect();
        let crc64nvme = crc64_of_parts(journal.parts.iter().map(|part| (part.crc64nvme, part.len)));
        let sent = Sent { size: stamp.size, etag: expected_etag(&md5s, false), crc64nvme };
        let verdict = judge(&sent, &stat);
        if matches!(verdict, Verdict::Wrong(_)) {
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} was finished before; its object is on the target.",
            upload.clip
        );
        Ok(Some(Start::Finished(Uploaded {
            remote: RemoteRef { object: remote.object, etag: Some(stat.etag) },
            file: stamp,
            crc64nvme,
            verdict,
            parts_sent: 0,
            parts_kept: plan.count(),
        })))
    }

    /// Sends the parts the run does not have yet, side by side (module doc, Side by side; One
    /// file, steps 2 and 3).
    fn send_parts(
        &self,
        upload: &FileUpload<'_>,
        file: &File,
        stamp: FileStamp,
        run: &mut Run,
    ) -> Result<(), TransferError> {
        let (plan, session) = (run.plan, &run.session);
        let missing: Vec<u32> =
            (1..=plan.count()).filter(|number| !journal::holds(&run.parts, *number)).collect();
        let alone = missing.len() == 1;
        let kept = Kept { parts: &mut run.parts, journal: &mut run.journal, failure: None };
        let book = Book { journal_file: upload.journal, kept: Mutex::new(kept) };
        std::thread::scope(|scope| {
            let book = &book;
            for number in missing {
                let Some(lane) = self.lanes.take(self.pace.wait, self.first) else {
                    book.fail(TransferError::Stopped);
                    break;
                };
                if book.failed() {
                    break;
                }
                let part = match read_part(file, &plan, number, upload.checksum) {
                    Ok(part) => part,
                    Err(error) => {
                        book.fail(error);
                        break;
                    }
                };
                if alone {
                    self.send_part(session, book, &part);
                    break;
                }
                let send = move || {
                    self.lanes.entered();
                    self.send_part(session, book, &part);
                    // The bytes go before the lane does: the lanes bound the memory.
                    drop(part);
                    drop(lane);
                };
                let thread = std::thread::Builder::new().name("bsp-upload-part".to_owned());
                if let Err(error) = thread.spawn_scoped(scope, send) {
                    book.fail(TransferError::File { what: "start a part's thread", source: error });
                    break;
                }
            }
        });
        book.ended()?;
        let now = file
            .metadata()
            .and_then(|meta| stamp_of(&meta))
            .map_err(TransferError::file("read the file's length and time"))?;
        if now == stamp { Ok(()) } else { Err(TransferError::FileChanged) }
    }

    /// Sends one part on the lane its caller holds and records it, or notes why it did not go.
    fn send_part(&self, session: &Session, book: &Book<'_>, part: &Part) {
        let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ u64::from(part.number);
        let mut backoff = Backoff::new(seed);
        let len = u64::try_from(part.bytes.len()).unwrap_or(u64::MAX);
        let sent = self.attempt(&mut backoff, "Sending a part", || {
            let mut body = Paced::new(Cursor::new(part.bytes.as_slice()), self.pace, self.progress);
            let piece = Piece {
                number: part.number,
                len,
                md5: part.md5,
                crc64nvme: part.crc64nvme,
                body: &mut body,
            };
            let sent = self.target.send(session, piece);
            if sent.is_err() {
                self.progress.take_back(body.passed());
            }
            sent
        });
        match sent {
            Ok(done) => book.record(done),
            Err(error) => book.fail(error),
        }
    }

    /// Makes the object and holds it against what was sent (module doc, One file, step 4).
    fn finish(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        run: &Run,
        backoff: &mut Backoff,
    ) -> Result<Uploaded, TransferError> {
        // A session the target began without checksums is proven by size and ETag alone.
        let crc64nvme = run.crc64nvme();
        let finished = self.attempt_on_lane(backoff, "Finishing the upload", || {
            self.target.finish(&run.session, &run.parts, crc64nvme)
        });
        let remote = match finished {
            Ok(remote) => remote,
            // An earlier try finished it and its answer was lost; the object decides.
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => {
                RemoteRef::named(run.session.object.clone())
            }
            Err(error) => return Err(error),
        };
        let stat =
            self.attempt_on_lane(backoff, "Asking for the object", || self.target.stat(&remote))?;
        let md5s: Vec<Md5> = run.parts.iter().map(|part| part.md5).collect();
        let sent = Sent {
            size: stamp.size,
            etag: expected_etag(&md5s, run.session.upload_id.is_none()),
            crc64nvme,
        };
        let verdict = judge(&sent, &stat);
        if let Verdict::Wrong(mismatch) = verdict {
            return Err(TransferError::WrongCopy(mismatch));
        }
        let parts = run.plan.count();
        tracing::info!(
            "Clip {}: {} uploaded in {parts} parts ({} sent now), {verdict:?}.",
            upload.clip,
            stamp.size,
            parts.saturating_sub(run.kept)
        );
        Ok(Uploaded {
            remote: RemoteRef { object: remote.object, etag: Some(stat.etag) },
            file: stamp,
            crc64nvme: stat.crc64nvme.filter(|_| crc64nvme.is_some()),
            verdict,
            parts_sent: parts.saturating_sub(run.kept),
            parts_kept: run.kept,
        })
    }

    /// Aborts an upload that will not be finished and removes its journal, so the next try
    /// starts fresh. Both are best effort: an upload that stays is aborted by the sweep.
    fn give_up(&self, upload: &FileUpload<'_>, session: &Session, backoff: &mut Backoff) {
        if let Err(error) = self.abort(session, backoff) {
            tracing::warn!(
                "An unfinished upload of clip {} stays on the target: {error}",
                upload.clip
            );
        }
        if let Err(error) = journal::remove(upload.journal) {
            tracing::warn!("The journal of clip {} could not be removed: {error}", upload.clip);
        }
    }

    /// Aborts `session` at the target; an upload the target no longer knows is aborted.
    fn abort(&self, session: &Session, backoff: &mut Backoff) -> Result<(), TransferError> {
        if session.upload_id.is_none() {
            return Ok(());
        }
        match self.attempt_on_lane(backoff, "Aborting the upload", || self.target.abort(session)) {
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => Ok(()),
            other => other,
        }
    }

    /// Uploads a small file whole, without a journal: a clip's picture or sidecar.
    fn upload_whole(
        &self,
        path: &Path,
        name: &str,
        checksum: bool,
    ) -> Result<String, TransferError> {
        let bytes = std::fs::read(path).map_err(TransferError::file("read the file"))?;
        self.upload_bytes(&bytes, name, checksum)
    }

    /// Uploads `bytes` as the object `name` in one piece; the object it became. An upload the
    /// target began and that does not end well is aborted there.
    fn upload_bytes(
        &self,
        bytes: &[u8],
        name: &str,
        checksum: bool,
    ) -> Result<String, TransferError> {
        let size = ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let object = ObjectPlan { name: name.to_owned(), size, part_size: size, checksum };
        let mut backoff = self.backoff();
        let session = self.attempt_on_lane(&mut backoff, "Beginning the upload", || {
            self.target.begin(&object, None)
        })?;
        let sent = self.send_whole(&session, (bytes, checksum), &mut backoff);
        if sent.is_err()
            && let Err(error) = self.abort(&session, &mut backoff)
        {
            tracing::warn!("The unfinished upload of {name} stays on the target: {error}");
        }
        sent.map(|remote| remote.object)
    }

    /// Sends `bytes` as the one piece of `session` and finishes it.
    fn send_whole(
        &self,
        session: &Session,
        (bytes, checksum): (&[u8], bool),
        backoff: &mut Backoff,
    ) -> Result<RemoteRef, TransferError> {
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let md5 = Md5::of(bytes);
        let crc64nvme = checksum.then(|| Crc64Nvme::of(bytes));
        let done = self.attempt_on_lane(backoff, "Sending the file", || {
            let mut body = Cursor::new(bytes);
            let piece = Piece { number: 1, len, md5, crc64nvme, body: &mut body };
            self.target.send(session, piece)
        })?;
        self.attempt_on_lane(backoff, "Finishing the upload", || {
            self.target.finish(session, std::slice::from_ref(&done), crc64nvme)
        })
    }

    /// Uploads a clip: its video, then its picture, then its sidecar (module doc, One clip).
    /// The copy is the caller's to record in the sidecar; the journal goes after that.
    pub(super) fn upload_clip(&self, clip: &ClipUpload<'_>) -> Result<CloudCopy, TransferError> {
        let video = object_name(clip.video)?;
        let uploaded = self.upload_file(&FileUpload {
            clip: clip.clip,
            target: clip.target,
            path: clip.video,
            name: &video,
            journal: clip.journal,
            checksum: clip.checksum,
        })?;
        let mut copy = CloudCopy {
            target: clip.target.clone(),
            object: uploaded.remote.object,
            beside: BTreeMap::new(),
            size: uploaded.file.size,
            file_modified: uploaded.file.modified,
            etag: uploaded.remote.etag.unwrap_or_default(),
            crc64nvme: uploaded.crc64nvme,
            uploaded: self.pace.clock.wall_now(),
            verified: uploaded.verdict == Verdict::Verified,
        };
        // A target that names objects by itself: their names are recorded, and an object an
        // earlier try stored is not stored again under another one.
        let by_itself = !copy.object.ends_with(&video);
        if by_itself {
            copy.beside = Journal::load(clip.journal).map(|held| held.beside).unwrap_or_default();
        }
        let held = |copy: &CloudCopy, extension: &str| copy.beside.contains_key(extension);
        if clip.recording
            && copy.verified
            && !held(&copy, LAYOUT_EXTENSION)
            && let Some(layout) = self.upload_layout(clip, &copy)?
            && by_itself
        {
            note_beside(clip, &mut copy, LAYOUT_EXTENSION, layout);
        }
        let small = clip.picture.map(|picture| ("jpg", picture)).into_iter();
        for (extension, file) in small.chain([("json", clip.sidecar)]) {
            if held(&copy, extension) {
                continue;
            }
            let object = self.upload_whole(file, &object_name(file)?, clip.checksum)?;
            if by_itself {
                note_beside(clip, &mut copy, extension, object);
            }
        }
        Ok(copy)
    }

    /// Stores the layout object of a recording's verified `copy` (module doc, One clip). A
    /// video no layout can be made from goes without one; a failure of the target is the
    /// clip's, as for the picture and the sidecar.
    fn upload_layout(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
    ) -> Result<Option<String>, TransferError> {
        // Named as the picture and the sidecar are, from the file's place in the clips folder:
        // the target puts its own folder before it, and `layout_object` names the result.
        let name = object_name(&clip.video.with_extension(LAYOUT_EXTENSION))?;
        match layout_to_store(clip.video, copy) {
            Ok(bytes) => self.upload_bytes(&bytes, &name, clip.checksum).map(Some),
            Err(error) => {
                tracing::warn!("cloud: no layout object for clip {}: {error}", clip.clip);
                Ok(None)
            }
        }
    }
}

/// Records `object` beside the video, in `copy` and in the clip's journal for the next try.
fn note_beside(clip: &ClipUpload<'_>, copy: &mut CloudCopy, extension: &str, object: String) {
    copy.beside.insert(extension.to_owned(), object);
    let Some(mut journal) = Journal::load(clip.journal) else { return };
    journal.beside.clone_from(&copy.beside);
    if let Err(error) = journal.save(clip.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", clip.clip);
    }
}

/// A round that reached the parts landed none (module doc, A stuck upload): the journal
/// counts it for the next resume.
fn note_stalled(upload: &FileUpload<'_>, run: &mut Run) {
    let Some(journal) = run.journal.as_mut() else { return };
    journal.stalled = journal.stalled.saturating_add(1);
    tracing::warn!(
        "The upload of clip {} landed no part this round ({} in a row, upload {}).",
        upload.clip,
        journal.stalled,
        journal.upload_id.as_deref().unwrap_or("-")
    );
    if let Err(error) = journal.save(upload.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", upload.clip);
    }
}

/// Whether `error` is a call's last try of a failure that may pass (`super::retry`, Giving
/// up), not a stop or a failure of another class.
fn ran_out_of_tries(error: &TransferError) -> bool {
    matches!(error, TransferError::Target(error) if error.class() == ErrorClass::Later)
}

/// Whether an upload that ended with `error` is given up at the target: the object will not
/// be made from it. A stop, a failure the user mends (refused keys) and one that may pass
/// (a call out of its tries) leave it for the resume; a journal older than
/// `crate::journal::MAX_AGE` is not resumed, and its upload is aborted then.
fn gives_up(error: &TransferError) -> bool {
    match error {
        TransferError::Target(error) => error.class() == ErrorClass::Clip,
        TransferError::FileChanged | TransferError::WrongCopy(_) => true,
        TransferError::File { .. } | TransferError::Stopped => false,
    }
}

fn object_plan(upload: &FileUpload<'_>, plan: &PartPlan) -> ObjectPlan {
    ObjectPlan {
        name: upload.name.to_owned(),
        size: plan.size(),
        part_size: plan.part_size(),
        checksum: upload.checksum,
    }
}

/// `<game folder>/<file name>` of a file in the clips folder (module doc, One clip).
fn object_name(path: &Path) -> Result<String, TransferError> {
    let name = |path: &Path| path.file_name().and_then(|name| name.to_str()).map(str::to_owned);
    let folder = path.parent().and_then(name);
    match (folder, name(path)) {
        (Some(folder), Some(file)) => Ok(format!("{folder}/{file}")),
        _ => Err(TransferError::Target(TargetError::new(
            Problem::Rejected,
            "the clip's file has no folder and name that can name an object",
        ))),
    }
}
