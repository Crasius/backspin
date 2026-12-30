//! Deleting what a copy put at its place, and nothing else that lies there (`bsp_cloud::target`,
//! Deleting). Several PCs may write to one bucket, and anybody into a folder.
//!
//! - **The video decides, and it goes first.** One that is not the one that was sent is somebody
//!   else's, and then so is what lies beside it: all of it stays ([`Deleted::Replaced`]). One that is
//!   gone is no reason to leave the rest.
//! - **Each file beside it goes by its own record** ([`delete_beside`]), and another one in the place of
//!   the recorded one stays. One without a record, from before records were kept, goes only where the
//!   place itself says whose it is: the sidecar there names this clip, and no other video has the name.
//!   So does a sidecar that another PC with the same clip replaced since: it says itself whose it is.
//!   It goes as the very object that was looked at. So the sidecar goes last.
//! - **A copy that another one came in the place of** goes the same way, once the new one is recorded
//!   and verified ([`delete_left`]), or together with it. By itself it goes only while the place says
//!   that the new one is there: the old one may be the last that is left.
//! - **At another place nothing of it goes**: a share's folder may be a copy of the one before
//!   ([`Target::since`]).
//! - **What nobody can tell stays**, and the user hears it ([`Deleted::Video`]). So does what the place
//!   did not delete once the video was gone, after a second try.

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_cloud::source::LAYOUT_EXTENSION;
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target, TargetError, Whose, whose};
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
    let is_whole = match delete_before(line, clip, &mut all_of_it, &|| Ok(())) {
        Err(error) if !all_of_it.left.is_empty() => return Err(error),
        left => left.is_ok(),
    };
    match delete_one(line, clip, copy)? {
        Deleted::Whole if !is_whole => Ok(Deleted::Video(None)),
        came_to => Ok(came_to),
    }
}

/// Deletes the copies of `clip` that `copy` came in the place of, each while the place says that `copy`
/// is there, and takes them off it (module doc). What the place did not delete now stays on it for the
/// next time. An error says why, or that something stays for good because nobody can tell whose it is.
pub fn delete_left(
    line: &dyn Target,
    clip: ClipId,
    copy: &mut CloudCopy,
) -> Result<(), TargetError> {
    let own = copy.video();
    delete_before(line, clip, copy, &|| {
        let gone = || TargetError::new(Problem::Rejected, text!("deletes.new_one_gone"));
        if line.holds(&own)? { Ok(()) } else { Err(gone()) }
    })
}

/// [`delete_left`], each as far as `may_go` says so right before.
fn delete_before(
    line: &dyn Target,
    clip: ClipId,
    copy: &mut CloudCopy,
    may_go: &dyn Fn() -> Result<(), TargetError>,
) -> Result<(), TargetError> {
    let mut came_to = Ok(());
    let now = copy.object.clone();
    copy.left.retain(|before| {
        if line.since().is_some_and(|since| before.uploaded < since) {
            came_to = Err(TargetError::new(Problem::Rejected, text!("deletes.left_elsewhere")));
            return false;
        }
        // Nothing of it was there any more when the new one got its name.
        if line.is_one_name(&before.object, &now) {
            return false;
        }
        if let Err(error) = may_go() {
            came_to = Err(error);
            return true;
        }
        let error = match delete_one(line, clip, before) {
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

/// [`delete_copy`] of the copy alone.
fn delete_one(line: &dyn Target, clip: ClipId, copy: &CloudCopy) -> Result<Deleted, TargetError> {
    if !line.names(&copy.object, clip)? {
        return Err(TargetError::new(Problem::Rejected, text!("deletes.not_named")));
    }
    match line.delete(&copy.video()) {
        Ok(()) => {}
        Err(error) if error.is(Problem::Missing) => {}
        Err(error) if error.is(Problem::Replaced) => {
            tracing::warn!("Another file is where the copy of clip {clip} was; it stays.");
            return Ok(Deleted::Replaced);
        }
        Err(error) => return Err(error),
    }
    let mut is_whole = true;
    for extension in [PICTURE, INPUT, LAYOUT_EXTENSION, SIDECAR] {
        let delete = || delete_beside(line, clip, (copy, None), extension);
        let may_pass = |error: &TargetError| error.class() == ErrorClass::Later;
        match delete().or_else(|error| if may_pass(&error) { delete() } else { Err(error) }) {
            Ok(is_gone) => is_whole &= is_gone,
            // The sidecar says whose the others are: it does not go before them.
            Err(error) => return Ok(Deleted::Video(Some(error.what))),
        }
    }
    Ok(if is_whole { Deleted::Whole } else { Deleted::Video(None) })
}

/// Deletes the file of `copy` with `extension` beside its video, which is `video` or gone (module
/// doc). Whether nothing is left under its name that is not somebody else's for certain.
pub fn delete_beside(
    line: &dyn Target,
    clip: ClipId,
    (copy, video): (&CloudCopy, Option<&Recorded>),
    extension: &str,
) -> Result<bool, TargetError> {
    if let Some(own) = copy.stored(extension) {
        match line.delete(&own) {
            Err(error) if error.is(Problem::Missing) => return Ok(true),
            Err(error) if error.is(Problem::Replaced) && extension == SIDECAR => {}
            Err(error) if error.is(Problem::Replaced) => return Ok(false),
            deleted => return deleted.map(|()| true),
        }
    } else if !copy.beside.is_empty() {
        // The place names its objects, and it has none.
        return Ok(true);
    }
    let Some(object) = copy.sibling(extension) else { return Ok(true) };
    // More than one where the place keeps versions: with the newest gone the one before is there.
    loop {
        let stat = match whose(line, clip, (copy, video), extension)? {
            Whose::Nobodys => return Ok(true),
            Whose::Others => return Ok(false),
            Whose::Clips(stat) => stat,
        };
        match line.delete(&Recorded { object: object.clone(), stat }) {
            Err(error) if error.is(Problem::Missing) => return Ok(true),
            Err(error) if error.is(Problem::Replaced) => return Ok(false),
            deleted => deleted?,
        }
    }
}

#[cfg(test)]
#[path = "deletes_tests.rs"]
mod tests;
