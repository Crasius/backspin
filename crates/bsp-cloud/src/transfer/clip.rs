//! The upload of one clip: the video as `super::upload` sends a file, and what lies beside it.
//!
//! [`Transfer::upload_clip`] sends the video, then the picture, the input track and the sidecar,
//! under `<game folder>/<file name>`, the names they have in the clips folder, with the mark of a name that
//! is given once (`crate::target`); what lies beside the video has the video's. In a folder on a share it is
//! the first name that is free. When somebody else takes that for one of the files meanwhile, all of it goes
//! under another one, and what went before stays there (`crate::journal`, What it leaves). It returns
//! the [`CloudCopy`] of the video, with what the target has of the files beside it.
//!
//! Where the target names its objects, each file names the video it belongs to (`crate::beside`,
//! Labels): clips that go up side by side may have the same name.
//!
//! A clip whose video is not on this PC goes up from a copy of it at another target
//! ([`Transfer::reading`]); what lies beside the video goes from here as always.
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

use super::later::Beside;
use super::small::{Place, Sent, Small};
use super::stored::Stored;
use super::upload::{FileUpload, Uploading};
use super::{Transfer, TransferError};
use crate::beside::{INPUT, PICTURE, SIDECAR, label};
use crate::journal::{self, Journal};
use crate::source::{LAYOUT_EXTENSION, fetch_layout, layout_from, layout_to_store};
use crate::target::{Problem, TargetError};
use crate::verify::Verdict;
use crate::{CloudCopy, Objects, TargetId};

/// How often a clip starts over because its name in a folder was taken meanwhile (our own).
const NAMES: u32 = 3;

