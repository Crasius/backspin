//! The way of a clip to a storage place (`super`, The order of a clip, steps 2 to 4), and what it leaves
//! there once X's copy is gone (step 7).

use std::io;
use std::path::Path;

use bsp_cloud::journal::{self, Journal};
use bsp_cloud::target::Target;
use bsp_cloud::transfer::{ClipUpload, Stored, Transfer};
use bsp_cloud::{CloudCopy, transfer::TransferError};
use bsp_i18n::kept;
use bsp_model::clip::ClipKind;
use bsp_store::library::{ClipEntry, CopyPatch, input, patch_copy, picture};

use super::super::ends::{End, Takes};
use super::unable::{unmarked, unsaved};
use super::{Seat, Unable, Way};
use crate::copies::forget_journal_of;
use crate::deletes::{delete_copy, delete_left};

#[expect(clippy::multiple_inherent_impl, reason = "a clip's way to a storage place")]
impl Way {
    /// `entry` goes to the place of `end`, `stored` at X or from the video here. What becomes an object there
    /// is the video of `x`, X's copy, where it has one.
    pub(super) fn to_a_place(
        &self,
        end: &dyn End,
        entry: &ClipEntry,
        (x, stored): (Option<&CloudCopy>, Option<Stored<'_>>),
        seat: &Seat,
    ) -> Result<(), Unable> {
        let takes = self.takes(end)?;
        let target = takes.target.as_ref();
        let journal = end.journal(entry.id);
        let before = end.copy_of(entry).map_err(Unable::Move)?;
        begin_journal(before.as_ref(), &journal).map_err(|error| unsaved(&error))?;
        let picture = picture::picture_path(&entry.video_path);
        let input = input::input_path(&entry.video_path);
        let has_input = !entry.sidecar.input_removed && input.exists();
        let pace = self.pace();
        let mut transfer = Transfer::new(target, &pace, &seat.progress)
            .sharing(std::sync::Arc::clone(&self.lanes), false)
            .asking_freely()
            .reading(stored)
            .like(x);
        transfer.part_size = self.part_size;
        let copy = transfer.upload_clip(&ClipUpload {
            clip: entry.id,
            target: &takes.id,
            video: &entry.video_path,
            picture: picture.exists().then_some(&picture),
            input: has_input.then_some(&input),
            sidecar: &entry.sidecar_path,
            recording: entry.sidecar.kind == ClipKind::Recording,
            journal: &journal,
            checksum: takes.checksum,
        });
        let copy = copy.map_err(|error| match error {
            // The video here is another version; the copy at X would be damaged.
            TransferError::OtherVideo(_) if stored.is_none() => self.differs_here(),
            error => error.into(),
        })?;
        // The one before was the same video, or is not there any more: it goes once X's copy is gone.
        let copy = copy.in_place_of(before);
        self.record(end, (entry, &copy), &takes)?;
        if !copy.verified {
            forget(&journal);
            return Err(Unable::Clip(kept!("carry.unproven", name = end.name())));
        }
        let is_written = |x: &CloudCopy| {
            Journal::load(&journal).is_some_and(|own| own.is_receipt(&copy, &x.video()))
        };
        if x.is_none_or(is_written) {
            return Ok(());
        }
        // Without it nobody would know after this that the copy may stand for X's.
        Err(Unable::Again(kept!("carry.unsaved", error = journal.display().to_string())))
    }

    /// Writes down that Y has `copy` of the clip (`super`, step 4). Where the clip is gone, so is
    /// what was sent of it.
    fn record(
        &self,
        end: &dyn End,
        (entry, copy): (&ClipEntry, &CloudCopy),
        takes: &Takes,
    ) -> Result<(), Unable> {
        let now = copy.clone().into_copy_of(end.addon(), &takes.label);
        let patch = if self.delete && copy.verified {
            CopyPatch::Moved { now, from: self.from.addon() }
        } else {
            CopyPatch::Record(now)
        };
        let mut recorded = patch_copy(&entry.sidecar_path, entry.id, &patch);
        if recorded.is_err()
            && let Some(renamed) = self.index.look_again(entry)
        {
            recorded = patch_copy(&renamed.sidecar_path, entry.id, &patch);
        }
        let Err(error) = recorded else { return Ok(()) };
        if self.index.entry(entry.id).is_none() {
            tracing::info!("Clip {} was deleted while it was carried.", entry.id);
            // What was there before was not sent now.
            let sent = CloudCopy { left: Vec::new(), ..copy.clone() };
            if let Err(error) = delete_copy(takes.target.as_ref(), entry.id, &sent) {
                tracing::warn!("What was sent of clip {} stays: {error}", entry.id);
            }
        }
        Err(unmarked(&error))
    }

    /// The clip is at the place of `end` and nothing of the move rests on X any more: what Y had of it
    /// before goes, where this move made another one, and then its journal.
    pub(super) fn closes(&self, end: &dyn End, entry: &ClipEntry) {
        let journal = end.journal(entry.id);
        let Ok(Some(mut copy)) = end.copy_of(entry) else { return };
        let is_made = Journal::load(&journal).is_some_and(|own| own.is_of(&copy));
        if !is_made {
            // An earlier upload may have ended without its last word.
            if let Err(error) = forget_journal_of(Some(&copy), &journal) {
                tracing::warn!("The journal of clip {} stays: {error}", entry.id);
            }
            return;
        }
        if copy.verified && !copy.left.is_empty() {
            match self.takes(end) {
                Ok(takes) => tidy((entry, &mut copy), end, (takes.target.as_ref(), &takes.label)),
                // The storage's own work ends it.
                Err(why) => tracing::info!("Clip {} keeps its older copy: {why:?}", entry.id),
            }
        }
        forget(&journal);
    }
}

fn forget(journal: &Path) {
    if let Err(error) = journal::remove(journal) {
        tracing::warn!("The journal {} stays: {error}", journal.display());
    }
}

/// Makes room for the `journal` of an upload. One that a crash left right after the copy `before` was
/// recorded is over: its objects are that copy's.
fn begin_journal(before: Option<&CloudCopy>, journal: &Path) -> io::Result<()> {
    if let Some(folder) = journal.parent() {
        std::fs::create_dir_all(folder)?;
    }
    forget_journal_of(before, journal)
}

/// Deletes what Y had of the clip before (`crate::deletes::delete_left`). What stays is named by the
/// copy for the next time.
fn tidy(
    (entry, copy): (&ClipEntry, &mut CloudCopy),
    end: &dyn End,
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
