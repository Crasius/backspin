//! What is in Y already, held against X's copy (`bsp_store::library::clip_move::step`, Two videos of one
//! clip both stay). What the storages say of the two decides where they say it in the same way; else the
//! bytes in Y are read. Neither their time nor their length alone says that two are the same.

use std::path::Path;
use std::sync::Arc;

use bsp_cloud::pace::Progress;
use bsp_cloud::transfer::{Stored, Transfer, holds_video};
use bsp_i18n::kept;
use bsp_store::library::clip_move::folder::prove_in_folder;
use bsp_store::library::clip_move::step::Said;
use bsp_store::library::{ClipEntry, HeldFile};

use super::super::ends::End;
use super::out::{Broken, Folder};
use super::unable::{Unable, unmarked};
use super::{To, Turn, Way};
use crate::library::patch_own_copy;

#[expect(clippy::multiple_inherent_impl, reason = "how two copies of a clip are compared")]
impl Way {
    /// What is in Y of `entry`, which this move did not write. A file on this PC or in the folder that is
    /// X's video is held from now on.
    pub(super) fn compares(&self, entry: &ClipEntry, turn: &mut Turn) -> Result<Said, Unable> {
        let held = match &self.to {
            To::Place(end) => return self.compares_there(end.as_ref(), entry),
            To::ThisPc => self.compares_here(entry)?,
            To::Folder(folder) => self.compares_in(folder, entry)?,
        };
        let said = if held.is_some() { Said::Same } else { Said::Other };
        turn.rests = held;
        Ok(said)
    }

    fn compares_there(&self, end: &dyn End, entry: &ClipEntry) -> Result<Said, Unable> {
        let x = self.at_x(entry)?;
        let Some(y) = end.copy_of(entry).map_err(Unable::Move)? else { return Ok(Said::Gone) };
        let target = self.takes(end)?.target;
        if self.ask(|| target.hold(&y.video()))?.is_none() {
            // Until the clip is there again nothing counts on this one.
            let own = (entry, &end.addon());
            patch_own_copy(self.index.library(), own, &y, |own| Some(own.lost()))
                .map_err(|error| unmarked(&error))?;
            return Ok(Said::Gone);
        }
        let is_same = if let Some(is_same) = x.is_of_the_same_bytes(&y) {
            is_same
        } else {
            let (pace, progress) = (self.pace(), Progress::new());
            let transfer = Transfer::new(target.as_ref(), &pace, &progress);
            let transfer = transfer.sharing(Arc::clone(&self.lanes), false);
            transfer.is_same(Stored { at: target.as_ref(), copy: &y }, &x)?
        };
        Ok(if is_same { Said::Same } else { Said::Other })
    }

    fn compares_here(&self, entry: &ClipEntry) -> Result<Option<HeldFile>, Unable> {
        let held = holds(entry)?;
        let is_it = holds_video(&self.at_x(entry)?, &entry.video_path, &|| !self.is_on())?;
        Ok(is_it.then_some(held))
    }

    fn compares_in(&self, folder: &Folder, entry: &ClipEntry) -> Result<Option<HeldFile>, Unable> {
        let x = self.at_x(entry)?;
        let target = self.reach(&x)?;
        let sidecar = self.sidecar_there(entry);
        let proves = |video: &Path| {
            // The folder may lead to X's own by a way nobody could see at the start.
            if self.ask(|| target.is_at(&x.object, video))? {
                return Err(Broken::Way(Unable::Move(folder.is_of(&self.from.name()))));
            }
            let _lane = self.lanes.take(&self.stop, false).ok_or(Unable::Stopped)?;
            Ok(holds_video(&x, video, &|| !self.is_on()).map_err(Unable::from)?)
        };
        let is_on = |_gone: u64| self.is_on();
        let found = prove_in_folder(&folder.at, (entry, &sidecar), proves, &is_on);
        found.map_err(|why| why.in_folder(folder))
    }

    /// Two videos of the clip are not the same, by what the comparison `said` or by their lengths.
    pub(super) fn differs(&self, said: Said) -> Unable {
        let (To::Place(end), Said::Other) = (&self.to, said) else { return self.differs_here() };
        Unable::Stays(kept!("carry.two_versions", from = self.from.name(), to = end.name()))
    }

    /// The video here is another version than X's.
    pub(super) fn differs_here(&self) -> Unable {
        Unable::Stays(kept!("carry.differs", name = self.from.name()))
    }
}

/// The video of `entry` on this PC, held.
pub(super) fn holds(entry: &ClipEntry) -> Result<HeldFile, Unable> {
    let held = HeldFile::open(&entry.video_path);
    held.map_err(|error| Unable::Again(kept!("carry.not_held", error = error.to_string())))
}
