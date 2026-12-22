//! The upload of one clip: the video as `super::upload` sends a file, and what lies beside it.
//!
//! [`Transfer::upload_clip`] sends the video, then the picture, then the sidecar,
//! under `<game folder>/<file name>`, the names they have in the clips folder. The picture and
//! the sidecar are small and go up whole. It returns the [`CloudCopy`] of the video, with the
//! objects beside it when the target named them itself ([`CloudCopy::beside`]).
//!
//! A long recording that went up verified gets its layout object right after the video
//! (`crate::source::layout`), so the app opens it from the cloud without reading a fragment.
//! The layout is a help and not part of the copy: a video it cannot be made from goes up
//! without one and opens slower.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::upload::{FileUpload, Uploading};
use super::{Backoff, Transfer, TransferError};
use crate::journal::Journal;
use crate::source::{LAYOUT_EXTENSION, layout_to_store};
use crate::target::{ObjectPlan, Piece, Problem, RemoteRef, Session, TargetError};
use crate::verify::{Crc64Nvme, Md5, Verdict};
use crate::{CloudCopy, TargetId};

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

/// The upload of a clip over a transfer (module doc).
pub(super) struct UploadingClip<'t, 'a>(pub(super) Uploading<'t, 'a>);

impl<'a> std::ops::Deref for UploadingClip<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        &self.0
    }
}

impl UploadingClip<'_, '_> {
    /// Uploads a clip: its video, then its picture, then its sidecar (module doc).
    /// The copy is the caller's to record in the sidecar; the journal goes after that.
    pub(super) fn upload_clip(&self, clip: &ClipUpload<'_>) -> Result<CloudCopy, TransferError> {
        let video = object_name(clip.video)?;
        let uploaded = self.0.upload_file(&FileUpload {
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
            && let Err(error) = self.0.abort(&session, &mut backoff)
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

    /// Stores the layout object of a recording's verified `copy` (module doc). A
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

/// `<game folder>/<file name>` of a file in the clips folder (module doc).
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
