//! The files of a clip while others take their places ([`crate::library::replace`]), as they are
//! written down, and what becomes of a swap whose program died.
//!
//! **Nothing is deleted here.** Between the death of the program and this look a sync program, a backup
//! or the user may have written into a file, taken one away or put another one there, and no length and
//! no time says for sure that they did not. So a file is only moved: into the clip's place, or to a
//! name of its own.
//!
//! - **The clip gets the version its sidecar is of**, the one from before the swap ([`Version`]) or the
//!   one from after it. The sidecar is written once the new files have their places. Both are
//!   exchanged only when they are what was noted; else what is in the place stays there.
//! - **The other one becomes a clip beside it** ([`Found::becomes_a_clip`]), with its input track. It
//!   says itself why it is there (`Sidecar::interrupted`), and neither the storage limits nor an
//!   automatic upload take it before the user did something with it (`Sidecar::brought_back`). They
//!   delete the one they do not want.
//!
//! **A program may die here too.** Each step leaves something the next look goes on from: which files
//! wait is what their hidden names say. The new clip's sidecar is the first of its files and has the id
//! that the note keeps for it, so it is found again, and its video comes last.
//!
//! Another PC may write a sidecar that it read before the swap. The clip is then the old version again,
//! and the cut a clip of its own.

use std::io;
use std::mem;
use std::path::{Path, PathBuf};

use bsp_model::clip::{Interrupted, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::QpcClock;
use serde::{Deserialize, Serialize};

use super::{HeldFile, NotProven, Noted, Stuck, held, name_of, owner, read_own, stem_of, video_in};
#[cfg(test)]
use crate::library::catalogue::seams;
use crate::library::input::input_path;
use crate::library::lock;
use crate::library::ops::{ClipName, file_name};
use crate::{at_path, atomic};

/// A file as it was noted, and the hidden name it has while the other version is in the place.
type Hidden = (String, Noted);

/// A clip as it is on one side of a swap.
#[derive(Debug, Serialize, Deserialize)]
pub(in crate::library) struct Version {
    /// The clip it becomes when the other version stays.
    own: ClipId,
    sidecar: Sidecar,
    video: Hidden,
    /// `None` when it has none, and when the track stays for both.
    track: Option<Hidden>,
}

impl Version {
    /// The one with `sidecar` and these files, each with the path in the clip's folder it has while it
    /// is not in the place.
    pub fn new(
        sidecar: Sidecar,
        video: (&Path, Noted),
        track: Option<(&Path, Noted)>,
    ) -> io::Result<Self> {
        let hidden = |(path, own): (&Path, Noted)| Ok::<_, io::Error>((name_of(path)?, own));
        let track = track.map(hidden).transpose()?;
        Ok(Self { own: ClipId::new(&QpcClock), sidecar, video: hidden(video)?, track })
    }

    /// Its files that wait in `folder`, held.
    fn find(&self, folder: &Path, side: Interrupted) -> io::Result<Found<'_>> {
        let waits = |own: &Hidden| held(&folder.join(&own.0));
        let track = self.track.as_ref().map_or(Ok(None), waits)?;
        Ok(Found { of: self, side, video: waits(&self.video)?, track })
    }
}

/// A clip's files on their way out and in.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Swap {
    /// The clip's stem.
    of: String,
    old: Version,
    new: Version,
}

/// What waits of a version under its hidden names.
struct Found<'s> {
    of: &'s Version,
    side: Interrupted,
    video: Option<HeldFile>,
    track: Option<HeldFile>,
}

impl Swap {
    pub fn new(video: &Path, old: Version, new: Version) -> io::Result<Self> {
        Ok(Self { of: stem_of(video)?, old, new })
    }

    /// Where the clip's video is, or would be, in `folder`.
    pub fn place(&self, folder: &Path) -> PathBuf {
        video_in(folder, &self.of)
    }

    /// Ends it for the clip `clip` in `folder` (module doc). The caller holds the clip's lock.
    pub fn end(&self, clip: ClipId, folder: &Path) -> Result<(), Stuck> {
        let place = self.place(folder);
        let sidecar = match read_own(clip, &place) {
            Ok(sidecar) => Some(sidecar),
            Err(NotProven::CannotTell(error)) => return Err(error.into()),
            // It was deleted or taken elsewhere since.
            Err(_) => None,
        };
        let is_new = sidecar.as_ref().map(|own| self.is_new(own)).transpose()?.flatten();
        let mut here = self.old.find(folder, Interrupted::Before)?;
        let mut other = self.new.find(folder, Interrupted::After)?;
        if is_new == Some(true) {
            mem::swap(&mut here, &mut other);
        }
        if is_new.is_some() {
            let mut video = held(&place)?;
            if other.video.is_none()
                && is_as_noted(video.as_ref(), &other.of.video)
                && is_as_noted(here.video.as_ref(), &here.of.video)
            {
                other.video = aside(video.take(), &other.of.video)?;
            }
            if video.is_none() {
                takes(here.video.take(), &place)?;
            }
        }
        // The one that does not wait has the place, also when somebody wrote into it since.
        if here.video.is_some() && other.video.is_none() {
            mem::swap(&mut here, &mut other);
        }
        if here.video.is_none() {
            let place = input_path(&place);
            let mut track = held(&place)?;
            if let Some(own) = &other.of.track
                && (other.video.is_some() && other.track.is_none())
                && is_as_noted(track.as_ref(), own)
            {
                other.track = aside(track.take(), own)?;
            }
            if track.is_none() {
                takes(here.track.take(), &place)?;
            }
        }
        for own in [&mut here, &mut other] {
            own.becomes_a_clip(clip, &place)?;
        }
        if here.track.is_some() || other.track.is_some() {
            return Err(Stuck::ForGood("an input track has no video any more"));
        }
        Ok(())
    }

