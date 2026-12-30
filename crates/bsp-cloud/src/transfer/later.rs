//! What changed beside a video that is up already goes after it ([`Transfer::upload_beside`]), never
//! the video.
//!
//! - **Where names are keys** a file keeps the name of the video's object, whatever the clip is
//!   called here by now and whatever folder of the target new clips go to: it takes the place of
//!   the one before.
//! - **Where the target names objects** the file becomes an object of its own under a label that
//!   names its video (`crate::beside`, Labels). The one before stays until the caller has recorded
//!   the new copy and deletes it.
//!
//! The sidecar goes last here too, and not after a failure: what it says is then only said later.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::text;
use bsp_model::ids::ClipId;

use super::clip::object_name;
use super::small::{Name, Small};
use super::{Transfer, TransferError};
use crate::CloudCopy;
use crate::beside::label;
use crate::target::{Problem, TargetError};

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
    transfer.progress.begin(0, 0);
    for (extension, path) in upload.files {
        let sent = name_of(upload, extension).and_then(|(name, is_label)| {
            let name = if is_label { Name::New(&name) } else { Name::Full(&name) };
            let sent =
                Small(transfer, upload.clip).file((extension, path), name, upload.checksum)?;
            Ok((sent, is_label))
        });
        match sent {
            Ok((sent, is_label)) => {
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
            Err(error) => return (copy, Err(error)),
        }
    }
    (copy, Ok(()))
}

/// The name of the file with `extension`, and whether it is a label alone (module doc).
fn name_of(upload: &BesideUpload<'_>, extension: &str) -> Result<(String, bool), TransferError> {
    let copy = upload.copy;
    if !copy.beside.is_empty() {
        let name = object_name(&upload.video.with_extension(""))?;
        return Ok((label(&name, &copy.object, extension), true));
    }
    let name = copy.sibling(extension).ok_or_else(|| {
        TransferError::Target(TargetError::new(Problem::Rejected, text!("transfer.no_object_name")))
    })?;
    Ok((name, false))
}

#[cfg(test)]
#[path = "later_tests.rs"]
mod tests;
