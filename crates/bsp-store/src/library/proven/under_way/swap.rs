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
//!   exchanged only when they are what was noted; else what is in the place stays there, and no storage
//!   limit takes it either (`Sidecar::brought_back`): it may be the only one that plays.
//! - **The other one becomes a clip beside it** ([`Found::becomes_a_clip`]), with its input track. It
//!   says itself why it is there (`Sidecar::interrupted`), and neither the storage limits nor an
//!   automatic upload take it before the user did something with it (`Sidecar::brought_back`). They
//!   delete the one they do not want.
//! - **The clip's place is where its sidecar is**: a Backspin that knew nothing of this may have renamed it.
//! - **A track goes with its video** and takes a place only beside it. One whose place somebody else's has
//!   by now gets a name the user sees.
//! - **It is over when both videos are found**, the one in the clip's place and the other as a clip. As long as
//!   one of them is nowhere, the note waits for it.
//!
//! **A program may die here too.** Each step leaves something the next look goes on from: which files
//! wait is what their hidden names say. The new clip's sidecar is the first of its files and has the id
//! that the note keeps for it, so it is found again under any name, and its video comes last.
//!
//! Another PC may write a sidecar that it read before the swap. The clip is then the old version again,
//! and the cut a clip of its own.

use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};

use bsp_model::clip::{Interrupted, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::QpcClock;
use serde::{Deserialize, Serialize};

use super::{
    Ended, HeldFile, NotProven, Noted, Stuck, has_sidecar, held, name_of, read_own, stem_of,
    track_aside, track_to, video_in,
};
#[cfg(test)]
use crate::library::catalogue::seams;
use crate::library::input::input_path;
use crate::library::lock;
use crate::library::ops::{ClipName, file_name};
use crate::library::proven::{id_in, is_gone, sidecar_of};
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
}

/// A clip's files on their way out and in.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Swap {
    /// The clip's stem.
    of: String,
    old: Version,
    new: Version,
}

/// What there is of a version outside the clip's place.
struct Found<'s> {
    of: &'s Version,
    side: Interrupted,
    /// Its files that wait under their hidden names, held.
    video: Option<HeldFile>,
    track: Option<HeldFile>,
    /// The video of the clip it became, or was about to when a program died here.
    beside: Option<PathBuf>,
}

impl Swap {
    pub fn new(video: &Path, [old, new]: [Version; 2]) -> io::Result<Self> {
        Ok(Self { of: stem_of(video)?, old, new })
    }

    /// Where the video of `clip` is, or would be, in `folder`.
    pub fn place(&self, clip: ClipId, folder: &Path) -> io::Result<PathBuf> {
        let place = video_in(folder, &self.of);
        if !self.waiting(folder).contains(&true) || has_sidecar(clip, &place)? {
            return Ok(place);
        }
        Ok(named(clip, folder)?.unwrap_or(place))
    }

    /// Which of the files wait in `folder` under their hidden names.
    fn waiting(&self, folder: &Path) -> [bool; 4] {
        let Self { old, new, .. } = self;
        [Some(&old.video), old.track.as_ref(), Some(&new.video), new.track.as_ref()]
            .map(|own| own.is_some_and(|(hidden, _)| folder.join(hidden).exists()))
    }

