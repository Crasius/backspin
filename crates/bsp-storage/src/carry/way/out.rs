//! The way of a clip to this PC and into a folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_cloud::CloudCopy;
use bsp_cloud::transfer::{Bringing, Stored, Transfer, TransferError, holds_video};
use bsp_cloud::wait::Wait as _;
use bsp_i18n::{Kept, kept, text};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_store::library::clip_move::folder::{
    CopyError, complete_in_folder, copy_video, is_same_video, put_in_folder,
};
use bsp_store::library::{self, ClipEntry, HeldFile, Trigger, patch_brought_back};

use super::super::room::{Asked, Taken};
use super::compare::holds;
use super::unable::{Unable, is_full, unable, unmarked};
use super::{Seat, To, Turn, Way};

/// The folder the clips go to.
pub(in crate::carry) struct Folder {
    pub(in crate::carry) at: PathBuf,
    /// The move's own name: its files have it before they get theirs.
    pub(in crate::carry) own: String,
}

impl Folder {
    /// Why no clip goes there: it is the place of the storage `name`.
    pub(in crate::carry) fn is_of(&self, name: &str) -> Kept {
        kept!("carry.same_place", folder = self.at.display().to_string(), name)
    }
}

/// Why a clip did not get into the folder: the folder's own reason, or the clip's.
pub(super) enum Broken {
    Copy(CopyError),
    Way(Unable),
}

impl From<CopyError> for Broken {
    fn from(why: CopyError) -> Self {
        Self::Copy(why)
    }
}

impl From<Unable> for Broken {
    fn from(why: Unable) -> Self {
        Self::Way(why)
    }
}

impl Broken {
    pub(super) fn in_folder(self, folder: &Folder) -> Unable {
        match self {
            Self::Copy(why) => unable(&folder.at, why),
            Self::Way(why) => why,
        }
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "a clip's way to this PC and into a folder")]
impl Way {
    /// Room for the video of `entry` in `folder`, while the answer is held.
    fn makes_room(&self, folder: &Path, entry: &ClipEntry) -> Result<Taken, Unable> {
        match self.room.take(folder, entry.size.as_bytes(), &self.stop) {
            Asked::Fits(taken) => Ok(taken),
            Asked::Full => Err(unable(folder, CopyError::Full)),
            Asked::Stopped => Err(Unable::Stopped),
        }
    }

    /// The video of `clip` comes to the file `to`. What a crash or a stop leaves of it is gone on with.
    fn download(
        &self,
        (clip, stored): (ClipId, Stored<'_>),
        to: &Path,
        seat: &Seat,
    ) -> Result<(), Unable> {
        let map = self.from.map(clip);
        let pace = self.pace();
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
        if came.proven { Ok(()) } else { Err(self.nowhere()) }
    }

    /// The video of `entry` comes here to stay; it, held.
    pub(super) fn to_this_pc(
        &self,
        entry: &ClipEntry,
        stored: Stored<'_>,
        seat: &Seat,
    ) -> Result<HeldFile, Unable> {
        let folder = entry.video_path.parent().unwrap_or(&entry.video_path);
        let _room = self.makes_room(folder, entry)?;
        self.download((entry.id, stored), &entry.video_path, seat)?;
        keep(entry)?;
        let held = holds(entry)?;
        let copy = stored.copy;
        let is_it = held.file().metadata().and_then(|found| {
            let modified = library::wall_time(found.modified()?);
            Ok(found.len() == copy.size.as_bytes() && modified == copy.file_modified)
        });
        // Since it was proven somebody may have cut it.
        if is_it.unwrap_or(false) { Ok(held) } else { Err(self.differs_here()) }
    }

    /// `entry` goes into `folder`, `stored` at X or from the video here; its video there, held. What gets
    /// its name there is the video of `x`, X's copy, where it has one.
    pub(super) fn to_a_folder(
        &self,
        folder: &Folder,
        entry: &ClipEntry,
        (x, stored): (Option<&CloudCopy>, Option<Stored<'_>>),
        seat: &Seat,
    ) -> Result<HeldFile, Unable> {
        let _room = self.makes_room(&folder.at, entry)?;
        let sidecar = self.sidecar_there(entry);
        let is_on = |_gone: u64| !self.stop.stopped();
        let write = |temp: &Path| -> Result<(), Broken> {
            if let Some(stored) = stored {
                return Ok(self.download((entry.id, stored), temp, seat)?);
            }
            let size = entry.size.as_bytes();
            let told = |gone| {
                seat.progress.begin(gone, size);
                is_on(gone)
            };
            Ok(copy_video(&entry.video_path, temp, &told)?)
        };
        let proves = |temp: &Path| -> Result<bool, Broken> {
            if stored.is_some() && !self.delete {
                // Its bytes were proven as they came, and nothing is deleted because of them.
                return Ok(true);
            }
            let _lane = self.lanes.take(&self.stop, false).ok_or(Unable::Stopped)?;
            Ok(match x {
                Some(x) => holds_video(x, temp, &self.stop).map_err(Unable::from)?,
                None => is_same_video(&entry.video_path, temp, &is_on)?,
            })
        };
        let put = put_in_folder(&folder.at, (entry, &sidecar, &folder.own), write, proves);
        let put = put.map_err(|why| why.in_folder(folder))?;
        put.ok_or_else(|| {
            if stored.is_none() && x.is_some() {
                return self.differs_here();
            }
            Unable::Again(kept!("carry.unproven", name = folder.at.display().to_string()))
        })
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
    pub(super) fn leave(&self, entry: &ClipEntry, turn: &Turn) -> Result<(), Unable> {
        let (To::Folder(folder), Some(video)) = (&self.to, &turn.rests) else {
            return Err(self.nowhere());
        };
        let sidecar = self.sidecar_there(entry);
        complete_in_folder(&folder.at, (entry, &sidecar), video.path())
            .map_err(|why| unable(&folder.at, why))?;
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
