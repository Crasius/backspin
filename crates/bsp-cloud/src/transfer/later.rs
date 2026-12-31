//! What changed beside a video that is up already goes after it ([`Transfer::upload_beside`]), never
//! the video.
//!
//! - **Where names are keys** a file keeps the name of the video's object, whatever the clip is
//!   called here by now and whatever folder of the target new clips go to: it takes the place of
//!   the one before. Where others may have the name, it takes the place of no other one (`Beside::send`).
//! - **Beside a video an earlier build sent to a bucket** a file that is missing there goes only when the
//!   video is proven to be this clip's, and only where the service makes an object where nothing is and
//!   nowhere else (`crate::target::Over::Nothing`). Else it stays here and nobody asks again: two PCs may have
//!   sent different clips under that name, and the track of one beside the video of the other would
//!   come back with it. What such a copy lacks then is the input track, which 0.7.3 never sent.
//! - **Where the target names objects** the file becomes an object of its own under a label that
//!   names its video (`crate::beside`, Labels). The one before stays until the caller has recorded
//!   the new copy and deletes it.
//!
//! The sidecar goes last here too, and not after a failure: what it says is then only said later.
//!
//! A job that is cut between a file's arrival and its answer sends the file again without a look, which every
//! changed file would pay for: where a bucket keeps versions, that one stays behind the new one until the user
//! deletes the clip there. An upload that goes on does look (`super::clip`).
//!
//! # Somebody else's file under the name
//! It stays, and stops no other file of the clip. The caller hears of it once: the copy notes what
//! there is of the file here as if it went ([`CloudCopy::sent`]), so it is tried again only when the
//! file here changes. What a target refuses to say of it is a matter of this clip alone
//! ([`TargetError::of_one_clip`]).

use std::path::Path;

use bsp_i18n::text;
use bsp_model::ids::ClipId;

use super::clip::object_name;
use super::small::{Content, Place, Sent, Small, read_beside};
use super::{Transfer, TransferError};
use crate::CloudCopy;
use crate::beside::{SIDECAR, digest_of, label};
use crate::target::names::LARGEST_SIDECAR;
use crate::target::{Over, Problem, Recorded, RemoteStat, TargetError, Whose, read_named, whose};
use crate::verify::FileStamp;

