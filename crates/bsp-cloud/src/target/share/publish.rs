//! A finished temp file gets its name (`super`, A name that is taken).
//!
//! The file is held from its flush to its name, so what was written is what lies there after. The
//! rename replaces nothing. A file that goes in the place of another one first moves that one aside,
//! to the name of an unfinished copy, held too: it goes back when the new one does not come, and the
//! sweep of unfinished copies takes it when this program dies in between.

use std::fs::{File, Metadata};
use std::time::SystemTime;

use bsp_i18n::{Text, text};
use bsp_model::units::ByteSize;
use bsp_store::library::{FileIdentity, HeldFile};

use super::{ShareTarget, files, mark_of, unfinished};
use crate::target::{PieceDone, Problem, Recorded, RemoteStat, Session, TargetError, names};
use crate::verify::crc64_of_parts;

const WHAT: Text = text!("share.name");

/// How many files made are remembered: more than uploads run at once. One that was forgotten is read
/// back whole.
const REMEMBERED: usize = 256;

/// A file as it was written (`super`, Proof).
pub(super) struct Made {
    pub(super) own: Recorded,
    /// When the share says it was written last.
    modified: SystemTime,
}

impl Made {
    /// Remembers it among `files`, in the place of an earlier one of its name.
    pub(super) fn keep_in(self, files: &mut Vec<Self>) {
        files.retain(|made| made.own.object != self.own.object);
        if files.len() == REMEMBERED {
            files.remove(0);
        }
        files.push(self);
    }

    /// The one named `object`, which is looked at once.
    pub(super) fn take_from(files: &mut Vec<Self>, object: &str) -> Option<Self> {
        let at = files.iter().position(|made| made.own.object == object)?;
        Some(files.remove(at))
    }

    /// Whether the file that is there `now` is as long and as old.
    pub(super) fn is_still(&self, now: &Metadata) -> bool {
        self.own.stat.size.as_bytes() == now.len()
            && now.modified().is_ok_and(|now| now == self.modified)
    }
}

/// Gives `own`, the whole file of `session` made of `pieces`, its name (module doc).
pub(super) fn publish(
    target: &ShareTarget,
    mut own: HeldFile,
    (session, pieces): (&Session, &[PieceDone]),
) -> Result<Made, TargetError> {
    let failed = |error| target.failed(&error, WHAT);
    let place = target.path_of(&session.object)?;
    let mut aside = None;
    if let Some(stat) = session.over.clone() {
        let before = Recorded { object: session.object.clone(), stat };
        let held = target.held_as(&before, WHAT);
        let is_other = |error: &TargetError| error.is(Problem::Replaced);
        let refused = |error| if is_other(&error) { TargetError::taken(WHAT) } else { error };
        let mut before = held.map_err(refused)?;
        before.rename(&unfinished::temp_of(&place, &names::new_id()?)).map_err(failed)?;
        aside = Some(before);
    }
    if let Err(error) = own.rename(&place) {
        if let Some(mut before) = aside
            && let Err(error) = before.rename(&place)
        {
            tracing::warn!("{} stays under another name: {error}", before.path().display());
        }
        return Err(failed(error));
    }
    if let Some(before) = aside
        && let Err(error) = before.delete()
    {
        tracing::warn!("The file before {} stays: {error}", place.display());
    }
    let identity = own.identity().map_err(failed)?;
    // A file is written last when its writer lets go of it.
    drop(own);
    let file = File::open(&place).map_err(failed)?;
    if FileIdentity::of(&file).map_err(failed)? != identity {
        return Err(TargetError::taken(WHAT));
    }
    let meta = file.metadata().map_err(failed)?;
    let crc64nvme = crc64_of_parts(pieces.iter().map(|piece| (piece.crc64nvme, piece.len)));
    let stat = RemoteStat {
        size: ByteSize::from_bytes(meta.len()),
        etag: crc64nvme.map(mark_of).unwrap_or_default(),
        crc64nvme,
        version: files::version_of(&file),
        written: None,
    };
    let own = Recorded { object: session.object.clone(), stat };
    Ok(Made { own, modified: meta.modified().map_err(failed)? })
}
