//! That a clip is where it goes with every file it has ([`Whole`]; `super`, The rule): what the delete of X's
//! copy rests on, and what a copy that is done says.
//!
//! - **What belongs to a clip** is its video, its sidecar as it is here at this moment, and the picture and
//!   the input track that lie beside it here or that X records. The layout of a recording is made of the video
//!   and is no part of it.
//! - **Every one of them is asked for in Y**, held against what Y said of it when it was stored, and on a
//!   share read back from its disk (`bsp_cloud::target`, `Target::prove`). What this PC wrote down of an
//!   upload, in its journal or beside the clip, says where to look and never that it is there. The video
//!   comes first: on a share it may take a while, and the user may give the clip a title meanwhile.
//! - **What is missing beside the video, or is not what the clip has now, goes there once more**. When it is
//!   not there after that either, the clip stays at X and says why.
//! - **All of them are there at one time**: what counts is a round in which nothing was sent. After one that
//!   sent something every file is asked for again, for that may have taken minutes; only a video that is held
//!   as a file nobody can have taken away.
//! - **What was held is held** until X's copy is gone. Where nothing can be held, a delete that had to wait,
//!   or is asked for a second time, asks for every one of them first ([`Whole::is_there`]).

use std::sync::Arc;

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{BESIDE, INPUT, PICTURE, mark};
use bsp_cloud::pace::Progress;
use bsp_cloud::target::{Hold, Recorded, Target, TargetError};
use bsp_cloud::transfer::Transfer;
use bsp_i18n::{Kept, kept, text};
use bsp_model::ids::ClipId;
use bsp_store::library::clip_move::folder::Beside;
use bsp_store::library::{ClipEntry, HeldFile};

use super::super::ends::{End, Takes};
use super::leave::lost;
use super::unable::{Unable, unmarked};
use super::{To, Way};
use crate::beside::{Line, send_files};
use crate::library::own_copy;

/// What came of the look at where a clip goes.
pub(super) enum Found {
    /// All of it is there.
    Whole(Whole),
    /// The video is not, though it was; why.
    Lost(Kept),
}

/// The files of a clip where it goes, each looked at and held where it can be (module doc).
#[derive(Default)]
pub(super) struct Whole {
    /// Those in a storage place, and the way to it.
    stored: Vec<(Recorded, Hold)>,
    at: Option<Arc<dyn Target>>,
    /// Those in a folder beside the video.
    _in_folder: Beside,
}

impl Whole {
    /// Whether all of them are still there.
    pub(super) fn is_there(&self) -> Result<bool, TargetError> {
        let Some(at) = &self.at else { return Ok(true) };
        for (own, hold) in &self.stored {
            if !hold.is_of_a_file() && at.hold(own)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "that a clip is whole where it goes")]
impl Way {
    /// Whether the clip of `entry` is where it goes with every file it has and every one that `x`, X's copy,
    /// records (module doc). `video` is the one in the folder it goes to.
    pub(super) fn finds(
        &self,
        entry: &ClipEntry,
        video: Option<&HeldFile>,
        x: Option<&CloudCopy>,
    ) -> Result<Found, Unable> {
        let whole = match &self.to {
            To::Place(end) => {
                let Some(whole) = self.finds_in_y(end.as_ref(), entry.id, x)? else {
                    return lost(self.index.library(), end.as_ref(), entry).map(Found::Lost);
                };
                whole
            }
            To::ThisPc => {
                self.has_here(&self.now(entry.id)?, x)?;
                Whole::default()
            }
            To::Folder(folder) => {
                let entry = self.now(entry.id)?;
                self.has_here(&entry, x)?;
                let is_on = |_gone: u64| self.is_on();
                let files = self.completes(folder, &entry, video, &is_on)?;
                Whole { _in_folder: files, ..Whole::default() }
            }
        };
        Ok(Found::Whole(whole))
    }

    /// The same in the place of `end`; `None` when the video is not there.
    fn finds_in_y(
        &self,
        end: &dyn End,
        clip: ClipId,
        x: Option<&CloudCopy>,
    ) -> Result<Option<Whole>, Unable> {
        let takes = self.takes(end)?;
        let at = takes.target.as_ref();
        let (mut held, mut is_sent) = (None, false);
        loop {
            let video = match held.take() {
                Some(video) => video,
                None => match self.proves(at, self.now_in(end, clip)?.1.video())? {
                    Some(video) => video,
                    None => return Ok(None),
                },
            };
            // As its files are now: the video may have taken a while.
            let (entry, own) = self.now_in(end, clip)?;
            let (mut stored, mut lacks) = (Vec::new(), Vec::new());
            for extension in BESIDE {
                let here = mark(&entry, extension);
                if here.is_none() && !records(x, &entry, extension) {
                    continue;
                }
                let is_of_now =
                    here.is_none_or(|own_mark| own.sent.get(extension) == Some(&own_mark));
                let file = own.stored(extension).filter(|_| is_of_now);
                match file.map(|file| self.proves(at, file)).transpose()?.flatten() {
                    Some(held) => stored.push(held),
                    None if here.is_some() => lacks.push(extension),
                    None => return Err(self.does_not_come(extension)),
                }
            }
            if lacks.is_empty() {
                stored.push(video);
                return Ok(Some(Whole { stored, at: Some(takes.target), ..Whole::default() }));
            }
            if std::mem::replace(&mut is_sent, true) {
                return Err(Unable::Clip(kept!("carry.not_whole", name = end.name())));
            }
            // Nothing of what goes is held any more.
            drop(stored);
            held = Some(video).filter(|(_, hold)| hold.is_of_a_file());
            tracing::info!("Of clip {clip} {lacks:?} go to {} once more.", end.addon());
            self.sends(end, &takes, (&entry, &own), &lacks)?;
        }
    }

