//! The upload of one clip: the video as `super::upload` sends a file, and what lies beside it.
//!
//! [`Transfer::upload_clip`] sends the video, then the picture and the input track, and the sidecar after
//! them, so a sidecar means that the clip is whole. They go
//! under `<game folder>/<file name>`, the names they have in the clips folder, with the mark of a name that
//! is given once (`crate::target`); what lies beside the video has the video's, and at a target that names its
//! objects a label that names the video (`crate::beside`, Labels). In a folder on a share it is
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
//!
//! **An upload that goes on** may have sent a file beside the video and never heard so: it was stopped, or the
//! program ended, before the answer was in the journal. Under a name that was given once what lies there is
//! this upload's (`crate::target`), so what the journal does not name goes away before the file is sent
//! (`UploadingClip::clears_the_unheard`). A bucket that keeps versions would keep it behind the new one, and
//! an input track that was removed meanwhile would stay for good. An answer that is lost within one try is
//! asked for there (`super::small`, Under the video's name).
//!
//! What goes beside the video belongs to this clip and to the video that went up (`super::small`, Whose they
//! are). When the user cut the clip meanwhile, or gave its name to another one, nothing goes beside it: the
//! clip starts over, and the video without a sidecar is no clip to anybody.
//!
//! Each file takes a round trip or, where the target gives the address, three, and on a fast line they are a
//! good part of a small clip's time: so the picture and the input track go at the same time to a bucket, where
//! each has a call of its own and a name that is given once. They go one after the other
//! - to a target that names its objects: such a service takes one upload of a job after the other;
//! - under a name that is not given once, as in a folder: when somebody else has one of the names by then, the
//!   clip goes under another one, and nothing more of it may stay under the first;
//! - in a move of many clips, which bounds its small calls by the clips it has open
//!   ([`Transfer::asks_freely`]): other clips use the line meanwhile.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use bsp_i18n::text;
use bsp_media::{FileSource, MediaError};
use bsp_model::ids::ClipId;

use super::later::{Beside, label_beside};
use super::small::{Content, Place, Sent, Small, read_beside};
use super::stored::Stored;
use super::upload::{FileUpload, Uploading};
use super::{Transfer, TransferError, spawn};
use crate::beside::{INPUT, PICTURE, SIDECAR};
use crate::journal::{self, Journal};
use crate::source::{LAYOUT_EXTENSION, fetch_layout, layout_from, layout_to_store};
use crate::target::{ErrorClass, Problem, Recorded, TargetError, there};
use crate::verify::{FileStamp, Verdict};
use crate::{CloudCopy, Objects, TargetId};

/// How often a clip starts over because its name in a folder was taken meanwhile (our own).
const NAMES: u32 = 3;

