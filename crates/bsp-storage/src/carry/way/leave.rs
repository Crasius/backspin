//! The clip leaves X (`super`, The order of a clip, step 4): what the delete rests on, and the delete.
//!
//! A copy that this move just made is proven by its upload, and nobody else knows it yet. One that was
//! there before is asked for now, and another PC may be about to delete that very one because the clip is
//! at X. So the two tell each other first (`bsp_cloud::transfer::leaving`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_cloud::CloudCopy;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target};
use bsp_cloud::transfer::{Transfer, TransferError, holds_video, still_holds};
use bsp_cloud::wait::Wait as _;
use bsp_i18n::text;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::atomic;
use bsp_store::library::clip_move::folder::{find_in_folder, prove_in_folder, renew_in_folder};
use bsp_store::library::clip_move::step::Goal;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, update_sidecar};

use super::super::ends::End;
use super::out::keep;
use super::unable::{Unable, unable, unmarked};
use super::{To, Way};
use crate::copies::forget_journal_of;
use crate::deletes::{Deleted, delete_left};
use crate::library::unchecked;

/// The name this PC says its words with, kept beside the move's `file`: a word of its own that a stop
/// or a crash left stops nobody here.
pub(in crate::carry) fn name_of_this_pc(file: &Path, clock: &dyn Clock) -> String {
    let own = file.with_extension("pc");
    let kept = std::fs::read_to_string(&own).ok().filter(|name| name.parse::<ClipId>().is_ok());
    kept.unwrap_or_else(|| {
        let name = ClipId::new(clock).to_string();
        if let Err(error) = atomic::write(&own, name.as_bytes()) {
            tracing::warn!("This PC's name for the moves of clips was not kept: {error}");
        }
        name
    })
}

/// What this move said beside X's copy.
pub(super) struct Word {
    target: Arc<dyn Target>,
    own: Recorded,
}

#[expect(clippy::multiple_inherent_impl, reason = "how a clip leaves the place it was at")]
impl Way {
    /// Whether Y has the copy the clip's files name, asked now. `word` is what was said to other PCs for
    /// a delete that follows.
    pub(super) fn proves(
        &self,
        entry: &ClipEntry,
        is_here: bool,
        word: &mut Option<Word>,
    ) -> Result<bool, Unable> {
        match &self.to {
            To::ThisPc => Ok(true),
            To::Place(end) => {
                let Some(copy) = end.copy_of(entry).map_err(Unable::Move)? else {
                    return Ok(false);
                };
                let target = self.reach(end.as_ref(), &copy)?;
                if self.delete {
                    // Before Y is asked: what it says then is what the delete rests on.
                    self.marks(entry)?;
                    *word = self.says(entry)?;
                    let is_going = |own: &Transfer<'_>| own.is_going(&copy, &self.name);
                    if self.asking(target.as_ref(), is_going)? {
                        return Err(Unable::Again(text!("carry.goes_back").into()));
                    }
                }
                if copy.verified && self.ask(|| still_holds(target.as_ref(), &copy))? {
                    // A crash right after the copy was recorded left it.
                    if let Err(error) = forget_journal_of(Some(&copy), &end.journal(entry.id)) {
                        tracing::warn!("The journal of clip {} stays: {error}", entry.id);
                    }
                    return Ok(true);
                }
                unchecked(entry, &end.addon(), &copy).map_err(|error| unmarked(&error))?;
                Ok(false)
            }
            To::Folder(folder) => {
                let there = self.sidecar_there(entry);
                if is_here {
                    let told = |_gone| !self.stop.stopped();
                    let proven = prove_in_folder(folder, entry, &there, &told);
                    return proven.map_err(|why| unable(folder, why));
                }
                let copy = self.at_x(entry)?;
                let found = find_in_folder(folder, entry).map_err(|why| unable(folder, why))?;
                let holds = |video: PathBuf| holds_video(&copy, &video, &self.stop);
                let has_it = found.map_or(Ok(false), holds)?;
                if has_it {
                    renew_in_folder(folder, entry, &there).map_err(|why| unable(folder, why))?;
                }
                Ok(has_it)
            }
        }
    }

    /// The copy in X stays after all, so its own rules hold for the clip again.
    pub(super) fn unmarks(&self, clip: ClipId) {
        let Some(entry) = self.index.entry(clip) else { return };
        let addon = self.from.addon();
        let is_there = entry.sidecar.copies.iter().any(|copy| copy.addon == addon);
        if !is_there || !entry.sidecar.moved_from.contains(&addon) {
            return;
        }
        let stays = |sidecar: &mut Sidecar| sidecar.moved_from.retain(|own| *own != addon);
        if let Err(error) = update_sidecar(&entry, stays) {
            tracing::warn!("Clip {clip} stays marked as one that left {addon}: {error}");
        }
    }

