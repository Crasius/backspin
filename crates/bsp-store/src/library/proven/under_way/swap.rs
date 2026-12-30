//! The files of a clip while others take their places ([`crate::library::replace`]), as they are
//! written down, and how the swap of a program that died is ended.
//!
//! **The sidecar says at which of its two ends.** It is written after the new files have their
//! places and before the old ones go, in one step, so with it the clip is the new one. What tells the
//! two sidecars apart are the fields that the swap gives another value ([`Change`]), and not the file,
//! for an add-on or the user may have changed something else of the clip since. When the swap changes
//! no field, the old video goes only when it had begun to.
//!
//! - **It is the old one's:** the new files leave the places, the old ones come back, then the new ones
//!   go for good.
//! - **It is the new one's:** the old files go for good, but only while the new video is in its place.
//!
//! Each step leaves something the next look goes on from, so a program may die here too.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{FileIdentity, HeldFile, NotProven, held_as, name_of, read_own, stem_of};
use crate::at_path;
use crate::library::input::input_path;
use crate::library::lock;

/// The fields of a sidecar that a change gives another value: as they were and as they become.
pub(in crate::library) type Change = BTreeMap<String, [Value; 2]>;

/// One place, and the two files that have it one after the other.
#[derive(Debug, Serialize, Deserialize)]
pub(in crate::library) struct Swapped {
    /// The old one, and the hidden name it waits under.
    was: Option<(String, FileIdentity)>,
    /// The new one, and the hidden name it comes from.
    becomes: Option<(String, FileIdentity)>,
}

impl Swapped {
    /// Of the old file, which will wait at the first path, and the new one, which is at the second.
    /// Both paths are in the clip's folder.
    pub fn new(
        was: Option<(&Path, FileIdentity)>,
        becomes: Option<(&Path, FileIdentity)>,
    ) -> io::Result<Self> {
        let noted = |own: Option<(&Path, FileIdentity)>| {
            own.map(|(path, own)| Ok::<_, io::Error>((name_of(path)?, own))).transpose()
        };
        Ok(Self { was: noted(was)?, becomes: noted(becomes)? })
    }

    /// The old file has `place` again, in the folder `dir`, and the new one is gone.
    fn go_back(&self, dir: &Path, place: &Path) -> io::Result<()> {
        let mut old = held_at(dir, self.was.as_ref())?;
        let is_nowhere = |own: &(_, FileIdentity)| FileIdentity::at(place).ok() != Some(own.1);
        if old.is_none() && self.was.as_ref().is_some_and(is_nowhere) {
            // What is there now is all the clip has.
            return Ok(());
        }
        let mut new = held_at(dir, self.becomes.as_ref())?;
        if let Some((from, own)) = &self.becomes
            && FileIdentity::at(place).is_ok_and(|now| now.is_replacing(*own))
            && let Some(mut own) = held_as(place, *own)?
        {
            // For its own name: while somebody reads it, some drives keep the one of a file that goes.
            own.rename(&dir.join(from)).map_err(|error| at_path(error, place))?;
            new = Some(own);
        }
        if let Some(old) = &mut old {
            old.rename(place).map_err(|error| at_path(error, place))?;
        }
        new.map_or(Ok(()), HeldFile::delete)
    }
}

/// A clip's files on their way out and in.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Swap {
    /// The clip's stem.
    of: String,
    video: Swapped,
    /// `None` where the input track stays.
    track: Option<Swapped>,
    change: Change,
}

impl Swap {
    pub fn new(
        video: &Path,
        files: (Swapped, Option<Swapped>),
        change: Change,
    ) -> io::Result<Self> {
        Ok(Self { of: stem_of(video)?, video: files.0, track: files.1, change })
    }

    /// Ends it for the clip `clip` in the folder `dir` (module doc); an error when that cannot be told
    /// or done now. The caller holds the clip's lock.
    pub fn end(&self, clip: ClipId, dir: &Path) -> io::Result<()> {
        let video = dir.join(format!("{}.mp4", self.of));
        let sidecar = match read_own(clip, &video) {
            Ok(sidecar) => sidecar,
            Err(NotProven::CannotTell(error)) => return Err(error),
            // It was deleted or taken elsewhere since. An old file that is left has no clip.
            Err(_) if self.waits(dir) => return Err(unknown("where its sidecar is")),
            Err(_) => {
                let news = self.files().map(|own| held_at(dir, own.becomes.as_ref()));
                return news.filter_map(Result::transpose).try_for_each(|own| own?.delete());
            }
        };
        if self.is_through(&sidecar, (dir, &video))? {
            self.finish(dir, &video)
        } else {
            // The video first: without it the clip is none.
            self.video.go_back(dir, &video)?;
            let track = self.track.as_ref();
            track.map_or(Ok(()), |own| own.go_back(dir, &input_path(&video)))
        }
    }

    /// Whether `sidecar` is the new video's.
    fn is_through(&self, sidecar: &Sidecar, (dir, video): (&Path, &Path)) -> io::Result<bool> {
        if self.change.is_empty() {
            let is_old = |at: &Path, own: &FileIdentity| FileIdentity::at(at).ok() == Some(*own);
            let was = self.video.was.as_ref();
            return Ok(!was
                .is_some_and(|(aside, own)| is_old(&dir.join(aside), own) || is_old(video, own)));
        }
        let now = lock::words(sidecar)?;
        let says = |key: &String| now.get(key).cloned().unwrap_or_default();
        let has_old = self.change.iter().any(|(key, [was, _])| says(key) == *was);
        let has_new = self.change.iter().any(|(key, [_, becomes])| says(key) == *becomes);
        if has_old == has_new { Err(unknown("whose sidecar it is")) } else { Ok(has_new) }
    }

    /// The old files go for good.
    fn finish(&self, dir: &Path, video: &Path) -> io::Result<()> {
        if let Some(old) = held_at(dir, self.video.was.as_ref())? {
            let has_place = |(_, own): &(String, FileIdentity)| {
                FileIdentity::at(video).is_ok_and(|now| now.is_replacing(*own))
            };
            if !self.video.becomes.as_ref().is_some_and(has_place) {
                return Err(unknown("where its new video is"));
            }
            old.delete()?;
        }
        let track = self.track.as_ref().and_then(|own| own.was.as_ref());
        held_at(dir, track)?.map_or(Ok(()), HeldFile::delete)
    }

    /// Whether an old file is still under its hidden name.
    fn waits(&self, dir: &Path) -> bool {
        self.files()
            .filter_map(|own| own.was.as_ref())
            .any(|(aside, own)| FileIdentity::at(&dir.join(aside)).is_ok_and(|now| now == *own))
    }

    fn files(&self) -> impl Iterator<Item = &Swapped> {
        [Some(&self.video), self.track.as_ref()].into_iter().flatten()
    }
}

/// The file `own` under its hidden name in `dir`, held; `None` when it is not there.
fn held_at(dir: &Path, own: Option<&(String, FileIdentity)>) -> io::Result<Option<HeldFile>> {
    own.map_or(Ok(None), |(name, own)| held_as(&dir.join(name), *own))
}

fn unknown(what: &str) -> io::Error {
    io::Error::other(format!("nobody can tell {what}"))
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
