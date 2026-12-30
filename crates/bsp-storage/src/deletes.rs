//! Deleting what a copy put at its place, and nothing else that lies there (`bsp_cloud::target`,
//! Deleting). Several PCs may write to one bucket, and anybody into a folder.
//!
//! - **The video decides, and it goes first.** One that is not the one that was sent is somebody
//!   else's, and then so is what lies beside it: all of it stays ([`Deleted::Replaced`]). One that is
//!   gone is no reason to leave the rest.
//! - **Each file beside it goes by its own record** ([`delete_beside`]). Another one in the place of the
//!   recorded one stays, and so does one without a record, from before records were kept: a sidecar that
//!   names the clip says nothing about what lies beside it. Only the sidecar says itself whose it is, so it
//!   goes without a record too, and when another PC with the same clip replaced it since. It goes as the
//!   very object that was looked at, and last.
//! - **A copy that another one came in the place of** goes the same way, once the new one is recorded
//!   and verified ([`delete_left`]), or together with it. By itself it goes only while the new one is
//!   there, and held where the place can hold it: the old one may be the last that is left. And only as
//!   the very objects that were recorded ([`Target::retire`]): the place may be a copy of the one they were
//!   sent to. A sidecar without a record goes then only right after its video.
//! - **Many copies at once** go in two steps ([`delete_copies`]): the videos, and then what lies beside
//!   those the place says are gone. What needs a look goes as with one copy alone.
//! - **What nobody can tell stays**, and the user hears it ([`Deleted::Video`]). So does what the place
//!   did not delete once the video was gone, after a second try.

use std::collections::{BTreeMap, BTreeSet};

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_cloud::source::LAYOUT_EXTENSION;
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target, TargetError, Whose, there, whose};
use bsp_i18n::{Kept, text};
use bsp_model::ids::ClipId;

/// What lies beside a video, in the order it goes.
const BESIDE: [&str; 4] = [PICTURE, INPUT, LAYOUT_EXTENSION, SIDECAR];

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

/// [`delete_copy`] of each of `copies`, all at the place `line`, in as few calls as it has for them
/// ([`Target::delete_many`]; module doc). One that does not record all of its files, or came in the place
/// of another one, goes by itself.
pub fn delete_copies(
    line: &dyn Target,
    copies: &[(ClipId, CloudCopy)],
) -> Vec<Result<Deleted, TargetError>> {
    let goes_along = |(clip, copy): &(ClipId, CloudCopy)| {
        let is_recorded = copy.left.is_empty() && copy.stored(SIDECAR).is_some();
        is_recorded && line.names(&copy.object, *clip).unwrap_or(false)
    };
    let along: Vec<_> = copies.iter().enumerate().filter(|(_, own)| goes_along(own)).collect();
    let videos: Vec<Recorded> = along.iter().map(|(_, (_, copy))| copy.video()).collect();
    let (mut came_to, mut beside) = (BTreeMap::new(), Vec::new());
    for ((at, (clip, copy)), gone) in along.into_iter().zip(line.delete_many(&videos)) {
        let went = match gone {
            Err(error) if error.is(Problem::Replaced) => Ok(replaced(*clip)),
            Err(error) if !error.is(Problem::Missing) => Err(error),
            Ok(()) | Err(_) => {
                beside.extend(BESIDE.iter().filter_map(|own| Some((at, copy.stored(own)?))));
                Ok(Deleted::Whole)
            }
        };
        came_to.insert(at, went);
    }
    let (named, looked_at) = delete_all_beside(line, beside);
    came_to.extend(named.into_iter().map(|(at, why)| (at, Ok(Deleted::Video(Some(why))))));
    let each = copies.iter().enumerate().map(|(at, (clip, copy))| match came_to.remove(&at) {
        Some(Ok(Deleted::Whole)) if looked_at.contains(&at) => {
            Ok(delete_rest(line, (*clip, copy), true, &|own| line.delete(own)))
        }
        Some(went) => went,
        None => delete_copy(line, *clip, copy),
    });
    each.collect()
}