/// The changed files of a clip whose video is on a target (module doc).
#[derive(Clone, Copy, Debug)]
pub struct BesideUpload<'a> {
    pub clip: ClipId,
    pub copy: &'a CloudCopy,
    /// Where the clip's video is or was; the files lie beside it.
    pub video: &'a Path,
    /// The files by their extension, in the order they go (`crate::beside::behind`).
    pub files: &'a [&'static str],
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
    // While its video is here the copy has to be of that one: a cut takes its own files along.
    let is_of_copy = |now: Option<FileStamp>| {
        now.is_none_or(|now| upload.copy.matches_video(now.size, now.modified))
    };
    // What went since the look is not among them: what the target has of it stays.
    let files = match read_beside(upload.clip, upload.video, is_of_copy, upload.files) {
        Ok(files) => files,
        Err(error) => return (copy, Err(error)),
    };
    for (extension, content) in &files {
        let mark = content.mark(extension);
        let sent = if is_label {
            labelled(transfer, upload, (extension, content)).map(Some)
        } else {
            Beside { transfer, clip: upload.clip, checksum: upload.checksum }
                .send(&copy, (extension, content))
        };
        match sent {
            Ok(None) => {
                tracing::info!("The {extension} of clip {} stays here alone.", upload.clip);
                copy.sent.extend(mark.map(|mark| ((*extension).to_owned(), mark)));
            }
            Ok(Some(sent)) => {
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
    file: (&str, &Content),
) -> Result<Sent, TransferError> {
    let label = label_beside(upload.video, upload.copy, file.0)?;
    Small(transfer).file(file, Place::Label(&label), upload.checksum)
}

/// The label of the file with `extension` beside the object of `copy`, whose clip's video is or was at
/// `video` (`crate::beside`, Labels).
pub(super) fn label_beside(
    video: &Path,
    copy: &CloudCopy,
    extension: &str,
) -> Result<String, TransferError> {
    Ok(label(&object_name(&video.with_extension(""))?, &copy.object, extension))
}

/// Sends a file beside a clip's video where names are keys (module doc).
pub(super) struct Beside<'t, 'a> {
    pub(super) transfer: &'t Transfer<'a>,
    pub(super) clip: ClipId,
    pub(super) checksum: bool,
}

impl Beside<'_, '_> {
    /// Sends `content`, the file with `extension`, under the name of the video of `copy`. When that was given
    /// once, whatever lies there is the copy's. Else the file goes in the place of the one the copy records or
    /// where nothing is, beside an old video only as far as the module doc says: `None` when it does not go.
    /// Another file there is not the clip's, and stays ([`Problem::Taken`]). Only a sidecar says itself whose
    /// it is ([`whose`]).
    pub(super) fn send(
        &self,
        copy: &CloudCopy,
        (extension, content): (&str, &Content),
    ) -> Result<Option<Sent>, TransferError> {
        let name = copy.sibling(extension).ok_or_else(|| {
            let why = text!("transfer.no_object_name");
            TransferError::Target(TargetError::new(Problem::Rejected, why))
        })?;
        let put = |over: Option<Over>| {
            let place = Place::Name(&name, over.as_ref());
            Small(self.transfer).file((extension, content), place, self.checksum).map(Some)
        };
        let target = self.transfer.target;
        if target.is_once(&copy.object) {
            return put(None);
        }
        let video = copy.video();
        let whose_is_it = || self.asks(|| whose(target, self.clip, (copy, Some(&video))));
        let taken = || Err(TargetError::taken(text!("call.file")).into());
        let put_new = || {
            if target.may_go_on(&copy.object) {
                return put(None);
            }
            match whose_is_it()? {
                Whose::Nobodys => Ok(None),
                // Whose it is is asked below.
                _ if extension == SIDECAR => taken(),
                Whose::Others => Ok(None),
                Whose::Clips(_) => match put(Some(Over::Nothing)) {
                    Err(TransferError::Target(error)) if error.is(Problem::Unsupported) => Ok(None),
                    sent => sent,
                },
            }
        };
        let own = copy.stored(extension).map(|own| Over::One(own.stat));
        let is_recorded = own.is_some();
        let sent = match own.map_or_else(put_new, |own| put(Some(own))) {
            Err(TransferError::Target(error)) if is_recorded && error.is(Problem::Missing) => {
                put_new()
            }
            sent => sent,
        };
        match sent {
            Err(TransferError::Target(error))
                if extension == SIDECAR && error.is(Problem::Taken) => {}
            sent => return sent,
        }
        if !is_recorded && let Some(there) = self.says_the_same(&name, content)? {
            return Ok(Some(there));
        }
        match whose_is_it()? {
            Whose::Nobodys => put_new(),
            Whose::Clips(stat) => put(Some(Over::One(stat))),
            Whose::Others => taken(),
        }
    }

    /// What `look` finds at the target (module doc, Somebody else's file under the name).
    fn asks<T>(&self, look: impl Fn() -> Result<T, TargetError>) -> Result<T, TransferError> {
        let look = || look().map_err(TargetError::of_one_clip);
        self.transfer.attempt_on_lane(&mut self.transfer.backoff(), text!("call.ask"), look)
    }

    /// The sidecar `name` at the target when it says what `content` does: nothing has to go. An
    /// earlier build recorded none of its sidecars, and whose each of them is takes a look at its video,
    /// which on a share is read whole.
    fn says_the_same(&self, name: &str, content: &Content) -> Result<Option<Sent>, TransferError> {
        let mark = content.mark(SIDECAR);
        let there = self.asks(|| read_named(self.transfer.target, name, LARGEST_SIDECAR))?;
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