    /// Ends it for the clip `clip` at `place` (module doc). The caller holds the clip's lock.
    pub fn end(&self, clip: ClipId, place: &Path) -> Result<Ended, Stuck> {
        let folder = place.parent().unwrap_or(place);
        let waited = self.waiting(folder);
        let sidecar = match read_own(clip, place) {
            Ok(sidecar) => Some(sidecar),
            Err(NotProven::CannotTell(error)) => return Err(error.into()),
            // It was deleted or taken elsewhere since.
            Err(_) => None,
        };
        let [is_old, is_new] = sidecar.as_ref().map_or(Ok([false; 2]), |own| self.is_of(own))?;
        let mut here = Found::of(&self.old, Interrupted::Before, place)?;
        let mut other = Found::of(&self.new, Interrupted::After, place)?;
        if is_new && !is_old {
            mem::swap(&mut here, &mut other);
        }
        let mut video = held(place)?;
        if is_old || is_new {
            if !other.is_away()
                && is_as_noted(video.as_ref(), &other.of.video)?
                && is_as_noted(here.video.as_ref(), &here.of.video)?
            {
                other.video = moved(video.take(), &place.with_file_name(&other.of.video.0))?;
            }
            if video.is_none() {
                video = moved(here.video.take(), place)?;
            }
        }
        let is_its = is_old && is_as_noted(video.as_ref(), &self.old.video)?
            || is_new && is_as_noted(video.as_ref(), &self.new.video)?;
        let is_kept = sidecar.as_ref().is_none_or(|own| own.brought_back);
        let is_marked = video.is_some() && !is_its && !is_kept;
        if is_marked {
            lock::change_file(&sidecar_of(place), clip, |own| own.brought_back = true)?;
        }
        // The one that is not away has the place, also when somebody wrote into it since.
        if here.video.is_some() && !other.is_away() {
            mem::swap(&mut here, &mut other);
        }
        let has_place = sidecar.is_some() && video.is_some();
        if has_place && !here.is_away() {
            exchange_tracks(&input_path(place), &mut here, &mut other)?;
        }
        for own in [&mut here, &mut other] {
            own.becomes_a_clip(clip, place)?;
        }
        if !(other.is_a_clip() && (has_place || here.is_a_clip())) {
            return Ok(Ended::Waits { has_changed: is_marked || self.waiting(folder) != waited });
        }
        for own in [here.track, other.track].into_iter().flatten() {
            track_aside(own, place)?;
        }
        Ok(Ended::Done)
    }

    /// Whether `sidecar` is the one of the old version, and of the new one; of neither when nobody can
    /// tell, and of both when the swap changed no field of it. What tells the two apart are the fields that
    /// it changed, for an add-on or the user may have changed something else of the clip since.
    fn is_of(&self, sidecar: &Sidecar) -> io::Result<[bool; 2]> {
        let [was, becomes, now] = [&self.old.sidecar, &self.new.sidecar, sidecar].map(lock::words);
        let (was, becomes, now) = (was?, becomes?, now?);
        let mut changed = was
            .keys()
            .chain(becomes.keys())
            .filter(|key| *key != "version" && was.get(*key) != becomes.get(*key))
            .peekable();
        if changed.peek().is_none() {
            return Ok([true; 2]);
        }
        let (mut has_old, mut has_new) = (false, false);
        for key in changed {
            has_old |= now.get(key) == was.get(key);
            has_new |= now.get(key) == becomes.get(key);
        }
        Ok([has_old && !has_new, has_new && !has_old])
    }
}

/// The track at `at`, the place of the clip's, is the one of the version `here`, which has the clip's place; the
/// one of the `other`, whose video is away, goes with it.
fn exchange_tracks(at: &Path, here: &mut Found<'_>, other: &mut Found<'_>) -> io::Result<()> {
    let mut track = held(at)?;
    let is_with_its_clip = other.beside.as_ref().is_some_and(|own| input_path(own).exists());
    if let Some(noted) = &other.of.track
        && (other.video.is_some() && other.track.is_none() && !is_with_its_clip)
        && is_as_noted(track.as_ref(), noted)?
    {
        other.track = moved(track.take(), &at.with_file_name(&noted.0))?;
    }
    if track.is_none() {
        moved(here.track.take(), at)?;
    }
    Ok(())
}

impl<'s> Found<'s> {
    /// What there is of `version` in the folder of the clip whose place is `place`.
    fn of(of: &'s Version, side: Interrupted, place: &Path) -> io::Result<Self> {
        let waits = |own: &Hidden| held(&place.with_file_name(&own.0));
        let track = of.track.as_ref().map_or(Ok(None), waits)?;
        let mut found = Self { of, side, video: waits(&of.video)?, track, beside: None };
        let folder = place.parent().unwrap_or(place);
        let [stem, id] = found.stems(place)?;
        let names = ClipName::all(folder, &stem).chain(ClipName::all(folder, &id));
        found.beside = among(of.own, names.map(|own| own.with_extension("json")))?;
        Ok(found)
    }