/// Deletes the files `beside` the videos that are gone, each with the number of its copy; what does not
/// answer is asked twice. The numbers of the copies whose files are still there, with what the place said,
/// and of those that have another one in the place of a file.
fn delete_all_beside(
    line: &dyn Target,
    mut beside: Vec<(usize, Recorded)>,
) -> (BTreeMap<usize, Kept>, BTreeSet<usize>) {
    let (mut named, mut looked_at) = (BTreeMap::new(), BTreeSet::new());
    for is_last in [false, true] {
        if beside.is_empty() {
            break;
        }
        let objects: Vec<Recorded> = beside.iter().map(|(_, own)| own.clone()).collect();
        let mut again = Vec::new();
        for ((at, own), gone) in beside.into_iter().zip(line.delete_many(&objects)) {
            match is_gone(gone) {
                Ok(true) => {}
                Ok(false) => drop(looked_at.insert(at)),
                Err(error) if !is_last && error.class() == ErrorClass::Later => {
                    again.push((at, own));
                }
                Err(error) => drop(named.insert(at, error.what)),
            }
        }
        beside = again;
    }
    (named, looked_at)
}

/// Deletes the copies of `clip` that `copy` came in the place of, each while `copy` is there and held,
/// and takes them off it (module doc). What the place did not delete now stays on it for the
/// next time. An error says why, or that something stays for good because nobody can tell whose it is.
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
    copy.left.retain(|before| {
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
    let delete = |own: &Recorded| if is_asked { line.delete(own) } else { line.retire(own) };
    let says_itself = match delete(&copy.video()) {
        Ok(()) => true,
        Err(error) if error.is(Problem::Missing) => is_asked,
        Err(error) if error.is(Problem::Replaced) => return Ok(replaced(clip)),
        Err(error) => return Err(error),
    };
    Ok(delete_rest(line, (clip, copy), says_itself, &delete))
}

fn replaced(clip: ClipId) -> Deleted {
    tracing::warn!("Another file is where the copy of clip {clip} was; it stays.");
    Deleted::Replaced
}

/// Deletes what lies beside the video of `copy`, which is gone; the sidecar also as what it `says_itself`.
fn delete_rest(
    line: &dyn Target,
    (clip, copy): (ClipId, &CloudCopy),
    says_itself: bool,
    delete: &Delete<'_>,
) -> Deleted {
    let mut is_whole = true;
    for extension in BESIDE {
        let delete = || match delete_beside(line, copy, extension, delete) {
            Ok(false) if says_itself && extension == SIDECAR => {
                delete_sidecar(line, clip, copy, delete)
            }
            is_gone => is_gone,
        };
        let may_pass = |error: &TargetError| error.class() == ErrorClass::Later;
        match delete().or_else(|error| if may_pass(&error) { delete() } else { Err(error) }) {
            Ok(is_gone) => is_whole &= is_gone,
            // The sidecar says whose the others are: it does not go before them.
            Err(error) => return Deleted::Video(Some(error.what)),
        }
    }
    if is_whole { Deleted::Whole } else { Deleted::Video(None) }
}

/// How an object goes: [`Target::delete`] or [`Target::retire`].
pub type Delete<'a> = dyn Fn(&Recorded) -> Result<(), TargetError> + 'a;

/// Deletes the file of `copy` with `extension` beside its video by its record (module doc). Whether
/// nothing is left under its name.
pub fn delete_beside(
    line: &dyn Target,
    copy: &CloudCopy,
    extension: &str,
    delete: &Delete<'_>,
) -> Result<bool, TargetError> {
    if let Some(own) = copy.stored(extension) {
        return is_gone(delete(&own));
    }
    if copy.has_none(extension) {
        return Ok(true);
    }
    // None where the place names its objects and has none of it.
    let Some(object) = copy.sibling(extension) else { return Ok(true) };
    Ok(there(line, &object)?.is_none())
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
