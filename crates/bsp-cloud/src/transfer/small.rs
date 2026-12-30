//! The files beside a video on their way up: the picture, the input track, the sidecar and a
//! recording's layout ([`Small`]).
//!
//! They keep no journal: they are small, and a try that ends begins again. Each goes through the
//! transfer's progress as a video's parts do, so the quiet line knows their bytes as our own. Only an input track may be larger than a part, that
//! of a long recording: it goes up part by part, one in memory at a time. An upload the target
//! began and that does not end well is aborted there.

use std::fs::File;
use std::io::{Cursor, ErrorKind, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use bsp_i18n::text;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::upload::Uploading;
use super::{Backoff, PartPlan, Transfer, TransferError};
use crate::beside::{INPUT, SIDECAR, digest_of};
use crate::pace::Watched;
use crate::target::{ObjectPlan, Piece, PieceDone, Recorded, RemoteRef, RemoteStat, Session};
use crate::verify::{Crc64Nvme, Md5, crc64_of_parts};

/// The name an object gets.
#[derive(Clone, Copy, Debug)]
pub(super) enum Name<'a> {
    /// Under the target's root.
    New(&'a str),
    /// The full one, beside a video that is there ([`ObjectPlan::is_full_name`]).
    Full(&'a str),
}

/// A piece of a file, small enough for memory.
struct Part {
    number: u32,
    md5: Md5,
    crc64nvme: Option<u64>,
    bytes: Vec<u8>,
}

/// A file that went up.
pub(super) struct Sent {
    pub(super) own: Recorded,
    /// What the copy records of it (`crate::CloudCopy::sent`); `None` for a sidecar that does not
    /// read.
    pub(super) mark: Option<u64>,
}

/// The uploads of files beside the video of a clip, over a transfer (module doc).
pub(super) struct Small<'t, 'a>(pub(super) &'t Transfer<'a>, pub(super) ClipId);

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
        name: Name<'_>,
        checksum: bool,
    ) -> Result<Sent, TransferError> {
        if extension == INPUT {
            return self.track(path, name, checksum);
        }
        let bytes = std::fs::read(path).map_err(TransferError::file(text!("file.read")))?;
        let mark =
            if extension == SIDECAR { digest_of(&bytes) } else { u64::try_from(bytes.len()).ok() };
        Ok(Sent { own: self.bytes(bytes, name, checksum)?, mark })
    }

    /// Uploads the input track at `path`, which may be several parts long.
    fn track(&self, path: &Path, name: Name<'_>, checksum: bool) -> Result<Sent, TransferError> {
        let file = File::open(path).map_err(TransferError::file(text!("file.open")))?;
        let len = file.metadata().map_err(TransferError::file(text!("file.stamp")))?.len();
        let plan = PartPlan::cut(ByteSize::from_bytes(len), self.part_size.as_bytes());
        let own =
            self.parts(&plan, name, checksum, |number| read_part(&file, &plan, number, checksum))?;
        Ok(Sent { own, mark: Some(len) })
    }

    /// Uploads `bytes` in one piece; the object it became.
    pub(super) fn bytes(
        &self,
        bytes: Vec<u8>,
        name: Name<'_>,
        checksum: bool,
    ) -> Result<Recorded, TransferError> {
        let size = ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let plan = PartPlan::cut(size, size.as_bytes());
        let crc64nvme = checksum.then(|| Crc64Nvme::of(&bytes));
        let mut whole = Some(Part { number: 1, md5: Md5::of(&bytes), crc64nvme, bytes });
        self.parts(&plan, name, checksum, |_one| whole.take().ok_or(TransferError::FileChanged))
    }

    /// Uploads the parts of `plan` that `read` gives, one after the other.
    fn parts(
        &self,
        plan: &PartPlan,
        name: Name<'_>,
        checksum: bool,
        mut read: impl FnMut(u32) -> Result<Part, TransferError>,
    ) -> Result<Recorded, TransferError> {
        let (name, is_full_name) = match name {
            Name::New(name) => (name, false),
            Name::Full(name) => (name, true),
        };
        let object = ObjectPlan {
            name: name.to_owned(),
            is_full_name,
            size: plan.size(),
            part_size: plan.part_size(),
            checksum,
            clip: Some(self.1),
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
        if sent.is_err()
            && let Err(error) = Uploading(self.0).abort(&session, &mut backoff)
        {
            tracing::warn!("The unfinished upload of {name} stays on the target: {error}");
        }
        sent.map(|RemoteRef { object, etag, version }| {
            let etag = etag.unwrap_or_default();
            Recorded {
                object,
                stat: RemoteStat { size: plan.size(), etag, version, crc64nvme: None },
            }
        })
    }

    fn part(
        &self,
        session: &Session,
        part: &Part,
        backoff: &mut Backoff,
    ) -> Result<PieceDone, TransferError> {
        let len = u64::try_from(part.bytes.len()).unwrap_or(u64::MAX);
        self.attempt_on_lane(backoff, text!("call.file"), || {
            let mut body =
                Watched::new(Cursor::new(part.bytes.as_slice()), self.pace, self.progress);
            let (number, md5, crc64nvme) = (part.number, Some(part.md5), part.crc64nvme);
            let sent =
                self.target.send(session, Piece { number, len, md5, crc64nvme, body: &mut body });
            if sent.is_err() {
                self.progress.take_back(body.passed());
            }
            sent
        })
    }

    fn finish(
        &self,
        session: &Session,
        parts: &[PieceDone],
        backoff: &mut Backoff,
    ) -> Result<RemoteRef, TransferError> {
        let crc64nvme = crc64_of_parts(parts.iter().map(|part| (part.crc64nvme, part.len)))
            .filter(|_| session.checksum);
        self.attempt_on_lane(backoff, text!("call.finish"), || {
            self.target.finish(session, parts, crc64nvme)
        })
    }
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
    Ok(Part { number, md5: Md5::of(&bytes), crc64nvme, bytes })
}