    /// The names the clip it becomes gets: like the one at `place`, or its id where that is too long or all of
    /// its names are taken.
    fn stems(&self, place: &Path) -> io::Result<[String; 2]> {
        Ok([stem_of(place)?, self.of.own.to_string()])
    }

    /// Its video is not in the clip's place.
    const fn is_away(&self) -> bool {
        self.video.is_some() || self.beside.is_some()
    }

    fn is_a_clip(&self) -> bool {
        self.beside.as_ref().is_some_and(|own| own.exists())
    }

    /// Its video, when that waits, and its track become a clip beside the one of `clip` at `place` (module
    /// doc).
    fn becomes_a_clip(&mut self, clip: ClipId, place: &Path) -> Result<(), Stuck> {
        let Some(video) = self.video.take() else { return Ok(()) };
        let folder = place.parent().unwrap_or(place);
        if self.beside.is_none() {
            // The user may have given it another name.
            self.beside = named(self.of.own, folder)?;
        }
        if self.is_a_clip() {
            // A sync program brought the note and the file back.
            return Err(Stuck::ForGood("the clip that its video becomes is there"));
        }
        let (free, _name) = if let Some(begun) = self.beside.take() {
            (begun, None)
        } else {
            let begin = |stem: &String| -> io::Result<ClipName> {
                let name = ClipName::take(folder, stem)?;
                let sidecar = name.video().with_extension("json");
                atomic::write_new_json(&sidecar, &self.sidecar(clip))?;
                Ok(name)
            };
            let [stem, id] = self.stems(place)?;
            let name = begin(&stem).or_else(|_| begin(&id))?;
            #[cfg(test)]
            seams::at(seams::Moment::Moved);
            (name.video().to_owned(), Some(name))
        };
        if let Some(track) = self.track.take() {
            track_to(track, Some(&input_path(&free)), place)?;
            #[cfg(test)]
            seams::at(seams::Moment::Moved);
        }
        moved(Some(video), &free)?;
        tracing::warn!(
            "A program died while it changed {}: {} is the clip {:?} that change.",
            file_name(place),
            file_name(&free),
            self.side
        );
        self.beside = Some(free);
        Ok(())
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

/// The video of the clip `clip` in `folder`, whatever its name.
fn named(clip: ClipId, folder: &Path) -> io::Result<Option<PathBuf>> {
    let files = fs::read_dir(folder)?.map(|own| own.map(|own| own.path()));
    let files = files.collect::<io::Result<Vec<_>>>()?.into_iter();
    let is_a_sidecar =
        |own: &PathBuf| own.extension().is_some_and(|own| own.eq_ignore_ascii_case("json"));
    among(clip, files.filter(is_a_sidecar))
}

/// The video of the one of `sidecars` that is the clip `clip`'s.
fn among(clip: ClipId, sidecars: impl Iterator<Item = PathBuf>) -> io::Result<Option<PathBuf>> {
    for sidecar in sidecars {
        match id_in(&sidecar) {
            Ok(own) if own == clip => return Ok(Some(sidecar.with_extension("mp4"))),
            Err(error) if is_gone(&error) => {}
            // Somebody's file that is no sidecar.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
            own => drop(own?),
        }
    }
    Ok(None)
}

/// Whether the file `now` is there and the one that was noted, as far as its length and its time say.
fn is_as_noted(now: Option<&HeldFile>, (_, noted): &Hidden) -> io::Result<bool> {
    now.map_or(Ok(false), |now| Ok(Noted::of(now.file())? == *noted))
}

/// The file `own`, when there is one, under its new name `to`.
fn moved(own: Option<HeldFile>, to: &Path) -> io::Result<Option<HeldFile>> {
    let Some(mut own) = own else { return Ok(None) };
    own.rename(to).map_err(|error| at_path(error, to))?;
    #[cfg(test)]
    seams::at(seams::Moment::Moved);
    Ok(Some(own))
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