    /// Says beside X's copy that it is about to go. A place that takes no word goes without one.
    fn says(&self, entry: &ClipEntry) -> Result<Option<Word>, Unable> {
        let copy = self.at_x(entry)?;
        let target = self.reach(self.from.as_ref(), &copy)?;
        match self.asking(target.as_ref(), |own| own.says_it_goes(&copy, &self.name)) {
            Ok(own) => Ok(own.map(|own| Word { target, own })),
            Err(TransferError::Target(error))
                if error.class() != ErrorClass::Later && !error.is(Problem::Stopped) =>
            {
                tracing::info!("Nothing says at {} that a copy goes: {error}", self.from.addon());
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn takes_back(&self, word: &Word) {
        let taken = self.asking(word.target.as_ref(), |own| own.takes_back(&word.own));
        if let Err(error) = taken {
            tracing::info!("The word {} stays until it is old: {error}", word.own.object);
        }
    }

    /// Runs `asks` with the calls of this move to `target`.
    fn asking<T>(
        &self,
        target: &dyn Target,
        asks: impl FnOnce(&Transfer<'_>) -> Result<T, TransferError>,
    ) -> Result<T, TransferError> {
        // Its few bytes are none of the clip's.
        let (pace, progress) = (Pace::new(self.clock.as_ref(), &self.stop), Progress::new());
        let transfer = Transfer::new(target, &pace, &progress);
        asks(&transfer.sharing(Arc::clone(&self.lanes), false).asking_freely())
    }

    /// X's copy of `entry` goes (`super`, step 4; The last video). Whether the clip left the library
    /// with it.
    pub(super) fn delete(
        &self,
        entry: &ClipEntry,
        is_here: bool,
        word: &mut Option<Word>,
    ) -> Result<bool, Unable> {
        self.from.gives(true).map_err(Unable::Move)?;
        if let Some(why) = self.from.keeps(entry) {
            return Err(Unable::Later(why));
        }
        let (copy, addon) = (self.at_x(entry)?, self.from.addon());
        let is_alone = !entry.sidecar.copies.iter().any(|own| {
            own.addon != addon
                && own.stands_for_video
                && own.matches_video(entry.size, entry.modified)
        });
        let is_folders = self.to.goal() == Goal::Folder;
        if self.to.goal() == Goal::ThisPc || is_folders && is_here && is_alone {
            keep(entry)?;
        }
        self.marks(entry)?;
        let target = self.reach(self.from.as_ref(), &copy)?;
        self.from.unshare(entry.id, &copy).map_err(Unable::Clip)?;
        let own = (entry.id, &copy);
        let came_to = self.ask(|| self.together.delete(target.as_ref(), own, &self.stop))?;
        self.from.forget(entry.id);
        if let Some(word) = word.take() {
            // While the files still name X: a crash in between finds the clip once more.
            self.takes_back(&word);
        }
        if is_folders && is_alone && !is_here {
            // Its sidecar names X until it goes, so a crash in between finds the clip once more.
            return self.leave(entry).map(|()| true);
        }
        if came_to != Deleted::Whole {
            tracing::warn!("Of the copy of clip {} at {addon} is left: {came_to:?}", entry.id);
        }
        if matches!(came_to, Deleted::Video(Some(_))) && is_here {
            // It names what is left there, and stands for nothing.
            unchecked(entry, &addon, &copy).map_err(|error| unmarked(&error))?;
            return Ok(false);
        }
        let patch = CopyPatch::Remove { addon, target: copy.target.as_str().to_owned() };
        let patched = patch_copy(&entry.sidecar_path, entry.id, &patch);
        patched.map(|_changed| false).map_err(|error| unmarked(&error))
    }

    /// Writes down that the clip leaves X, so X does not take it again by itself.
    fn marks(&self, entry: &ClipEntry) -> Result<(), Unable> {
        let addon = self.from.addon();
        if entry.sidecar.moved_from.contains(&addon) {
            return Ok(());
        }
        let leaves = |sidecar: &mut Sidecar| {
            if !sidecar.moved_from.contains(&addon) {
                sidecar.moved_from.push(addon.clone());
            }
        };
        let marked = update_sidecar(entry, leaves);
        marked.map(|_now| ()).map_err(|error| unmarked(&error))
    }
}

/// Deletes what Y had of the clip before (`crate::deletes::delete_left`). What stays is named by the
/// copy for the next time.
pub(super) fn tidy(
    end: &dyn End,
    (entry, copy): (&ClipEntry, &mut CloudCopy),
    (target, label): (&dyn Target, &str),
) {
    let was = copy.clone().into_copy_of(end.addon(), label);
    if let Err(error) = delete_left(target, entry.id, copy) {
        tracing::warn!("Of the replaced copy of clip {} something stays: {error}", entry.id);
    }
    let patch = CopyPatch::Renew { was, now: copy.clone().into_copy_of(end.addon(), label) };
    if let Err(error) = patch_copy(&entry.sidecar_path, entry.id, &patch) {
        tracing::warn!("Clip {} still names its replaced copy: {error}", entry.id);
    }
}
