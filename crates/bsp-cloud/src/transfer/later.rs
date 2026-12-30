//! What changed beside a video that is up already goes after it ([`Transfer::upload_beside`]), never
//! the video.
//!
//! - **Where names are keys** a file keeps the name of the video's object, whatever the clip is
//!   called here by now and whatever folder of the target new clips go to: it takes the place of
//!   the one before. Where others may have the name, it takes the place of no other one (`Beside::send`).
//! - **Where the target names objects** the file becomes an object of its own under a label that
//!   names its video (`crate::beside`, Labels). The one before stays until the caller has recorded
//!   the new copy and deletes it.
//!
//! The sidecar goes last here too, and not after a failure: what it says is then only said later.
//!
//! # Somebody else's file under the name
//! It stays, and stops no other file of the clip. The caller hears of it once: the copy notes what
//! there is of the file here as if it went ([`CloudCopy::sent`]), so it is tried again only when the
//! file here changes.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::text;
use bsp_model::ids::ClipId;

use super::clip::object_name;
use super::small::{Place, Sent, Small};
use super::{Transfer, TransferError};
use crate::CloudCopy;
use crate::beside::{SIDECAR, digest_of, label, mark_of};
use crate::target::names::LARGEST_SIDECAR;
use crate::target::{Problem, Recorded, RemoteStat, TargetError, Whose, read_named, whose};

/// The changed files of a clip whose video is on a target (module doc).
#[derive(Clone, Copy, Debug)]
pub struct BesideUpload<'a> {
    pub clip: ClipId,
    pub copy: &'a CloudCopy,
    /// Where the clip's video is or was.
    pub video: &'a Path,
    /// The files by their extension, in the order they go (`crate::beside::behind`).
    pub files: &'a [(&'static str, PathBuf)],
    pub checksum: bool,
}

/// Uploads the files of `upload` (module doc): the copy with those that went, and why the others did
/// not.
pub(super) fn upload_beside(
    transfer: &Transfer<'_>,
    upload: &BesideUpload<'_>,
) -> (CloudCopy, Result<(), TransferError>) {
    let mut copy = upload.copy.clone();
    let is_label = transfer.target.names_objects() || !copy.beside.is_empty();
    transfer.progress.begin(0, 0);
    let mut ended = Ok(());
    for (extension, path) in upload.files {
        let mark = mark_of(extension, path);
        let sent = if is_label {
            labelled(transfer, upload, (extension, path))
        } else {
            Beside { transfer, clip: upload.clip, checksum: upload.checksum }
                .send(&copy, (extension, path))
        };
        match sent {
            Ok(sent) => {
                let extension = (*extension).to_owned();
                if is_label {
                    copy.beside.insert(extension.clone(), sent.own.object);
                } else {
                    copy.objects.beside.insert(extension.clone(), sent.own);
                }
                if let Some(mark) = sent.mark {
                    copy.sent.insert(extension, mark);
                }
            }
            // It went since the look: what the target has of it stays.
            Err(TransferError::File { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            }
            // Somebody else's (module doc).
            Err(TransferError::Target(error)) if error.is(Problem::Taken) => {
                copy.sent.extend(mark.map(|mark| ((*extension).to_owned(), mark)));
                ended = Err(error.into());
            }
            Err(error) => return (copy, Err(error)),
        }
    }
    (copy, ended)
}

/// Sends a file as an object of its own (module doc).
fn labelled(
    transfer: &Transfer<'_>,
    upload: &BesideUpload<'_>,
    (extension, path): (&str, &Path),
) -> Result<Sent, TransferError> {
    let name = object_name(&upload.video.with_extension(""))?;
    let label = label(&name, &upload.copy.object, extension);
    Small(transfer).file((extension, path), Place::Label(&label), upload.checksum)
}

/// Sends a file beside a clip's video where names are keys (module doc).
pub(super) struct Beside<'t, 'a> {
    pub(super) transfer: &'t Transfer<'a>,
    pub(super) clip: ClipId,
    pub(super) checksum: bool,
}

impl Beside<'_, '_> {
    /// Sends the file at `path` under the name of the video of `copy`. When that was given once, whatever
    /// lies there is the copy's. Else the file goes in the place of the one the copy records or where
    /// nothing is. Another file there is not the clip's, and stays ([`Problem::Taken`]). Only a sidecar says
    /// itself whose it is ([`whose`]).
    pub(super) fn send(
        &self,
        copy: &CloudCopy,
        (extension, path): (&str, &Path),
    ) -> Result<Sent, TransferError> {
        let name = copy.sibling(extension).ok_or_else(|| {
            let why = text!("transfer.no_object_name");
            TransferError::Target(TargetError::new(Problem::Rejected, why))
        })?;
        let put = |over: Option<&RemoteStat>| {
            let place = Place::Name(&name, over);
            Small(self.transfer).file((extension, path), place, self.checksum)
        };
        if self.transfer.target.is_once(&copy.object) {
            return put(None);
        }
        let own = copy.stored(extension);
        let sent = match put(own.as_ref().map(|own| &own.stat)) {
            Err(TransferError::Target(error)) if own.is_some() && error.is(Problem::Missing) => {
                put(None)
            }
            sent => sent,
        };
        match sent {
            Err(TransferError::Target(error))
                if extension == SIDECAR && error.is(Problem::Taken) => {}
            sent => return sent,
        }
        if own.is_none()
            && let Some(there) = self.says_the_same(&name, path)?
        {
            return Ok(there);
        }
        let video = copy.video();
        let look = || whose(self.transfer.target, self.clip, (copy, Some(&video)));
        let mut backoff = self.transfer.backoff();
        match self.transfer.attempt_on_lane(&mut backoff, text!("call.ask"), look)? {
            Whose::Nobodys => put(None),
            Whose::Clips(stat) => put(Some(&stat)),
            Whose::Others => Err(TargetError::taken(text!("call.file")).into()),
        }
    }

    /// The sidecar `name` at the target when it says what the one at `path` does: nothing has to go. An
    /// earlier build recorded none of its sidecars, and whose each of them is takes a look at its video,
    /// which on a share is read whole.
    fn says_the_same(&self, name: &str, path: &Path) -> Result<Option<Sent>, TransferError> {
        let mark = mark_of(SIDECAR, path);
        let look = || read_named(self.transfer.target, name, LARGEST_SIDECAR);
        let there =
            self.transfer.attempt_on_lane(&mut self.transfer.backoff(), text!("call.ask"), look)?;
        let same = there.filter(|(_, bytes)| mark.is_some() && digest_of(bytes) == mark);
        // It was only found there (`super::small`, Under the video's name).
        let found = |stat| RemoteStat { version: None, ..stat };
        Ok(same.map(|(stat, _)| Sent {
            own: Recorded { object: name.to_owned(), stat: found(stat) },
            mark,
        }))
    }
}

#[cfg(test)]
#[path = "later_tests.rs"]
mod tests;