    /// The file `own` in Y, there at this moment as it was stored; `None` when it is not.
    fn proves(&self, at: &dyn Target, own: Recorded) -> Result<Option<(Recorded, Hold)>, Unable> {
        // A file that is read back takes the line as any other does.
        let is_read = at.reads_to_prove();
        let lane = is_read.then(|| self.lanes.take(&self.stop, false).ok_or(Unable::Stopped));
        let _lane = lane.transpose()?;
        let hold = self.ask(|| at.prove(&own))?;
        Ok(hold.map(|hold| (own, hold)))
    }

    /// Sends the `files` of the clip of `entry` beside the video of `own`, its copy in the place of `end`.
    fn sends(
        &self,
        end: &dyn End,
        takes: &Takes,
        (entry, own): (&ClipEntry, &CloudCopy),
        files: &[&'static str],
    ) -> Result<(), Unable> {
        let addon = end.addon();
        let named = own_copy(entry, &addon, own).map_err(|error| unmarked(&error))?;
        let Some((was, copy)) = named else { return Ok(()) };
        let (pace, progress) = (self.pace(), Progress::new());
        let mut transfer = Transfer::new(takes.target.as_ref(), &pace, &progress)
            .sharing(Arc::clone(&self.lanes), false)
            .asking_freely();
        transfer.part_size = self.part_size;
        let stays_in_use = end.stays_in_use();
        let line = Line {
            library: self.index.library(),
            addon: &addon,
            transfer: &transfer,
            checksum: takes.checksum,
            stays_in_use: stays_in_use.as_ref(),
        };
        Ok(send_files(&line, entry, (&was, &copy), files)?)
    }

    /// Whether this PC has every file beside the video that `x` records.
    fn has_here(&self, entry: &ClipEntry, x: Option<&CloudCopy>) -> Result<(), Unable> {
        let is_missing = |own: &&str| records(x, entry, own) && mark(entry, own).is_none();
        let missing = [PICTURE, INPUT].into_iter().find(is_missing);
        missing.map_or(Ok(()), |own| Err(self.does_not_come(own)))
    }

    /// Why the clip stays at X: that has a file of it which nobody else has.
    pub(super) fn does_not_come(&self, extension: &str) -> Unable {
        let name = self.from.name();
        Unable::Stays(match extension {
            INPUT => kept!("carry.no_input", name),
            _ => kept!("carry.no_picture", name),
        })
    }

    /// The clip as its files are now.
    pub(super) fn now(&self, clip: ClipId) -> Result<ClipEntry, Unable> {
        self.index.entry(clip).ok_or_else(|| Unable::Again(text!("carry.went").into()))
    }

    /// The same with its copy in the place of `end`.
    fn now_in(&self, end: &dyn End, clip: ClipId) -> Result<(ClipEntry, CloudCopy), Unable> {
        let entry = self.now(clip)?;
        let own = end.copy_of(&entry).map_err(Unable::Move)?;
        own.map(|own| (entry, own)).ok_or_else(|| self.nowhere())
    }
}

/// Whether X's copy `x` records a file with this `extension` beside its video, and the clip of `entry` still
/// has one.
fn records(x: Option<&CloudCopy>, entry: &ClipEntry, extension: &str) -> bool {
    let is_removed = extension == INPUT && entry.sidecar.input_removed;
    !is_removed && x.is_some_and(|x| x.stored(extension).is_some())
}

#[cfg(test)]
mod tests {
    use bsp_cloud::target::fake::FakeTarget;

    use super::*;

    /// A delete that is asked for a second time asks for every file of the clip first, not for its video alone.
    #[test]
    fn a_file_that_goes_while_the_delete_waits_is_missed() {
        for gone in 0..3 {
            let place = Arc::new(FakeTarget::new());
            let put = |own: &str| (place.put_object(own, own.as_bytes()), Hold::default());
            let stored = ["a.mp4", "a.jpg", "a.json"].map(put).into();
            let whole = Whole { stored, at: Some(Arc::clone(&place) as _), ..Whole::default() };
            assert!(whole.is_there().unwrap());
            place.delete(&whole.stored[gone].0).unwrap();
            assert!(!whole.is_there().unwrap(), "{gone}");
        }
    }
}
