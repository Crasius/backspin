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
//! - **It is the new one's:** the old files go for good.
//!
//! **Nothing goes that is not what was noted.** Between the death of the program and this somebody may
//! have written into a file, taken one away or put another one there: a sync program, a backup that was
//! brought back, the user. Then nobody can tell which of the two videos is the good one, and the
//! clip keeps what is in its place. The old video becomes a clip of its own beside it, with its input
//! track and the sidecar as it was ([`Swap::set_free`]).
//!
//! Each step leaves something the next look goes on from, so a program may die here too.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::QpcClock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{HeldFile, NotProven, Noted, held, name_of, read_own, stem_of};
use crate::at_path;
use crate::library::input::input_path;
use crate::library::lock;
use crate::library::ops::{self, ClipName, file_name};

/// The fields of a sidecar that a change gives another value: as they were and as they become.
pub(in crate::library) type Change = BTreeMap<String, [Value; 2]>;

/// One place, and the two files that have it one after the other.
#[derive(Debug, Serialize, Deserialize)]
pub(in crate::library) struct Swapped {
    /// The old one, and the hidden name it waits under.
    was: Option<(String, Noted)>,
    /// The new one, and the hidden name it comes from.
    becomes: Option<(String, Noted)>,
}

/// A [`Swapped`] on the disk, as a program that died left it. Its files are held, so what is found out
/// of them is so until this is through.
struct Found<'s> {
    place: PathBuf,
    of: &'s Swapped,
    /// The old file, where it waits.
    old: Option<HeldFile>,
    /// The new one, which has its place not yet or not any more.
    new: Option<HeldFile>,
    /// The file that has the place now.
    now: Option<(HeldFile, Noted)>,
}

impl Swapped {
    /// Of the old file, which will wait at the first path, and the new one, which is at the second.
    /// Both paths are in the clip's folder.
    pub fn new(was: Option<(&Path, Noted)>, becomes: Option<(&Path, Noted)>) -> io::Result<Self> {
        let noted = |own: Option<(&Path, Noted)>| {
            own.map(|(path, own)| Ok::<_, io::Error>((name_of(path)?, own))).transpose()
        };
        Ok(Self { was: noted(was)?, becomes: noted(becomes)? })
    }

    fn find(&self, place: PathBuf) -> io::Result<Found<'_>> {
        let hidden = |own: &Option<(String, Noted)>| {
            own.as_ref().map_or(Ok(None), |(name, _)| held(&place.with_file_name(name)))
        };
        let (old, new) = (hidden(&self.was)?, hidden(&self.becomes)?);
        let now = held(&place)?.map(|own| Noted::of(own.file()).map(|is| (own, is))).transpose()?;
        Ok(Found { of: self, old, new, now, place })
    }
}

