//! The files beside a video on their way up: the picture, the input track, the sidecar and a
//! recording's layout ([`Small`]).
//!
//! They keep no journal of their own: they are small, and a try that ends begins again. Each goes
//! through the transfer's progress as a video's parts do, so the quiet line knows their bytes as our
//! own. Only an input track may be larger than a part, that of a long recording: it goes up part by
//! part, one in memory at a time. An upload the target began and that does not end well is aborted
//! there.
//!
//! # Under the video's name
//! What lies beside a video whose name was given once is the clip's (`crate::target`, A name that is given
//! once). A file goes there without a look, in the place of the one before if there is one; one whose
//! answer was lost is asked for first ([`arrived`]).
//!
//! Under any other name another clip may have a file: in a folder on a share, or beside a video an earlier
//! build sent to a bucket. An object there that is not the one it takes the place of is
//! [`Problem::Taken`]. One with the very bytes that are sent was most likely sent by a try whose answer was
//! lost or whose program died. It counts as sent, but not as an object this upload made: its record has no
//! version, so on a share it never goes by itself.

use std::fs::File;
use std::io::{Cursor, ErrorKind, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use bsp_i18n::text;
use bsp_model::units::ByteSize;

use super::memory::{HELD, Holding};
use super::summing::Sum;
use super::upload::Uploading;
use super::{Backoff, PartPlan, Transfer, TransferError};
use crate::beside::{INPUT, SIDECAR, digest_of};
use crate::pace::Watched;
use crate::target::{
    ObjectPlan, Piece, PieceDone, Problem, Recorded, RemoteRef, RemoteStat, Session, Target,
    TargetError, there,
};
use crate::verify::{Crc64Nvme, Md5, bare_etag, crc64_of_parts, etag_of_parts};

/// Where a file goes.
#[derive(Clone, Copy, Debug)]
pub(super) enum Place<'a> {
    /// Under this label, at a target that names objects by itself.
    Label(&'a str),
    /// Under this full name; in the place of what the target said this of, where others may have the name.
    Name(&'a str, Option<&'a RemoteStat>),
}

/// A piece of a file, small enough for memory.
struct Part {
    number: u32,
    md5: Md5,
    crc64nvme: Option<u64>,
    bytes: Vec<u8>,
    /// Its share of the memory for files, while it lives.
    _held: Option<Holding<'static>>,
}

/// A file that went up.
pub(super) struct Sent {
    pub(super) own: Recorded,
    /// What the copy records of it (`crate::CloudCopy::sent`); `None` for a sidecar that does not
    /// read, and for a layout.
    pub(super) mark: Option<u64>,
}

/// The uploads of files beside the video of a clip, over a transfer (module doc).
pub(super) struct Small<'t, 'a>(pub(super) &'t Transfer<'a>);

impl<'a> std::ops::Deref for Small<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        self.0
    }
}

impl Small<'_, '_> {
    /// Uploads the file at `path`, which is beside its video under `extension`.
    pub(super) fn file(
        &self,
        (extension, path): (&str, &Path),
        place: Place<'_>,
        checksum: bool,
    ) -> Result<Sent, TransferError> {
        if extension == INPUT {
            return self.track(path, place, checksum);
        }
        let bytes = std::fs::read(path).map_err(TransferError::file(text!("file.read")))?;
        let mark =
            if extension == SIDECAR { digest_of(&bytes) } else { u64::try_from(bytes.len()).ok() };
        Ok(Sent { mark, ..self.bytes(bytes, place, checksum)? })
    }

    /// Uploads the input track at `path`, which may be several parts long.
    fn track(&self, path: &Path, place: Place<'_>, checksum: bool) -> Result<Sent, TransferError> {
        let file = File::open(path).map_err(TransferError::file(text!("file.open")))?;
        let len = file.metadata().map_err(TransferError::file(text!("file.stamp")))?.len();
        let plan = PartPlan::cut(ByteSize::from_bytes(len), self.part_size.as_bytes());
        let sent = self.parts(&plan, place, checksum, |number| {
            let len = plan.part(number).map_or(0, |part| part.len);
            let held = HELD.take(self.pace.wait, len).ok_or(TransferError::Stopped)?;
            Ok(Part { _held: Some(held), ..read_part(&file, &plan, number, checksum)? })
        })?;
        Ok(Sent { mark: Some(len), ..sent })
    }

