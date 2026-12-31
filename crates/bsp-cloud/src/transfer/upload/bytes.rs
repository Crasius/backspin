//! The bytes of an upload, wherever they come from ([`Bytes`]), and those of a part on their way out
//! ([`Passing`]).

use std::io::{self, Read};

use bsp_i18n::text;

use super::super::TransferError;
use super::super::file::{Body, Source};
use super::super::stored::{Relayed, Stored};
use super::super::summing::{Sum, unread_as};
use super::FileUpload;
use crate::target::{ByteRange, PieceDone, Problem, Proof, RemoteRef, TargetError};
use crate::verify::{FileStamp, Md5, Mismatch, bare_etag};

/// What an upload reads.
pub(super) enum Bytes<'a> {
    File(Source),
    Stored { copy: Stored<'a>, remote: RemoteRef },
}

impl<'a> Bytes<'a> {
    pub(super) fn of(
        upload: &FileUpload<'_>,
        stored: Option<Stored<'a>>,
    ) -> Result<Self, TransferError> {
        if let Some(copy) = stored {
            return Ok(Self::Stored { copy, remote: RemoteRef::of_copy(copy.copy) });
        }
        let file = Source::open(upload.path).map_err(TransferError::file(text!("file.open")))?;
        Ok(Self::File(file))
    }

    pub(super) fn stamp(&self) -> Result<FileStamp, TransferError> {
        match self {
            Self::File(file) => file.stamp().map_err(TransferError::file(text!("file.stamp"))),
            Self::Stored { copy, .. } => Ok(copy.stamp()),
        }
    }

    /// The bytes of `range`. Those of a file are summed up when `is_summed`, a copy's always: they are
    /// held against the copy.
    pub(super) fn part(
        &self,
        range: ByteRange,
        is_summed: bool,
    ) -> Result<Passing<'_>, TargetError> {
        Ok(match self {
            Self::File(file) => {
                Passing::File(file.body((range.start, range.start + range.len), is_summed))
            }
            Self::Stored { copy, remote } => {
                let mut body = copy.body(remote, range);
                body.opened()?;
                Passing::Stored(body)
            }
        })
    }
}

/// The bytes of a part.
pub(super) enum Passing<'a> {
    File(Body<'a>),
    Stored(Relayed<'a>),
}

/// Why a part's bytes could not be read.
pub(super) enum Unread {
    File(io::Error),
    Copy(TargetError),
    /// They came, and are not what the copy records.
    Other,
}

impl From<Unread> for TransferError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::File(error) => unread_as(error),
            Unread::Copy(error) => Self::Source(error),
            Unread::Other => Self::OtherVideo(Mismatch::Etag),
        }
    }
}

impl Passing<'_> {
    /// The sums that were made of what passed, and why the rest did not come.
    pub(super) fn ended(self) -> (Sum, Option<Unread>) {
        match self {
            Self::File(mut body) => {
                let sum = Sum { md5: None, crc64nvme: body.crc64nvme() };
                (sum, body.failed().map(Unread::File))
            }
            Self::Stored(body) => {
                let (sum, failed) = body.ended();
                (sum, failed.map(Unread::Copy))
            }
        }
    }
}

impl Read for Passing<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(body) => body.read(into),
            Self::Stored(body) => body.read(into),
        }
    }
}

/// What the target says of a part, held against the sums of what went. Where its checksum is the `proof`, an
/// `ETag` proves nothing: under a key of the service it has the form of an MD5 and is none.
pub(super) fn held_against(
    done: PieceDone,
    own: Sum,
    proof: Proof,
) -> Result<PieceDone, TargetError> {
    let is_other = |came: u64| own.crc64nvme.is_some_and(|own| own != came);
    let came = Md5::from_hex(&bare_etag(&done.etag)).filter(|_| proof != Proof::Checksum);
    if done.crc64nvme.is_some_and(is_other)
        || own.md5.zip(came).is_some_and(|(own, came)| own != came)
    {
        let why = text!("s3.damaged");
        return Err(TargetError::of_call(Problem::Damaged, text!("call.part"), why));
    }
    let (md5, crc64nvme) = (own.md5.or(done.md5), own.crc64nvme.or(done.crc64nvme));
    Ok(PieceDone { md5, crc64nvme, ..done })
}
