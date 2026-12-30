//! Deleting what a copy put at its place, and nothing else that lies there (`bsp_cloud::target`,
//! Deleting). Several PCs may write to one bucket, and anybody into a folder.
//!
//! - **The video decides, and it goes first.** One that is not the one that was sent is somebody
//!   else's, and then so is what lies beside it: all of it stays ([`Deleted::Replaced`]). One that is
//!   gone is no reason to leave the rest. What was found under a name that others may have too says less:
//!   it may be one clip's sidecar with the video that another PC had just sent over the first. So the
//!   sidecar there is asked once more, and has to name the clip.
//! - **Beside a video whose name was given once** ([`Target::is_once`]) all of it is the clip's, also what
//!   another PC with the same clip put there since, or a try whose answer was lost: it goes, whatever is
//!   recorded of it. A key that may not list is told nothing of what is not there. The place is asked to
//!   delete it all the same, by its name, and that answer counts.
//! - **Elsewhere each file goes by its own record** ([`delete_beside`]). Another one in the place of the
//!   recorded one stays, and so does one without a record, from before records were kept: a sidecar that
//!   names the clip says nothing about what lies beside it. Only the sidecar says itself whose it is, so it
//!   goes without a record too, and when another PC with the same clip replaced it since. It goes as the
//!   very object that was looked at, and last.
//! - **A copy that another one came in the place of** goes the same way together with the new one, and
//!   by itself once that is recorded and verified ([`delete_left`]): only a copy that was sent from here
//!   under a name nobody else ever had ([`Target::retires`]). Any other stays until the user deletes the clip
//!   there, and is marked so ([`bsp_cloud::Objects::stays`]): another PC may have it as its only one. By
//!   itself a copy goes only while the new one is there, and held where the place can hold it: the old one
//!   may be the last that is left. And only as the very objects that were recorded ([`Target::retire`]): the
//!   place may be a copy of the one they were sent to. A sidecar without a record goes then only right after
//!   its video.
//! - **What nobody can tell stays**, and the user hears it ([`Deleted::Video`]). So does what the place
//!   did not delete once the video was gone, after a second try.

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_cloud::source::LAYOUT_EXTENSION;
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target, TargetError, Whose, there, whose};
use bsp_i18n::{Kept, text};
use bsp_model::ids::ClipId;

/// What a delete of a copy came to (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// All of it is gone.
    Whole,
    /// Another video lies where it was. Nothing was touched.
    Replaced,
    /// The video is gone, a file beside it is still there: for what the place said, or because nobody
    /// can tell whose it is.
    Video(Option<Kept>),
}

/// Deletes `copy` of `clip` at the place `line`, and first the copies it came in the place of (module
/// doc). An error is one before anything of the copy itself was deleted.
pub fn delete_copy(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
) -> Result<Deleted, TargetError> {
    let mut all_of_it = copy.clone();
    // The new one goes too, so nobody has to ask for it.
    let is_whole = match delete_before(line, clip, &mut all_of_it, None) {
        Err(error) if !all_of_it.left.is_empty() => return Err(error),
        left => left.is_ok(),
    };
    match delete_one(line, clip, copy, true)? {
        Deleted::Whole if !is_whole => Ok(Deleted::Video(None)),
        came_to => Ok(came_to),
    }
}

/// Deletes the copies of `clip` that `copy` came in the place of, each while `copy` is there and held,
/// and takes them off it; one that does not go by itself is marked on it (module doc). What the place did
/// not delete now stays on it for the next time. An error says why, or that something stays for good because
/// nobody can tell whose it is.
pub fn delete_left(
    line: &dyn Target,
    clip: ClipId,
    copy: &mut CloudCopy,
) -> Result<(), TargetError> {
    let own = copy.video();
    delete_before(line, clip, copy, Some(&own))
}

/// [`delete_left`], each while `now` is there and held; `None` when the user deletes that one too.
fn delete_before(
    line: &dyn Target,
    clip: ClipId,
    copy: &mut CloudCopy,
    now: Option<&Recorded>,
) -> Result<(), TargetError> {
    let mut came_to = Ok(());
    let name = copy.object.clone();
    let look = || match now.map(|own| line.hold(own)).transpose()? {
        Some(None) => Err(TargetError::new(Problem::Rejected, text!("deletes.new_one_gone"))),
        held => Ok(held.flatten()),
    };
    copy.left.retain_mut(|before| {
        if now.is_some() && (before.objects.stays || !line.retires(&before.object)) {
            before.objects.stays = true;
            return true;
        }
        let held = line.is_one(&before.object, &name).and_then(|is_one| {
            // Nothing of it was there any more when the new one got its name.
            if is_one { Ok(None) } else { look().map(Some) }
        });
        let _held = match held {
            Ok(Some(held)) => held,
            Ok(None) => return false,
            Err(error) => {
                came_to = Err(error);
                return true;
            }
        };
        let error = match delete_one(line, clip, before, false) {
            Ok(Deleted::Whole) => return false,
            Ok(Deleted::Video(Some(why))) => {
                came_to = Err(TargetError::new(Problem::Rejected, why));
                return true;
            }
            Ok(Deleted::Replaced | Deleted::Video(None)) => {
                TargetError::new(Problem::Rejected, text!("deletes.left_stays"))
            }
            Err(error) => error,
        };
        let goes_later = matches!(error.class(), ErrorClass::Later | ErrorClass::Refused);
        came_to = Err(error);
        goes_later
    });
    came_to
}