    /// Uploads `bytes` in one piece; the object it became.
    pub(super) fn bytes(
        &self,
        bytes: Vec<u8>,
        place: Place<'_>,
        checksum: bool,
    ) -> Result<Sent, TransferError> {
        let size = ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let plan = PartPlan::cut(size, size.as_bytes());
        let crc64nvme = checksum.then(|| Crc64Nvme::of(&bytes));
        let mut whole =
            Some(Part { number: 1, md5: Md5::of(&bytes), crc64nvme, bytes, _held: None });
        self.parts(&plan, place, checksum, |_one| whole.take().ok_or(TransferError::FileChanged))
    }

    /// Uploads the parts of `plan` that `read` gives, one after the other.
    fn parts(
        &self,
        plan: &PartPlan,
        place: Place<'_>,
        checksum: bool,
        mut read: impl FnMut(u32) -> Result<Part, TransferError>,
    ) -> Result<Sent, TransferError> {
        let (name, is_full_name, over) = match place {
            Place::Label(name) => (name, false, None),
            Place::Name(name, over) => (name, true, over.cloned()),
        };
        let object = ObjectPlan {
            name: name.to_owned(),
            is_full_name,
            size: plan.size(),
            part_size: plan.part_size(),
            checksum,
            over,
        };
        let mut backoff = self.backoff();
        let session = self.attempt_on_lane(&mut backoff, text!("call.begin"), || {
            self.target.begin(&object, None)
        })?;
        self.progress.more(plan.size().as_bytes());
        let sent = (1..=plan.count())
            .map(|number| self.part(&session, &read(number)?, &mut backoff))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|parts| self.finish(&session, &parts, &mut backoff));
        if sent.is_err() {
            self.give_up(&session, &mut backoff);
        }
        sent.map(|RemoteRef { object, etag, version }| {
            let etag = etag.unwrap_or_default();
            let stat = RemoteStat { size: plan.size(), etag, version, ..RemoteStat::default() };
            Sent { own: Recorded { object, stat }, mark: None }
        })
    }

    fn part(
        &self,
        session: &Session,
        part: &Part,
        backoff: &mut Backoff,
    ) -> Result<PieceDone, TransferError> {
        let len = u64::try_from(part.bytes.len()).unwrap_or(u64::MAX);
        let (number, md5, crc64nvme) = (part.number, Some(part.md5), part.crc64nvme);
        let is_whole = session.upload_id.is_none();
        let own = (len, Sum { md5, crc64nvme });
        let mut looks = is_whole && self.may_meet_another(session);
        self.attempt_on_lane(backoff, text!("call.file"), || {
            if std::mem::replace(&mut looks, is_whole)
                && let Some(own) = arrived(self.target, session, own)?
            {
                return Ok(own);
            }
            let mut body =
                Watched::new(Cursor::new(part.bytes.as_slice()), self.pace, self.progress);
            let sent =
                self.target.send(session, Piece { number, len, md5, crc64nvme, body: &mut body });
            if sent.is_err() {
                self.progress.take_back(body.passed());
            }
            match sent {
                Err(error) if is_whole && error.is(Problem::Taken) => {
                    arrived(self.target, session, own)?.ok_or(error)
                }
                sent => sent,
            }
        })
    }

    /// Whether the file of `session` may meet another one's that the target does not look at: nobody else
    /// has a name that was given once, and at one the file takes the place of the target looks
    /// ([`ObjectPlan::over`]).
    fn may_meet_another(&self, session: &Session) -> bool {
        session.over.is_none() && !self.target.is_once(&session.object)
    }

    fn finish(
        &self,
        session: &Session,
        parts: &[PieceDone],
        backoff: &mut Backoff,
    ) -> Result<RemoteRef, TransferError> {
        let looks = session.upload_id.is_some() && self.may_meet_another(session);
        let crc64nvme = crc64_of_parts(parts.iter().map(|part| (part.crc64nvme, part.len)))
            .filter(|_| session.checksum);
        let mut is_found = false;
        let finished = self.attempt_on_lane(backoff, text!("call.finish"), || {
            if looks && let Some(there) = self.made(session, parts)? {
                is_found = true;
                return Ok(there);
            }
            match self.target.finish(session, parts, crc64nvme) {
                Err(error) if matches!(error.problem, Problem::Missing | Problem::Taken) => {
                    let there = self.made(session, parts)?.ok_or(error)?;
                    is_found = true;
                    Ok(there)
                }
                finished => finished,
            }
        });
        if is_found {
            self.give_up(session, backoff);
        }
        finished
    }

    /// Aborts `session`; what does not go stays for the next clean-up.
    fn give_up(&self, session: &Session, backoff: &mut Backoff) {
        if let Err(error) = Uploading(self.0).abort(session, backoff) {
            let name = &session.object;
            tracing::warn!("The unfinished upload of {name} stays on the target: {error}");
        }
    }

    /// The object of `session`, when it is there already as `parts` make it; [`Problem::Taken`] when it may
    /// be another one's ([`Self::may_meet_another`]).
    fn made(
        &self,
        session: &Session,
        parts: &[PieceDone],
    ) -> Result<Option<RemoteRef>, TargetError> {
        let Some(now) = there(self.target, &session.object)? else { return Ok(None) };
        let size: u64 = parts.iter().map(|part| part.len).sum();
        let md5s: Vec<_> = parts.iter().map(|part| part.md5).collect();
        let etag = etag_of_parts(&md5s, session.upload_id.is_none());
        let crc64nvme = crc64_of_parts(parts.iter().map(|part| (part.crc64nvme, part.len)));
        let is_same = now.size.as_bytes() == size
            && (etag.is_some_and(|etag| etag == bare_etag(&now.etag))
                || crc64nvme.is_some() && crc64nvme == now.crc64nvme);
        if !is_same && self.may_meet_another(session) {
            return Err(TargetError::taken(text!("call.object")));
        }
        let object = session.object.clone();
        let version = now.version.filter(|_| self.target.is_once(&object));
        Ok(is_same.then_some(RemoteRef { object, etag: Some(now.etag), version }))
    }
}

