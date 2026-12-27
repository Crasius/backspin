//! The desk's two looks at the cloud, each on a thread of its own and one at a time (`super`, module
//! doc): for clips this PC does not know (`crate::restore`), and for copies whose clip is gone
//! (`crate::purge`).

use std::sync::Arc;

use bsp_addon_kit::copies::control::Moves;
use bsp_model::ids::ClipId;

use super::{CloudDesk, Mail, Purged, spawn};
use crate::restore::{Look, Step, Wanted};
use crate::target::CloudTarget;

/// A look for `wanted` is due, or the greater one that is already.
pub(super) fn want(desk: &mut CloudDesk, wanted: Wanted) {
    desk.looks.due = desk.looks.due.max(Some(wanted));
}

/// Looks for clips this PC does not know, on a thread of its own.
pub(super) fn look(desk: &mut CloudDesk, wanted: Wanted) {
    let Some(account) = desk.settings.account.clone() else { return };
    desk.looks.is_running = true;
    let target = CloudTarget::new(desk.office.ways.clone());
    let known = Arc::clone(&desk.office.ways.known);
    let (paths, post) = (desk.office.paths.clone(), desk.office.post.clone());
    spawn("cloud-look", move || {
        let look =
            Look { paths: &paths, account: &account, target: &target, known: &known, wanted };
        look.run(&|step| post.own(Mail::Look(step)));
    });
}

pub(super) fn on_look(desk: &mut CloudDesk, step: Step, moves: &mut Moves<Mail>) {
    match step {
        Step::Adding { done, total, added } => {
            desk.looks.adding = Some((done, total));
            // One clip of the batch: the app reads its whole library again for it.
            if let Some(clip) = added {
                moves.clip_changed(clip);
            }
        }
        Step::Ended(looked) => {
            desk.looks.is_running = false;
            desk.looks.adding = None;
            tracing::info!(
                "{} clips of Backspin Cloud were added to the library, {} are not in it.",
                looked.added,
                looked.missing
            );
            if let Some(why) = &looked.why {
                tracing::warn!("Not every clip was looked at: {}", why.source());
                want(desk, Wanted::Unknown);
            }
            if desk.is_signed_in() {
                desk.looks.looked = looked;
            }
            moves.look_again();
        }
    }
}

/// Looks for copies whose clip is gone, on a thread of its own.
pub(super) fn purge(desk: &mut CloudDesk) {
    desk.is_purge_due = false;
    let Some(account) = desk.settings.account.clone() else { return };
    let target = CloudTarget::new(desk.office.ways.clone());
    desk.is_purging = true;
    let (paths, post) = (desk.office.paths.clone(), desk.office.post.clone());
    spawn("cloud-purge", move || {
        let purged = crate::purge::run(&paths, &account, &target);
        drop(target);
        post.own(Mail::Purged(purged));
    });
}

pub(super) fn was_purged(
    desk: &mut CloudDesk,
    purged: Result<Vec<ClipId>, String>,
    moves: &mut Moves<Mail>,
) {
    desk.is_purging = false;
    match purged {
        Ok(gone) => {
            tracing::info!("{} clips are no longer in Backspin Cloud.", gone.len());
            desk.purged = Some(Purged { deletion_at: desk.storage.deletion_at });
            for clip in gone {
                moves.clip_changed(clip);
            }
            moves.look_again();
        }
        Err(why) => tracing::warn!("The stored clips could not be listed: {why}"),
    }
}