/// A clip on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct ClipUpload<'a> {
    pub clip: ClipId,
    pub target: &'a TargetId,
    /// The video, or where it was before it left this PC (module doc).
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
        let mut left = NAMES;
        loop {
            match self.once(clip) {
                Err(TransferError::Target(error)) if error.is(Problem::Taken) && left > 0 => {
                    tracing::info!("Clip {} goes under another name: {error}", clip.clip);
                    left -= 1;
                }
                ended => return ended,
            }
        }
    }

    /// The same under one name; [`Problem::Taken`] when somebody else took it for one of the files.
    fn once(&self, clip: &ClipUpload<'_>) -> Result<CloudCopy, TransferError> {
        let uploaded = self.0.upload_file(&FileUpload {
            clip: clip.clip,
            target: clip.target,
            path: clip.video,
            name: &object_name(clip.video)?,
            journal: clip.journal,
            // A copy's bytes go before their sum is known.
            checksum: clip.checksum && self.stored.is_none(),
        })?;
        let mut copy = CloudCopy {
            target: clip.target.clone(),
            object: uploaded.remote.object,
            beside: BTreeMap::new(),
            sent: BTreeMap::new(),
            objects: Objects {
                version: uploaded.remote.version,
                written: uploaded.written,
                ..Objects::default()
            },
            size: uploaded.file.size,
            file_modified: uploaded.file.modified,
            etag: uploaded.remote.etag.unwrap_or_default(),
            crc64nvme: uploaded.crc64nvme,
            uploaded: self.pace.clock.wall_now(),
            verified: uploaded.verdict == Verdict::Verified,
            left: Vec::new(),
        };
        // What an earlier try stored beside the video is not stored again.
        if let Some(journal) = Journal::load(clip.journal) {
            (copy.beside, copy.sent) = (journal.beside, journal.sent);
            copy.objects.beside = journal.objects;
        }
        let ended = self.beside(clip, &mut copy);
        if let Err(TransferError::Target(error)) = &ended
            && error.is(Problem::Taken)
        {
            forget(clip);
        }
        ended.map(|()| copy)
    }

    /// Sends what lies beside the video of `copy` and records it there.
    fn beside(&self, clip: &ClipUpload<'_>, copy: &mut CloudCopy) -> Result<(), TransferError> {
        if clip.recording
            && copy.verified
            && copy.stored(LAYOUT_EXTENSION).is_none()
            && let Some(layout) = self.upload_layout(clip, copy)?
        {
            self.note(clip, copy, (LAYOUT_EXTENSION, layout));
        }
        let files = [(PICTURE, clip.picture), (INPUT, clip.input), (SIDECAR, Some(clip.sidecar))];
        for (extension, file) in files {
            // A sidecar tells other PCs that there is a copy to rely on.
            let goes = copy.stored(extension).is_none() && (copy.verified || extension != SIDECAR);
            let Some(file) = file.filter(|_| goes) else { continue };
            let sent = if self.target.names_objects() {
                let name = object_name(&clip.video.with_extension(""))?;
                let label = label(&name, &copy.object, extension);
                Small(&self.0).file((extension, file), Place::Label(&label), clip.checksum)
            } else {
                Beside { transfer: &self.0, clip: clip.clip, checksum: clip.checksum }
                    .send(copy, (extension, file))
            };
            let sent = match sent {
                // The user removed the input data while the video went.
                Err(TransferError::File { source, .. })
                    if extension == INPUT && source.kind() == io::ErrorKind::NotFound =>
                {
                    continue;
                }
                sent => sent?,
            };
            if let Some(mark) = sent.mark {
                copy.sent.insert(extension.to_owned(), mark);
            }
            self.note(clip, copy, (extension, sent));
        }
        Ok(())
    }

    /// Stores the layout object of a recording's verified `copy` (module doc). A
    /// video no layout can be made from goes without one; a failure of the target is the
    /// clip's, as for the picture and the sidecar.
    fn upload_layout(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
    ) -> Result<Option<Sent>, TransferError> {
        let made = match self.stored {
            None => layout_to_store(clip.video, copy).map(Some),
            Some(Stored { at, copy: from }) => {
                let asked = self.attempt_on_lane(&mut self.backoff(), text!("call.read"), || {
                    fetch_layout(at, from)
                });
                let layout = match asked {
                    Err(TransferError::Target(error)) => Err(TransferError::Source(error)),
                    asked => asked,
                };
                layout?.map(|own| layout_from(own, copy)).transpose()
            }
        };
        let bytes = match made {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(None),
            Err(error) => {
                tracing::warn!("cloud: no layout object for clip {}: {error}", clip.clip);
                return Ok(None);
            }
        };
        let own = object_name(&clip.video.with_extension(""))?;
        let label = label(&own, &copy.object, LAYOUT_EXTENSION);
        let name = copy.sibling(LAYOUT_EXTENSION).filter(|_| !self.target.names_objects());
        let place = name.as_deref().map_or(Place::Label(&label), |name| Place::Name(name, None));
        Small(&self.0).bytes(bytes, place, clip.checksum).map(Some)
    }

    /// Records in `copy` what `went` up beside the video under `extension`, and in the clip's journal
    /// for the next try.
    fn note(&self, clip: &ClipUpload<'_>, copy: &mut CloudCopy, (extension, went): (&str, Sent)) {
        let own = went.own;
        if self.target.names_objects() {
            copy.beside.insert(extension.to_owned(), own.object);
        } else {
            copy.objects.beside.insert(extension.to_owned(), own);
        }
        let Some(mut journal) = Journal::load(clip.journal) else { return };
        journal.beside.clone_from(&copy.beside);
        journal.objects.clone_from(&copy.objects.beside);
        journal.sent.clone_from(&copy.sent);
        if let Err(error) = journal.save(clip.journal) {
            tracing::warn!("The journal of clip {} could not be written: {error}", clip.clip);
        }
    }
}

/// Removes the journal of `clip`, which is not whole and gets another name. What is there of it stays
/// (`crate::journal`, What it leaves).
fn forget(clip: &ClipUpload<'_>) {
    if let Some(journal) = Journal::load(clip.journal) {
        journal.say_left();
    }
    if let Err(error) = journal::remove(clip.journal) {
        tracing::warn!("The journal of clip {} could not be removed: {error}", clip.clip);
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

#[cfg(test)]
#[path = "clip_tests.rs"]
mod tests;
