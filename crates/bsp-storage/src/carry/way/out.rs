//! The way of a clip to this PC and into a folder.

use std::path::Path;
use std::sync::Arc;

use bsp_cloud::pace::Pace;
use bsp_cloud::transfer::{Bringing, Stored, Transfer, TransferError};
use bsp_cloud::wait::Wait as _;
use bsp_i18n::{kept, text};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_store::library::clip_move::folder::{
    CopyError, copy_to_folder, renew_in_folder, take_into_folder,
};
use bsp_store::library::{self, ClipEntry, Trigger, patch_brought_back};

use super::super::room::{Asked, Taken};
use super::unable::{Unable, is_full, unable, unmarked};
use super::{Seat, To, Way};

#[expect(clippy::multiple_inherent_impl, reason = "a clip's way to this PC and into a folder")]
impl Way {
    /// Room for the video of `entry` in `folder`, while the answer is held.
    pub(super) fn makes_room(&self, folder: &Path, entry: &ClipEntry) -> Result<Taken, Unable> {
        match self.room.take(folder, entry.size.as_bytes(), &self.stop) {
            Asked::Fits(taken) => Ok(taken),
            Asked::Full => Err(unable(folder, CopyError::Full)),
            Asked::Stopped => Err(Unable::Stopped),
        }
    }

    /// The video of `clip` comes to the file `to`. What a crash or a stop leaves of it is gone on with.
    pub(super) fn download(
        &self,
        (clip, stored): (ClipId, Stored<'_>),
        to: &Path,
        seat: &Seat,
    ) -> Result<(), Unable> {
        let map = self.from.map(clip);
        let pace = Pace::new(self.clock.as_ref(), &self.stop);
        let transfer =
            Transfer::new(stored.at, &pace, &seat.progress).sharing(Arc::clone(&self.lanes), false);
        let bringing = Bringing { copy: stored.copy, dest: to, map: Some(&map), held: None };
        let told = |done, all| seat.progress.begin(done, all);
        let came = transfer.download(bringing, &told).map_err(|error| match error {
            // Somebody else filled the drive meanwhile.
            TransferError::File { source, .. } if is_full(&source) => {
                unable(to.parent().unwrap_or(to), CopyError::Full)
            }
            error => error.into(),
        })?;
        let name = self.from.name();
        if came.proven { Ok(()) } else { Err(Unable::Clip(kept!("carry.nowhere", name = name))) }
    }

    pub(super) fn to_a_folder(
        &self,
        folder: &Path,
        (entry, stored): (&ClipEntry, Option<Stored<'_>>),
        seat: &Seat,
    ) -> Result<(), Unable> {
        let sidecar = self.sidecar_there(entry);
        let Some(stored) = stored else {
            let size = entry.size.as_bytes();
            let told = |gone| {
                seat.progress.begin(gone, size);
                !self.stop.stopped()
            };
            copy_to_folder(folder, entry, &sidecar, &told).map_err(|why| unable(folder, why))?;
            return self.proves(entry, true, &mut None).and_then(|is_there| {
                let folder = folder.display().to_string();
                is_there.then_some(()).ok_or(Unable::Clip(kept!("carry.unproven", name = folder)))
            });
        };
        let mut why = None;
        let taken = take_into_folder(folder, entry, &sidecar, |temp| {
            self.download((entry.id, stored), temp, seat).map_err(|error| {
                why = Some(error);
                CopyError::Stopped
            })
        });
        taken.map(|_video| ()).map_err(|error| why.unwrap_or_else(|| unable(folder, error)))
    }

    /// The sidecar the clip gets in the folder. It is marked as brought back, so no limit removes the
    /// clip when the folder is opened as a clips folder, and a copy that is to go is not named.
    pub(super) fn sidecar_there(&self, entry: &ClipEntry) -> Sidecar {
        let mut sidecar = entry.sidecar.clone();
        sidecar.brought_back = true;
        if self.delete {
            let from = self.from.addon();
            sidecar.copies.retain(|copy| copy.addon != from);
        }
        sidecar
    }

    /// The clip is in the folder and nowhere else: it leaves the library, with its folder's copy
    /// brought up to date first.
    pub(super) fn leave(&self, entry: &ClipEntry) -> Result<(), Unable> {
        let To::Folder(folder) = &self.to else { return Ok(()) };
        renew_in_folder(folder, entry, &self.sidecar_there(entry))
            .map_err(|why| unable(folder, why))?;
        let left = library::delete_clips(std::slice::from_ref(entry), Trigger::MovedOut);
        let kept = left.kept_reason(entry.id).map(ToString::to_string);
        kept.map_or(Ok(()), |error| Err(Unable::Clip(kept!("carry.not_left", error))))
    }
}

/// Marks the video of `entry` as one that stays on this PC, and looks whether it is still there
/// (`super`, The last video).
pub(super) fn keep(entry: &ClipEntry) -> Result<(), Unable> {
    patch_brought_back(&entry.sidecar_path, entry.id, true).map_err(|error| unmarked(&error))?;
    let is_there = entry.video_path.exists();
    is_there.then_some(()).ok_or_else(|| Unable::Again(text!("carry.went").into()))
}