/// The whole object under the name of `session`, when it is what is sent there: `len` bytes with `sum`
/// (module doc, Under the video's name). `None` when it has to go: none is there, or one it takes the place
/// of; [`Problem::Taken`] when it is another one's.
pub(super) fn arrived(
    target: &dyn Target,
    session: &Session,
    (len, sum): (u64, Sum),
) -> Result<Option<PieceDone>, TargetError> {
    let now = match there(target, &session.object) {
        // A key that may not list the bucket is told no more of an object that is not there \[docs:
        // <https://docs.aws.amazon.com/AmazonS3/latest/API/API_HeadObject.html>\]. The send says the rest.
        Err(error) if error.is(Problem::KeysRefused) => return Ok(None),
        now => now?,
    };
    let Some(now) = now else { return Ok(None) };
    if session.over.as_ref().is_some_and(|over| over.matches(&now)) {
        return Ok(None);
    }
    let Sum { md5, crc64nvme } = sum;
    let is_same = now.size.as_bytes() == len
        && (md5.is_some_and(|md5| bare_etag(&now.etag) == md5.to_string())
            || crc64nvme.is_some() && crc64nvme == now.crc64nvme);
    let is_ours = target.is_once(&session.object);
    if !is_same {
        return if is_ours { Ok(None) } else { Err(TargetError::taken(text!("call.object"))) };
    }
    let version = now.version.filter(|_| is_ours);
    Ok(Some(PieceDone { number: 1, len, md5, etag: now.etag, crc64nvme, version }))
}

/// Reads part `number` of `plan` from `file` and hashes it; a file that ends before the part
/// does is a file that changed.
fn read_part(
    mut file: &File,
    plan: &PartPlan,
    number: u32,
    checksum: bool,
) -> Result<Part, TransferError> {
    let range = plan.part(number).ok_or(TransferError::FileChanged)?;
    let len = usize::try_from(range.len).map_err(|_| TransferError::FileChanged)?;
    let mut bytes = vec![0_u8; len];
    let read = file.seek(SeekFrom::Start(range.start)).and_then(|_| file.read_exact(&mut bytes));
    read.map_err(|error| match error.kind() {
        ErrorKind::UnexpectedEof => TransferError::FileChanged,
        _ => TransferError::file(text!("file.read"))(error),
    })?;
    let crc64nvme = checksum.then(|| Crc64Nvme::of(&bytes));
    Ok(Part { number, md5: Md5::of(&bytes), crc64nvme, bytes, _held: None })
}
