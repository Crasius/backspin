//! The upload of one clip: the video as `super::upload` sends a file, and what lies beside it.
//!
//! [`Transfer::upload_clip`] sends the video, then the picture, the input track and the sidecar,
//! under `<game folder>/<file name>`, the names they have in the clips folder. It returns the
//! [`CloudCopy`] of the video, with what the target has of the files beside it
//! ([`CloudCopy::sent`]) and their objects when it named them itself ([`CloudCopy::beside`]).
//!
//! A long recording that went up verified gets its layout object right after the video
//! (`crate::source::layout`), so the app opens it from the cloud without reading a fragment.
//! The layout is a help and not part of the copy: a video it cannot be made from goes up
//! without one and opens slower. A copy without a proof goes up without its sidecar: another PC would
//! take the clip into its library as one that is safe there.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use bsp_i18n::text;
use bsp_model::ids::ClipId;

use super::small::{Name, Sent, Small};
use super::upload::{FileUpload, Uploading};
use super::{Transfer, TransferError};
use crate::beside::{INPUT, PICTURE, SIDECAR};
use crate::journal::Journal;
use crate::source::{LAYOUT_EXTENSION, layout_to_store};
use crate::target::{Problem, Recorded, TargetError};
use crate::verify::Verdict;
use crate::{CloudCopy, Objects, TargetId};

/// A clip on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct ClipUpload<'a> {
    pub clip: ClipId,
    pub target: &'a TargetId,
    pub video: &'a Path,
    /// The clip's picture, when it has one.
    pub picture: Option<&'a Path>,
    /// Its input track, when it has one.
    pub input: Option<&'a Path>,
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
    /// Uploads a clip: its video, then its picture, its input track and its sidecar (module doc).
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
            sent: BTreeMap::new(),
            objects: Objects { version: uploaded.remote.version, ..Objects::default() },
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
        if by_itself && let Some(journal) = Journal::load(clip.journal) {
            (copy.beside, copy.sent) = (journal.beside, journal.sent);
        }
        let held = |copy: &CloudCopy, extension: &str| copy.beside.contains_key(extension);
        if clip.recording
            && copy.verified
            && !held(&copy, LAYOUT_EXTENSION)
            && let Some(layout) = self.upload_layout(clip, &copy)?
        {
            note_beside(clip, &mut copy, (LAYOUT_EXTENSION, layout, by_itself));
        }
        let files = [(PICTURE, clip.picture), (INPUT, clip.input), (SIDECAR, Some(clip.sidecar))];
        for (extension, file) in files {
            // A sidecar tells other PCs that there is a copy to rely on.
            let goes = !held(&copy, extension) && (copy.verified || extension != SIDECAR);
            let Some(file) = file.filter(|_| goes) else { continue };
            let name = object_name(file)?;
            let sent =
                Small(&self.0, clip.clip).file((extension, file), Name::New(&name), clip.checksum);
            let Sent { own, mark } = match sent {
                // The user removed the input data while the video went.
                Err(TransferError::File { source, .. })
                    if extension == INPUT && source.kind() == io::ErrorKind::NotFound =>
                {
                    continue;
                }
                sent => sent?,
            };
            if let Some(mark) = mark {
                copy.sent.insert(extension.to_owned(), mark);
            }
            note_beside(clip, &mut copy, (extension, own, by_itself));
        }
        Ok(copy)
    }

    /// Stores the layout object of a recording's verified `copy` (module doc). A
    /// video no layout can be made from goes without one; a failure of the target is the
    /// clip's, as for the picture and the sidecar.
    fn upload_layout(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
    ) -> Result<Option<Recorded>, TransferError> {
        // Named as the picture and the sidecar are, from the file's place in the clips folder:
        // the target puts its own folder before it, and `layout_object` names the result.
        let name = object_name(&clip.video.with_extension(LAYOUT_EXTENSION))?;
        match layout_to_store(clip.video, copy) {
            Ok(bytes) => {
                Small(&self.0, clip.clip).bytes(bytes, Name::New(&name), clip.checksum).map(Some)
            }
            Err(error) => {
                tracing::warn!("cloud: no layout object for clip {}: {error}", clip.clip);
                Ok(None)
            }
        }
    }
}

/// Records in `copy` that `own` went up beside the video under `extension`. Where the target names
/// objects `by_itself`, the clip's journal hears of it too, for the next try.
fn note_beside(
    clip: &ClipUpload<'_>,
    copy: &mut CloudCopy,
    (extension, own, by_itself): (&str, Recorded, bool),
) {
    if !by_itself {
        copy.objects.beside.insert(extension.to_owned(), own);
        return;
    }
    copy.beside.insert(extension.to_owned(), own.object);
    let Some(mut journal) = Journal::load(clip.journal) else { return };
    journal.beside.clone_from(&copy.beside);
    journal.sent.clone_from(&copy.sent);
    if let Err(error) = journal.save(clip.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", clip.clip);
    }
}

/// `<game folder>/<file name>` of a file in the clips folder (module doc).
pub(super) fn object_name(path: &Path) -> Result<String, TransferError> {
    let name = |path: &Path| path.file_name().and_then(|name| name.to_str()).map(str::to_owned);
    let folder = path.parent().and_then(name);
    match (folder, name(path)) {
        (Some(folder), Some(file)) => Ok(format!("{folder}/{file}")),
        _ => Err(TransferError::Target(TargetError::new(
            Problem::Rejected,
            text!("transfer.no_object_name"),
        ))),
    }
}
