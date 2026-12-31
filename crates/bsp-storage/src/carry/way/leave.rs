//! The clip leaves X (`super`, The order of a clip, step 6).

use bsp_cloud::{CloudCopy, journal};
use bsp_i18n::{Kept, kept, text};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::step::Goal;
use bsp_store::library::{ClipEntry, update_sidecar};

use super::super::ends::End;
use super::out::keep;
use super::unable::{Unable, unmarked, unsaved};
use super::whole::Found;
use super::{To, Turn, Way};
use crate::deletes::{Answer, Deleted};
use crate::library::patch_own_copy;

/// What became of a clip at X; with why something of it is still there.
pub(super) enum Gone {
    /// X's copy went.
    Copy(Option<Kept>),
    /// With it the clip left the library.
    Clip(Option<Kept>),
    /// Nothing went: Y does not have all of its copy any more.
    Lost(Kept),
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
        let whole = match self.finds(entry, turn.rests.as_ref(), Some(copy))? {
            Found::Whole(whole) => whole,
            Found::Lost(why) => {
                turn.leaves = Some(leaves);
                return Ok(Gone::Lost(why));
            }
        };
        let is_other = |own: &&bsp_model::clip::ClipCopy| {
            own.addon != addon || own.target != copy.target.as_str()
        };
        let mut others = entry.sidecar.copies.iter().filter(is_other);
        let is_alone = !others.any(|own| own.stands_for_video);
        let is_folders = self.to.goal() == Goal::Folder;
        if self.to.goal() == Goal::ThisPc || is_folders && is_here && is_alone {
            keep(self.index.library(), entry)?;
        }
        self.marks(entry)?;
        let target = self.reach(copy)?;
        self.from.unshare(entry.id, copy).map_err(Unable::Clip)?;
        let mut is_first = true;
        let looks = || whole.is_there();
        let answer = self.ask(|| {
            let is_again = !std::mem::replace(&mut is_first, false);
            if is_again && !looks()? {
                return Ok(None);
            }
            self.together.delete(target.as_ref(), (entry.id, copy), &looks, &self.stop)
        })?;
        let Some(Answer { came_to, left: before }) = answer else {
            turn.leaves = Some(leaves);
            return Ok(Gone::Lost(self.lost_there()));
        };
        self.from.forget(entry.id);
        // X's copy is gone, and the sidecar in a folder gets its last word below.
        drop(whole);
        let is_unsure = came_to == Deleted::Whole && leaves.is_unsure;
        let came_to = if is_unsure { Deleted::Video(None) } else { came_to };
        let left = self.left(entry.id, &came_to);
        if is_folders && is_alone && !is_here {
            // Its sidecar names X until it goes, so a crash in between finds the clip once more.
            return self.leave(entry, turn).map(|()| Gone::Clip(left));
        }
        // One that left something behind names that, and stands for nothing.
        let is_named = matches!(came_to, Deleted::Video(Some(_))) || !before.is_empty();
        let named = CloudCopy { left: before, ..copy.clone() }.lost();
        let now = |_own| is_named.then(|| named.clone());
        patch_own_copy(self.index.library(), (entry, &addon), copy, now)
            .map_err(|error| unmarked(&error))?;
        Ok(Gone::Copy(left))
    }

    /// Why something is still at X after a delete that `came_to` this. Whoever says it says first that
    /// files are still there.
    fn left(&self, clip: ClipId, came_to: &Deleted) -> Option<Kept> {
        let why = match came_to {
            Deleted::Whole => return None,
            Deleted::Replaced => text!("carry.left_other").into(),
            Deleted::Video(None) => text!("carry.left_unknown").into(),
            Deleted::Video(Some(why)) => kept!("carry.left", why),
        };
        let name = self.from.name();
        tracing::warn!("Files of clip {clip} are still in {name}. {}", why.source());
        Some(why)
    }

    /// What to say of a copy in Y that was there a moment ago.
    fn lost_there(&self) -> Kept {
        let name = if let To::Place(end) = &self.to { end.name() } else { self.from.name() };
        kept!("carry.y_lost", name)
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
        if let Err(error) = update_sidecar(self.index.library(), &entry, stays) {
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
        let marked = update_sidecar(self.index.library(), entry, leaves);
        marked.map(|_now| ()).map_err(|error| unmarked(&error))
    }
}

/// Y does not have the video of the copy that this PC knows there: it counts no more, and the clip goes once
/// more. What to say of it.
pub(super) fn lost(library: &Catalogue, end: &dyn End, entry: &ClipEntry) -> Result<Kept, Unable> {
    if let Some(own) = end.copy_of(entry).map_err(Unable::Move)? {
        patch_own_copy(library, (entry, &end.addon()), &own, |own| Some(own.lost()))
            .map_err(|error| unmarked(&error))?;
    }
    journal::remove(&end.journal(entry.id)).map_err(|error| unsaved(&error))?;
    Ok(kept!("carry.y_lost", name = end.name()))
}