/// A clip on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct ClipUpload<'a> {
    pub clip: ClipId,
    pub target: &'a TargetId,
    /// The video, or where it was before it left this PC; the picture, the input track and the sidecar lie
    /// beside it (module doc).
    pub video: &'a Path,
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
    /// Uploads a clip: its video, then its picture and its input track, then its sidecar (module doc).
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
        let before = Journal::load(clip.journal).map(|journal| journal.object);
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
            objects: Objects { version: uploaded.remote.version, ..Objects::default() },
            size: uploaded.file.size,
            file_modified: uploaded.file.modified,
            etag: uploaded.remote.etag.unwrap_or_default(),
            crc64nvme: uploaded.crc64nvme,
            uploaded: self.pace.clock.wall_now(),
            verified: uploaded.verdict == Verdict::Verified,
            left: Vec::new(),
        };
        if let Some(journal) = Journal::load(clip.journal) {
            (copy.beside, copy.sent) = (journal.beside, journal.sent);
            copy.objects.beside = journal.objects;
        }
        self.keeps_what_is_there(&mut copy)?;
        if before.as_ref() == Some(&copy.object) {
            self.clears_the_unheard(&copy)?;
        }
        let ended = self.beside(clip, &mut copy);
        if let Err(TransferError::Target(error)) = &ended
            && error.is(Problem::Taken)
        {
            forget(clip);
        }
        ended.map(|()| copy)
    }

    /// What an earlier try stored beside the video of `copy`, by its journal, is not stored again where it is
    /// still there; what is not is no part of the copy.
    fn keeps_what_is_there(&self, copy: &mut CloudCopy) -> Result<(), TransferError> {
        for extension in [LAYOUT_EXTENSION, PICTURE, INPUT, SIDECAR] {
            let Some(own) = copy.stored(extension) else { continue };
            let held = self.attempt_on_lane(&mut self.backoff(), text!("call.ask"), || {
                self.target.hold(&own)
            })?;
            if held.is_none() {
                copy.drops(extension);
            }
        }
        Ok(())
    }

    /// Deletes what an earlier try of this upload sent beside the video of `copy` and never heard of (module
    /// doc, An upload that goes on): that very object, under a name this upload alone has. One the target does
    /// not let go stays, and the upload goes on.
    fn clears_the_unheard(&self, copy: &CloudCopy) -> Result<(), TransferError> {
        if self.target.names_objects() || !self.target.is_once(&copy.object) {
            return Ok(());
        }
        for extension in [LAYOUT_EXTENSION, PICTURE, INPUT, SIDECAR] {
            let object = copy.sibling(extension).filter(|_| copy.stored(extension).is_none());
            let Some(object) = object else { continue };
            let look = || there(self.target, &object);
            let stat = match self.attempt_on_lane(&mut self.backoff(), text!("call.ask"), look) {
                // A key that may not list the bucket is told nothing of what is not there.
                Err(TransferError::Target(error)) if error.is(Problem::KeysRefused) => None,
                stat => stat?,
            };
            let Some(stat) = stat else { continue };
            let own = Recorded { object, stat };
            let delete = || self.target.retire(&own);
            match self.attempt_on_lane(&mut self.backoff(), text!("call.delete"), delete) {
                Err(TransferError::Target(error)) if error.class() != ErrorClass::Later => {
                    tracing::warn!("What an earlier try sent stays as {}: {error}", own.object);
                }
                gone => gone?,
            }
        }
        Ok(())
    }

    /// Sends what lies beside the video of `copy` and records it there, the sidecar last (module doc).
    fn beside(&self, clip: &ClipUpload<'_>, copy: &mut CloudCopy) -> Result<(), TransferError> {
        let goes = |extension: &str| match extension {
            LAYOUT_EXTENSION => clip.recording && copy.verified,
            // It tells other PCs that there is a copy to rely on.
            SIDECAR => copy.verified,
            _ => true,
        };
        let mut wanted = vec![LAYOUT_EXTENSION, PICTURE, INPUT, SIDECAR];
        wanted.retain(|extension| goes(extension) && copy.stored(extension).is_none());
        if let Some(from) = &self.stored
            && let Some(at) = wanted.iter().position(|own| *own == LAYOUT_EXTENSION)
        {
            wanted.remove(at);
            if let Some(layout) = self.layout_there(clip, copy, from)? {
                self.note(clip, copy, (LAYOUT_EXTENSION, layout));
            }
        }
        let of_the_video = |now: Option<FileStamp>| {
            now.map_or(self.stored.is_some(), |now| copy.matches_video(now.size, now.modified))
        };
        let files = read_beside(clip.clip, clip.video, of_the_video, &wanted)?;
        let (sidecar, others): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|(extension, _)| *extension == SIDECAR);
        // Module doc: each has its own call and a name nobody else gets.
        let is_apart = !self.target.names_objects() && self.target.is_once(&copy.object);
        let at_once = if is_apart && !self.asks_freely { others.len().max(1) } else { 1 };
        for files in others.chunks(at_once).chain([sidecar.as_slice()]) {
            self.together(clip, copy, files)?;
        }
        Ok(())
    }

    /// Sends `files` beside the video of `copy` at the same time, and records each there once it went. When one
    /// does not go the others still do; why it did not is what this ends with.
    fn together(
        &self,
        clip: &ClipUpload<'_>,
        copy: &mut CloudCopy,
        files: &[(&'static str, Content)],
    ) -> Result<(), TransferError> {
        let Some((own, others)) = files.split_first() else { return Ok(()) };
        let before = copy.clone();
        let (copy, ended) = (Mutex::new(copy), Mutex::new(Ok(())));
        let failed = |error: TransferError| {
            let mut ended = ended.lock().unwrap_or_else(PoisonError::into_inner);
            if ended.is_ok() {
                *ended = Err(error);
            }
        };
        let send = &|file: &(&'static str, Content)| match self.file_beside(clip, &before, file) {
            Ok(Some(sent)) => {
                let mut copy = copy.lock().unwrap_or_else(PoisonError::into_inner);
                self.note(clip, &mut copy, (file.0, sent));
            }
            Ok(None) => {}
            Err(error) => failed(error),
        };
        std::thread::scope(|scope| {
            for file in others {
                let sends = move || {
                    self.lanes.entered();
                    send(file);
                };
                spawn(scope, ("bsp-upload-beside", sends), &failed);
            }
            send(own);
        });
        ended.into_inner().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the file with `extension` beside the video of `copy`; `None` when there is none to send.
    fn file_beside(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
        (extension, content): &(&'static str, Content),
    ) -> Result<Option<Sent>, TransferError> {
        match content {
            Content::Open(video) if *extension == LAYOUT_EXTENSION => {
                self.layout_here(clip, copy, video)
            }
            _ if self.target.names_objects() => {
                let label = label_beside(clip.video, copy, extension)?;
                let place = Place::Label(&label);
                Small(&self.0).file((extension, content), place, clip.checksum).map(Some)
            }
            _ => Beside { transfer: &self.0, clip: clip.clip, checksum: clip.checksum }
                .send(copy, (extension, content)),
        }
    }

    /// Stores the layout object of a recording's verified `copy`, made from its `video` here.
    fn layout_here(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
        video: &File,
    ) -> Result<Option<Sent>, TransferError> {
        let video = video.try_clone().map_err(TransferError::file(text!("file.open")))?;
        let layout = FileSource::of(video, clip.video);
        let made = layout.and_then(|video| layout_to_store(&video, copy));
        self.upload_layout((clip, copy), made)
    }

    /// The same made from that of the copy the video came `from`; `None` when that one has none.
    fn layout_there(
        &self,
        clip: &ClipUpload<'_>,
        copy: &CloudCopy,
        from: &Stored<'_>,
    ) -> Result<Option<Sent>, TransferError> {
        let asked = self.attempt_on_lane(&mut self.backoff(), text!("call.read"), || {
            fetch_layout(from.at, from.copy)
        });
        let layout = match asked {
            Err(TransferError::Target(error)) => Err(TransferError::Source(error)),
            asked => asked,
        };
        let Some(layout) = layout? else { return Ok(None) };
        self.upload_layout((clip, copy), layout_from(layout, copy))
    }

    /// Stores the layout object `made` for `copy` (module doc). A video no layout can be made from goes
    /// without one; a failure of the target is the clip's, as for the picture and the sidecar.
    fn upload_layout(
        &self,
        (clip, copy): (&ClipUpload<'_>, &CloudCopy),
        made: Result<Vec<u8>, MediaError>,
    ) -> Result<Option<Sent>, TransferError> {
        let bytes = match made {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!("cloud: no layout object for clip {}: {error}", clip.clip);
                return Ok(None);
            }
        };
        let label = label_beside(clip.video, copy, LAYOUT_EXTENSION)?;
        let name = copy.sibling(LAYOUT_EXTENSION).filter(|_| !self.target.names_objects());
        let place = name.as_deref().map_or(Place::Label(&label), |name| Place::Name(name, None));
        Small(&self.0).bytes(bytes, place, clip.checksum).map(Some)
    }

    /// Records in `copy` what `went` up beside the video under `extension`, and in the clip's journal
    /// for the next try.
    fn note(&self, clip: &ClipUpload<'_>, copy: &mut CloudCopy, (extension, went): (&str, Sent)) {
        let Sent { own, mark } = went;
        if let Some(mark) = mark {
            copy.sent.insert(extension.to_owned(), mark);
        }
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
