//! Deleting what a copy put at its place, and nothing else that lies there (`bsp_cloud::target`,
//! Deleting). Several PCs may write to one bucket, and anybody into a folder.
//!
//! - **The video decides, and it goes first.** One that is not the one that was sent is somebody
//!   else's, and then so is what lies beside it: all of it stays ([`Deleted::Replaced`]). One that is
//!   gone is no reason to leave the rest.
//! - **Each file beside it goes by its own record** ([`delete_beside`]). One without a record, from
//!   before records were kept, or one another PC with the same clip replaced since, goes only where
//!   the place itself says whose it is: the sidecar there names this clip, and no other video has the
//!   name. It goes as the very object that was looked at. So the sidecar goes last.
//! - **What nobody can tell stays**, and the user hears it ([`Deleted::Video`]). So does what the place
//!   did not delete once the video was gone, after a second try.

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_cloud::source::LAYOUT_EXTENSION;
use bsp_cloud::target::{
    ErrorClass, Problem, Recorded, RemoteRef, RemoteStat, Target, TargetError, read_named,
};
use bsp_i18n::{Kept, text};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;

/// The largest sidecar that is read to see whose it is (our own).
const LARGEST: u64 = 16 << 20;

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

/// Deletes `copy` of `clip` at the place `line` (module doc). An error is one before anything was
/// deleted.
pub fn delete_copy(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
) -> Result<Deleted, TargetError> {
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
            Err(error) if error.is(Problem::Replaced) => {}
            deleted => return deleted.map(|()| true),
        }
    } else if !copy.beside.is_empty() {
        // The place names its objects, and it has none.
        return Ok(true);
    }
    let Some(object) = copy.sibling(extension) else { return Ok(true) };
    // More than one where the place keeps versions: with the newest gone the one before is there.
    while let Some(stat) = there(line, &object)? {
        let sidecar = copy.sibling(SIDECAR);
        let names_it = sidecar.map(|sidecar| named_by(line, &sidecar)).transpose()?.flatten();
        let Some((_, seen)) = names_it.filter(|(own, _)| *own == clip) else { return Ok(false) };
        if there(line, &copy.object)?
            .is_some_and(|now| !video.is_some_and(|own| own.stat.matches(&now)))
        {
            return Ok(false);
        }
        // The sidecar that was read is the one that goes.
        let stat = if extension == SIDECAR { seen } else { stat };
        match line.delete(&Recorded { object: object.clone(), stat }) {
            Err(error) if error.is(Problem::Missing) => return Ok(true),
            Err(error) if error.is(Problem::Replaced) => return Ok(false),
            deleted => deleted?,
        }
    }
    Ok(true)
}

/// What lies under the name `object` now, if anything does.
fn there(line: &dyn Target, object: &str) -> Result<Option<RemoteStat>, TargetError> {
    match line.stat(&RemoteRef::named(object.to_owned())) {
        Ok(stat) => Ok(Some(stat)),
        Err(error) if error.is(Problem::Missing) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The clip the sidecar `object` names, with what the place says of that sidecar; `None` without one,
/// or with one that does not read.
fn named_by(line: &dyn Target, object: &str) -> Result<Option<(ClipId, RemoteStat)>, TargetError> {
    let Some((stat, bytes)) = read_named(line, object, LARGEST)? else { return Ok(None) };
    let own = serde_json::from_slice::<Sidecar>(&bytes);
    Ok(own.ok().map(|own| (own.id, stat)))
}

#[cfg(test)]
#[path = "deletes_tests.rs"]
mod tests;