    /// Whether `sidecar` is the one of the new version; `None` when it is neither one's. What tells the
    /// two apart are the fields that the swap changed, for an add-on or the user may have changed
    /// something else of the clip since. A swap that changed none is not through as long as the old video
    /// is there.
    fn is_new(&self, sidecar: &Sidecar) -> io::Result<Option<bool>> {
        let [was, becomes, now] = [&self.old.sidecar, &self.new.sidecar, sidecar].map(lock::words);
        let (was, becomes, now) = (was?, becomes?, now?);
        let mut changed = was
            .keys()
            .chain(becomes.keys())
            .filter(|key| *key != "version" && was.get(*key) != becomes.get(*key))
            .peekable();
        if changed.peek().is_none() {
            return Ok(Some(false));
        }
        let (mut has_old, mut has_new) = (false, false);
        for key in changed {
            has_old |= now.get(key) == was.get(key);
            has_new |= now.get(key) == becomes.get(key);
        }
        Ok((has_old != has_new).then_some(has_new))
    }
}

impl Found<'_> {
    /// Its video, when that waits, and its track become a clip beside the one of `clip` at `place` (module
    /// doc).
    fn becomes_a_clip(&mut self, clip: ClipId, place: &Path) -> Result<(), Stuck> {
        let Some(video) = self.video.take() else { return Ok(()) };
        let (folder, stem) = (place.parent().unwrap_or(place), stem_of(place)?);
        let begun = self.begun(folder, &stem)?;
        if begun.as_ref().is_some_and(|own| own.exists()) {
            // A sync program brought the note and the file back.
            return Err(Stuck::ForGood("the clip that its video becomes is there"));
        }
        let (free, _name) = if let Some(begun) = begun {
            (begun, None)
        } else {
            let name = ClipName::take(folder, &stem)?;
            let sidecar = name.video().with_extension("json");
            atomic::write_new_json(&sidecar, &self.sidecar(clip))?;
            #[cfg(test)]
            seams::at(seams::Moment::Moved);
            (name.video().to_owned(), Some(name))
        };
        takes(self.track.take(), &input_path(&free))?;
        takes(Some(video), &free)?;
        tracing::warn!(
            "A program died while it changed {}: {} is the clip {:?} that change.",
            file_name(place),
            file_name(&free),
            self.side
        );
        Ok(())
    }

    /// The video of the clip it becomes, when a program that died here had begun with it.
    fn begun(&self, folder: &Path, stem: &str) -> io::Result<Option<PathBuf>> {
        for video in ClipName::all(folder, stem) {
            match owner(&video) {
                Ok(own) if own == Some(self.of.own) => return Ok(Some(video)),
                // Somebody's file that is no sidecar.
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
                own => drop(own?),
            }
        }
        Ok(None)
    }

    /// The sidecar of the clip it becomes.
    fn sidecar(&self, clip: ClipId) -> Sidecar {
        let mut own = self.of.sidecar.clone();
        (own.id, own.source_clip) = (self.of.own, Some(clip));
        (own.interrupted, own.brought_back) = (Some(self.side), true);
        // They are the other one's.
        own.copies.clear();
        if self.track.is_none() {
            // As for each clip without a track (`crate::library::input::write_new_with`).
            own.overlay = own.overlay.filter(|own| !own.on);
        }
        own
    }
}

/// Whether the file `now` is the one that was noted as `own`, as far as its length and its time say.
fn is_as_noted(now: Option<&HeldFile>, (_, own): &Hidden) -> bool {
    now.and_then(|now| Noted::of(now.file()).ok()).is_some_and(|now| now == *own)
}

/// The file `own` out of its place, under its hidden name.
fn aside(own: Option<HeldFile>, (hidden, _): &Hidden) -> io::Result<Option<HeldFile>> {
    let Some(mut own) = own else { return Ok(None) };
    let to = own.path().with_file_name(hidden);
    rename(&mut own, &to)?;
    Ok(Some(own))
}

/// The file `own`, when there is one, gets the place `to`.
fn takes(own: Option<HeldFile>, to: &Path) -> io::Result<()> {
    own.map_or(Ok(()), |mut own| rename(&mut own, to))
}

fn rename(own: &mut HeldFile, to: &Path) -> io::Result<()> {
    own.rename(to).map_err(|error| at_path(error, to))?;
    #[cfg(test)]
    seams::at(seams::Moment::Moved);
    Ok(())
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