impl Found<'_> {
    /// The file `noted` has the place.
    fn is_in_place(&self, noted: &Noted) -> bool {
        self.now.as_ref().is_some_and(|(_, now)| now == noted)
    }

    /// The new file has the place, as it was noted. Where none was to come, that is always so.
    fn is_new(&self) -> bool {
        self.of.becomes.as_ref().is_none_or(|(_, own)| self.is_in_place(own))
    }

    /// The old file is all of the place there is, or the new one has it as it was noted.
    fn can_go_back(&self) -> bool {
        self.old.is_none() || self.now.is_none() || (self.of.becomes.is_some() && self.is_new())
    }

    /// The old file may go: the new one has the place, and nobody touched either since they were noted.
    fn can_finish(&self) -> bool {
        let (Some(old), Some((_, own))) = (&self.old, &self.of.was) else { return true };
        self.is_new() && Noted::of(old.file()).is_ok_and(|now| now == *own)
    }

    /// The old file is still there, under its hidden name or in its place.
    fn has_old(&self) -> bool {
        self.old.is_some() || self.of.was.as_ref().is_some_and(|(_, own)| self.is_in_place(own))
    }

    /// The old file has the place again, and the new one is gone.
    fn go_back(mut self) -> io::Result<()> {
        if let Some(mut old) = self.old {
            if let (Some((mut new, _)), Some((from, _))) = (self.now, &self.of.becomes) {
                // For its own name: while somebody reads it, some drives keep the one of a file that goes.
                let from = self.place.with_file_name(from);
                new.rename(&from).map_err(|error| at_path(error, &self.place))?;
                self.new = Some(new);
            }
            old.rename(&self.place).map_err(|error| at_path(error, &self.place))?;
        } else if self.now.is_none()
            && let Some(new) = &mut self.new
        {
            // Somebody took the old one away: this is the last there is.
            return new.rename(&self.place).map_err(|error| at_path(error, &self.place));
        }
        self.new.map_or(Ok(()), HeldFile::delete)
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

    /// Ends it for the clip `clip` in the folder `dir` (module doc); an error when that cannot be done
    /// now. The caller holds the clip's lock.
    pub fn end(&self, clip: ClipId, dir: &Path) -> io::Result<()> {
        let place = dir.join(format!("{}.mp4", self.of));
        let sidecar = match read_own(clip, &place) {
            Ok(sidecar) => Some(sidecar),
            Err(NotProven::CannotTell(error)) => return Err(error),
            Err(_) => None,
        };
        let track = self.track.as_ref().map(|own| own.find(input_path(&place))).transpose()?;
        let video = self.video.find(place)?;
        let waits = std::iter::once(&video).chain(&track).any(|own| own.old.is_some());
        let Some(sidecar) = sidecar else {
            // It was deleted or taken elsewhere since. An old file that is left has no clip.
            return if waits {
                Err(io::Error::other("nobody can tell where its sidecar is"))
            } else {
                delete([video.new, track.and_then(|own| own.new)])
            };
        };
        let is_through = self.is_through(&sidecar, &video)?;
        let can_go_back = video.can_go_back() && track.as_ref().is_none_or(Found::can_go_back);
        let can_finish = video.can_finish() && track.as_ref().is_none_or(Found::can_finish);
        if !waits || is_through == Some(false) && can_go_back {
            // The video first: without it the clip is none.
            video.go_back()?;
            track.map_or(Ok(()), Found::go_back)
        } else if is_through == Some(true) && can_finish {
            delete([video.old, track.and_then(|own| own.old)])
        } else {
            self.set_free((clip, sidecar), video, track)
        }
    }

    /// Whether `sidecar` is the new video's; `None` when it is neither one's.
    fn is_through(&self, sidecar: &Sidecar, video: &Found<'_>) -> io::Result<Option<bool>> {
        if self.change.is_empty() {
            return Ok(Some(!video.has_old()));
        }
        let now = lock::words(sidecar)?;
        let says = |key: &String| now.get(key).cloned().unwrap_or_default();
        let has_old = self.change.iter().any(|(key, [was, _])| says(key) == *was);
        let has_new = self.change.iter().any(|(key, [_, becomes])| says(key) == *becomes);
        Ok((has_old != has_new).then_some(has_new))
    }

    /// The old files become a clip of their own, beside the one that has `sidecar` (module doc).
    fn set_free(
        &self,
        (clip, sidecar): (ClipId, Sidecar),
        video: Found<'_>,
        track: Option<Found<'_>>,
    ) -> io::Result<()> {
        let place = video.place;
        let (track, new_track) = track.map_or((None, None), |own| (own.old, own.new));
        let was = self.sidecar_before(clip, &sidecar)?;
        let name = ClipName::take(place.parent().unwrap_or(&place), &self.of)?;
        let free = name.video();
        let is_clip = video.old.is_some();
        let mut moved: Vec<(HeldFile, PathBuf)> = Vec::new();
        let publishes = || {
            for (old, to) in [(track, input_path(free)), (video.old, free.to_owned())] {
                let Some(mut old) = old else { continue };
                let aside = old.path().to_owned();
                old.rename(&to).map_err(|error| at_path(error, &to))?;
                moved.push((old, aside));
            }
            if is_clip { ops::publish(&was, free).map(drop) } else { Ok(()) }
        };
        if let Err(error) = publishes() {
            // They wait where they were for the next look.
            for (mut old, aside) in moved {
                if let Err(error) = old.rename(&aside) {
                    tracing::error!("{} has no clip: {error}", old.path().display());
                }
            }
            return Err(error);
        }
        tracing::warn!(
            "Nobody can tell whether {} is whole. What it was before is {}.",
            file_name(&place),
            file_name(free)
        );
        delete([video.new, new_track])
    }

    /// The sidecar of the clip before the swap, for a clip of its own.
    fn sidecar_before(&self, clip: ClipId, now: &Sidecar) -> io::Result<Sidecar> {
        let mut words = lock::words(now)?;
        for (key, [was, _]) in &self.change {
            match was {
                Value::Null => words.remove(key),
                was => words.insert(key.clone(), was.clone()),
            };
        }
        let mut own: Sidecar = serde_json::from_value(Value::Object(words))?;
        (own.id, own.source_clip) = (ClipId::new(&QpcClock), Some(clip));
        // They are the other one's.
        own.copies.clear();
        Ok(own)
    }
}

fn delete(files: [Option<HeldFile>; 2]) -> io::Result<()> {
    files.into_iter().flatten().try_for_each(HeldFile::delete)
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
