//! The clip leaves X (`super`, The order of a clip, steps 5 and 6): what the delete rests on, and the
//! delete.

use std::sync::Arc;

use bsp_cloud::beside::{INPUT, SIDECAR};
use bsp_cloud::target::{Hold, Target, TargetError, there};
use bsp_cloud::{CloudCopy, journal};
use bsp_i18n::{Kept, kept};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_store::library::clip_move::step::Goal;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, update_sidecar};

use super::super::ends::End;
use super::out::keep;
use super::unable::{Unable, unmarked, unsaved};
use super::{To, Turn, Way};
use crate::deletes::Deleted;
use crate::library::unchecked;

/// What became of a clip at X; with why something of it is still there.
pub(super) enum Gone {
    /// X's copy went.
    Copy(Option<Kept>),
    /// With it the clip left the library.
    Clip(Option<Kept>),
    /// Nothing went: Y does not have its copy any more.
    Lost(Kept),
}

/// Y's own copy, looked at and held where it can be.
struct Rests {
    at: Arc<dyn Target>,
    copy: CloudCopy,
    hold: Hold,
}

impl Rests {
    /// Whether it is still there, for a delete that is asked for once more.
    fn is_there(&self) -> Result<bool, TargetError> {
        Ok(self.hold.is_of_a_file() || self.at.hold(&self.copy.video())?.is_some())
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "how a clip leaves the place it was at")]
impl Way {
    /// X's copy of `entry` goes (`super`, step 6; The last video).
    pub(super) fn delete(
        &self,
        entry: &ClipEntry,
        is_here: bool,
        turn: &mut Turn,
    ) -> Result<Gone, Unable> {
        self.from.gives(true).map_err(Unable::Move)?;
        if let Some(why) = self.from.keeps(entry) {
            return Err(Unable::Later(why));
        }
        let addon = self.from.addon();
        // As it was looked at when the clip's turn began.
        let leaves = turn.leaves.take().ok_or_else(|| self.nowhere())?;
        let copy = &leaves.copy;
        if copy.video() != self.at_x(entry)?.video() {
            return Err(Unable::Again(kept!("carry.changed", name = self.from.name())));
        }
        let rests = if let To::Place(end) = &self.to {
            let rests = self.rests_on(end.as_ref(), entry, (copy, turn.is_fresh))?;
            if rests.is_none() {
                turn.leaves = Some(leaves);
                return lost(end.as_ref(), entry);
            }
            rests
        } else {
            None
        };
        let is_other = |own: &&bsp_model::clip::ClipCopy| {
            own.addon != addon || own.target != copy.target.as_str()
        };
        let mut others = entry.sidecar.copies.iter().filter(is_other);
        let is_alone = !others.any(|own| own.stands_for_video);
        let is_folders = self.to.goal() == Goal::Folder;
        if self.to.goal() == Goal::ThisPc || is_folders && is_here && is_alone {
            keep(entry)?;
        }
        self.marks(entry)?;
        let target = self.reach(copy)?;
        self.from.unshare(entry.id, copy).map_err(Unable::Clip)?;
        let mut is_first = true;
        let came_to = self.ask(|| {
            let is_again = !std::mem::replace(&mut is_first, false);
            if is_again
                && let Some(rests) = &rests
                && !rests.is_there()?
            {
                return Ok(None);
            }
            self.together.delete(target.as_ref(), (entry.id, copy), &self.stop).map(Some)
        })?;
        let Some(came_to) = came_to else {
            let To::Place(end) = &self.to else { return Err(self.nowhere()) };
            turn.leaves = Some(leaves);
            return lost(end.as_ref(), entry);
        };
        self.from.forget(entry.id);
        let is_unsure = came_to == Deleted::Whole && leaves.is_unsure;
        let came_to = if is_unsure { Deleted::Video(None) } else { came_to };
        let left = self.left(entry.id, &came_to);
        if is_folders && is_alone && !is_here {
            // Its sidecar names X until it goes, so a crash in between finds the clip once more.
            return self.leave(entry, turn).map(|()| Gone::Clip(left));
        }
        if let Deleted::Video(Some(_)) = came_to {
            // It names what is left there, and stands for nothing.
            unchecked(entry, &addon, copy).map_err(|error| unmarked(&error))?;
        } else {
            let patch = CopyPatch::Remove { addon, target: copy.target.as_str().to_owned() };
            let patched = patch_copy(&entry.sidecar_path, entry.id, &patch);
            patched.map_err(|error| unmarked(&error))?;
        }
        Ok(Gone::Copy(left))
    }

    /// Why something is still at X after a delete that `came_to` this.
    fn left(&self, clip: ClipId, came_to: &Deleted) -> Option<Kept> {
        let name = self.from.name();
        let why = match came_to {
            Deleted::Whole => return None,
            Deleted::Replaced => kept!("carry.left_other", name),
            Deleted::Video(None) => kept!("carry.left_unknown", name),
            Deleted::Video(Some(why)) => kept!("carry.left", name, why),
        };
        tracing::warn!("Clip {clip}: {}", why.source());
        Some(why)
    }

    /// Y's own copy of `entry`, there at this moment with all that X's `copy` has beside the video
    /// (`super`, step 5). `None`: something of it is gone. One this turn made `is_fresh`.
    fn rests_on(
        &self,
        end: &dyn End,
        entry: &ClipEntry,
        (copy, is_fresh): (&CloudCopy, bool),
    ) -> Result<Option<Rests>, Unable> {
        let own = end.copy_of(entry).map_err(Unable::Move)?;
        let own = own.ok_or_else(|| self.nowhere())?;
        let has_input = copy.stored(INPUT).is_some() && !entry.sidecar.input_removed;
        if has_input && own.stored(INPUT).is_none() {
            return Err(Unable::Stays(kept!("carry.no_input", name = self.from.name())));
        }
        let at = self.takes(end)?.target;
        if !is_fresh {
            // The program ended since. Without its sidecar nobody else would find the clip there.
            let sidecar = own.sibling(SIDECAR);
            let is_told = sidecar.map(|own| self.ask(|| there(at.as_ref(), &own))).transpose()?;
            if is_told.flatten().is_none() {
                return Ok(None);
            }
        }
        // A file that is read back takes the line as any other does.
        let is_read = at.reads_to_prove();
        let lane = is_read.then(|| self.lanes.take(&self.stop, false).ok_or(Unable::Stopped));
        let _lane = lane.transpose()?;
        let hold = self.ask(|| at.prove(&own.video()))?;
        Ok(hold.map(|hold| Rests { at, copy: own, hold }))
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

/// Y does not have the copy this PC made there: it counts no more, and the clip goes once more.
fn lost(end: &dyn End, entry: &ClipEntry) -> Result<Gone, Unable> {
    if let Some(own) = end.copy_of(entry).map_err(Unable::Move)? {
        unchecked(entry, &end.addon(), &own).map_err(|error| unmarked(&error))?;
    }
    journal::remove(&end.journal(entry.id)).map_err(|error| unsaved(&error))?;
    Ok(Gone::Lost(kept!("carry.y_lost", name = end.name())))
}