/// [`delete_copy`] of the copy alone, which `is_asked` for or goes by itself.
fn delete_one(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
    is_asked: bool,
) -> Result<Deleted, TargetError> {
    if !line.names(&copy.object, clip)? {
        return Err(TargetError::new(Problem::Rejected, text!("deletes.not_named")));
    }
    if is_found(line, copy) && !is_still_named(line, clip, copy)? {
        tracing::warn!("Nothing says that the video of clip {clip} there is the clip's; it stays.");
        return Ok(Deleted::Replaced);
    }
    let delete = |own: &Recorded| if is_asked { line.delete(own) } else { line.retire(own) };
    let says_itself = match delete(&copy.video()) {
        Ok(()) => true,
        Err(error) if error.is(Problem::Missing) => is_asked,
        Err(error) if error.is(Problem::Replaced) => {
            tracing::warn!("Another file is where the copy of clip {clip} was; it stays.");
            return Ok(Deleted::Replaced);
        }
        Err(error) => return Err(error),
    };
    let mut is_whole = true;
    for extension in [PICTURE, INPUT, LAYOUT_EXTENSION, SIDECAR] {
        let delete = || match delete_beside(line, copy, extension, &delete) {
            Ok(false) if says_itself && extension == SIDECAR => {
                delete_sidecar(line, clip, copy, &delete)
            }
            is_gone => is_gone,
        };
        let may_pass = |error: &TargetError| error.class() == ErrorClass::Later;
        match delete().or_else(|error| if may_pass(&error) { delete() } else { Err(error) }) {
            Ok(is_gone) => is_whole &= is_gone,
            // The sidecar says whose the others are: it does not go before them.
            Err(error) => return Ok(Deleted::Video(Some(error.what))),
        }
    }
    Ok(if is_whole { Deleted::Whole } else { Deleted::Video(None) })
}

/// Whether `copy` was found under a name that others may have too: what lies beside it was recorded with it.
fn is_found(line: &dyn Target, copy: &CloudCopy) -> bool {
    copy.objects.stays && !line.is_once(&copy.object) && copy.stored(SIDECAR).is_some()
}

/// Whether the sidecar beside the video of `copy` names `clip`, or neither of them is there.
fn is_still_named(line: &dyn Target, clip: ClipId, copy: &CloudCopy) -> Result<bool, TargetError> {
    Ok(match whose(line, clip, (copy, Some(&copy.video())))? {
        Whose::Clips(_) => true,
        Whose::Others => false,
        Whose::Nobodys => there(line, &copy.object)?.is_none(),
    })
}

/// How an object goes: [`Target::delete`] or [`Target::retire`].
pub type Delete<'a> = dyn Fn(&Recorded) -> Result<(), TargetError> + 'a;

/// Deletes the file of `copy` with `extension` beside its video (module doc). Whether nothing is left under
/// its name.
pub fn delete_beside(
    line: &dyn Target,
    copy: &CloudCopy,
    extension: &str,
    delete: &Delete<'_>,
) -> Result<bool, TargetError> {
    let own = copy.stored(extension);
    let gone = own.as_ref().map(|own| is_gone(delete(own))).transpose()?;
    // None where the place names its objects and has none of it.
    let Some(object) = copy.sibling(extension) else { return Ok(true) };
    // The list that a copy was found in names no versions.
    let may_have_more = copy.objects.stays || own.is_none_or(|own| own.stat.version.is_some());
    if !line.is_once(&object) || !may_have_more {
        return gone.map_or_else(|| Ok(there(line, &object)?.is_none()), Ok);
    }
    // A place that keeps versions has the one before when the newest is gone.
    loop {
        match there(line, &object) {
            Ok(Some(stat)) => is_gone(delete(&Recorded { object: object.clone(), stat }))?,
            Err(error) if error.is(Problem::KeysRefused) => {
                let by_name =
                    || delete(&Recorded { object: object.clone(), ..Recorded::default() });
                return gone.map_or_else(|| is_gone(by_name()), Ok);
            }
            Ok(None) => return Ok(true),
            Err(error) => return Err(error),
        };
    }
}

/// Deletes the sidecar beside the video of `copy`, which is gone, when it says that it is `clip`'s. Whether
/// nothing is left under its name.
fn delete_sidecar(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
    delete: &Delete<'_>,
) -> Result<bool, TargetError> {
    let Some(object) = copy.sibling(SIDECAR) else { return Ok(true) };
    // More than one where the place keeps versions: with the newest gone the one before is there.
    loop {
        let stat = match whose(line, clip, (copy, None))? {
            Whose::Nobodys => return Ok(true),
            Whose::Others => return Ok(false),
            Whose::Clips(stat) => stat,
        };
        if !is_gone(delete(&Recorded { object: object.clone(), stat }))? {
            return Ok(false);
        }
    }
}

/// Whether what was `deleted` is gone; not when another object is in its place.
fn is_gone(deleted: Result<(), TargetError>) -> Result<bool, TargetError> {
    match deleted {
        Err(error) if error.is(Problem::Missing) => Ok(true),
        Err(error) if error.is(Problem::Replaced) => Ok(false),
        deleted => deleted.map(|()| true),
    }
}

#[cfg(test)]
#[path = "deletes_tests.rs"]
mod tests;
