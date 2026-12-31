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
//! - **A copy that leaves in a move** goes by its records alone ([`delete_recorded`]), the sidecar too, also
//!   beside a name that was given once: nobody asked for the files of another PC, and what that one wrote is
//!   not at the other place yet. It goes though it may be another PC's only one: the user asked for the
//!   move, and the clip is at the other place. What it came in the place of never went there, so of those
//!   only the ones go that would go by themselves, and whatever comes of the copy, whoever deletes hears which
//!   of them are still there ([`Answer`]). Many copies go in three steps ([`delete_copies`]): the
//!   videos, then what lies beside those the place says are gone, then the sidecars of those that left
//!   nothing else.
//! - **An upload that nobody recorded** is taken back ([`take_back`]) as the very objects it made. What it only
//!   found there and counted as sent (`bsp_cloud::transfer`, `small`) is somebody else's.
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

/// What the delete of a copy that left in a move came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub came_to: Deleted,
    /// The copies it came in the place of that are still there.
    pub left: Vec<CloudCopy>,
}

/// Who wants a copy gone (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// The user, who asked for this very delete.
    User,
    /// A move, after the clip went to another place.
    Move,
    /// Nobody: another one came in its place.
    Itself,
    /// Whoever sent it a moment ago and could not record it.
    Sender,
}

impl By {
    /// Whether nothing goes but what the copy records.
    const fn goes_by_records(self) -> bool {
        matches!(self, Self::Move | Self::Sender)
    }
}

/// Deletes `copy` of `clip` at the place `line`, and first the copies it came in the place of (module
/// doc). An error is one before anything of the copy itself was deleted.
pub fn delete_copy(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
) -> Result<Deleted, TargetError> {
    delete_all(line, (clip, copy), By::User).map(|answer| answer.came_to)
}

/// The same for a clip that left in a move: nothing goes but the objects `copy` records (module doc).
pub fn delete_recorded(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
) -> Result<Answer, TargetError> {
    delete_all(line, (clip, copy), By::Move)
}

/// Deletes what an upload of `clip` just made of `copy`, which nobody recorded (module doc). What `copy`
/// came in the place of stays.
pub fn take_back(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
) -> Result<Deleted, TargetError> {
    delete_one(line, clip, copy, By::Sender)
}

fn delete_all(
    line: &dyn Target,
    (clip, copy): (ClipId, &CloudCopy),
    by: By,
) -> Result<Answer, TargetError> {
    let mut all_of_it = copy.clone();
    // The new one goes too, so nobody has to ask for it.
    let is_whole = match delete_before(line, clip, &mut all_of_it, (by, None)) {
        Err(error) if !all_of_it.left.is_empty() => return Err(error),
        left => left.is_ok(),
    };
    let came_to = match delete_one(line, clip, copy, by)? {
        // The copy names them for the day the user deletes the clip there.
        Deleted::Whole if !all_of_it.left.is_empty() => {
            Deleted::Video(Some(text!("deletes.left_stays").into()))
        }
        Deleted::Whole if !is_whole => Deleted::Video(None),
        came_to => came_to,
    };
    Ok(Answer { came_to, left: all_of_it.left })
}

/// [`delete_recorded`] of each of `copies`, all at the place `line`, in as few calls as it has for them
/// ([`Target::delete_many`]; module doc). One that does not record all of its files, came in the place of
/// another one, was found under a name that others may have too, or has a file with a name that was given once
/// and no version, has to be looked at first and goes by itself.
pub fn delete_copies(
    line: &dyn Target,
    copies: &[(ClipId, CloudCopy)],
) -> Vec<Result<Answer, TargetError>> {
    // Whatever lies there now is not taken for it.
    let is_sure = |own: Recorded| own.stat.version.is_some() || !line.is_once(&own.object);
    let goes_along = |(clip, copy): &(ClipId, CloudCopy)| {
        let is_recorded = copy.left.is_empty() && copy.stored(SIDECAR).is_some();
        let mut beside = BESIDE.iter().filter_map(|own| copy.stored(own));
        let is_sure = is_sure(copy.video()) && beside.all(is_sure) && !is_found(line, copy);
        is_recorded && is_sure && line.names(&copy.object, *clip).unwrap_or(false)
    };
    let along: Vec<_> = copies.iter().enumerate().filter(|(_, own)| goes_along(own)).collect();
    let videos: Vec<Recorded> = along.iter().map(|(_, (_, copy))| copy.video()).collect();
    let (mut came_to, mut gone) = (BTreeMap::new(), Vec::new());
    for ((at, (clip, copy)), went) in along.into_iter().zip(line.delete_many(&videos)) {
        let went = match went {
            Err(error) if error.is(Problem::Replaced) => Ok(replaced(*clip)),
            Err(error) if !error.is(Problem::Missing) => Err(error),
            Ok(()) | Err(_) => {
                gone.push((at, copy));
                Ok(Deleted::Whole)
            }
        };
        came_to.insert(at, went);
    }
    let of_all = |gone: &[(usize, &CloudCopy)], extensions: &[&str]| {
        let files = gone.iter().flat_map(|(at, copy)| {
            extensions.iter().filter_map(|own| Some((*at, copy.stored(own)?)))
        });
        files.collect::<Vec<_>>()
    };
    let (first, last) = BESIDE.split_at(BESIDE.len() - 1);
    let (mut named, mut others) = delete_all_beside(line, of_all(&gone, first));
    // The sidecar says whose the others are: it does not go before them.
    gone.retain(|(at, _)| !named.contains_key(at));
    let (sidecars, replaced) = delete_all_beside(line, of_all(&gone, last));
    named.extend(sidecars);
    others.extend(replaced);
    came_to.extend(others.into_iter().map(|at| (at, Ok(Deleted::Video(None)))));
    came_to.extend(named.into_iter().map(|(at, why)| (at, Ok(Deleted::Video(Some(why))))));
    let each = copies.iter().enumerate().map(|(at, (clip, copy))| match came_to.remove(&at) {
        // None of these came in the place of another one.
        Some(went) => went.map(|came_to| Answer { came_to, left: Vec::new() }),
        None => delete_recorded(line, *clip, copy),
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
    let (mut named, mut others) = (BTreeMap::new(), BTreeSet::new());
    for is_last in [false, true] {
        if beside.is_empty() {
            break;
        }
        let objects: Vec<Recorded> = beside.iter().map(|(_, own)| own.clone()).collect();
        let mut again = Vec::new();
        for ((at, own), gone) in beside.into_iter().zip(line.delete_many(&objects)) {
            match is_gone(gone) {
                Ok(true) => {}
                Ok(false) => drop(others.insert(at)),
                Err(error) if !is_last && error.class() == ErrorClass::Later => {
                    again.push((at, own));
                }
                Err(error) => drop(named.insert(at, error.what)),
            }
        }
        beside = again;
    }
    (named, others)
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
    delete_before(line, clip, copy, (By::Itself, Some(&own)))
}

/// [`delete_left`] for the one who wants it gone, each while `now` is there and held; `None` when that one
/// goes too.
fn delete_before(
    line: &dyn Target,
    clip: ClipId,
    copy: &mut CloudCopy,
    (by, now): (By, Option<&Recorded>),
) -> Result<(), TargetError> {
    let mut came_to = Ok(());
    let name = copy.object.clone();
    let look = || match now.map(|own| line.hold(own)).transpose()? {
        Some(None) => Err(TargetError::new(Problem::Rejected, text!("deletes.new_one_gone"))),
        held => Ok(held.flatten()),
    };
    copy.left.retain_mut(|before| {
        if by != By::User && (before.objects.stays || !line.retires(&before.object)) {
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
        let error = match delete_one(line, clip, before, By::Itself) {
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

/// [`delete_all`] of the copy alone.
fn delete_one(
    line: &dyn Target,
    clip: ClipId,
    copy: &CloudCopy,
    by: By,
) -> Result<Deleted, TargetError> {
    if !line.names(&copy.object, clip)? {
        return Err(TargetError::new(Problem::Rejected, text!("deletes.not_named")));
    }
    if is_found(line, copy) && !is_still_named(line, clip, copy)? {
        tracing::warn!("Nothing says that the video of clip {clip} there is the clip's; it stays.");
        return Ok(Deleted::Replaced);
    }
    let is_asked_for = matches!(by, By::User | By::Move);
    let delete = |own: &Recorded| if is_asked_for { line.delete(own) } else { line.retire(own) };
    let says_itself = match delete(&copy.video()) {
        Ok(()) => !by.goes_by_records(),
        Err(error) if error.is(Problem::Missing) => by == By::User,
        Err(error) if error.is(Problem::Replaced) => return Ok(replaced(clip)),
        Err(error) => return Err(error),
    };
    Ok(delete_rest(line, (clip, copy), (by, says_itself), &delete))
}

fn replaced(clip: ClipId) -> Deleted {
    tracing::warn!("Another file is where the copy of clip {clip} was; it stays.");
    Deleted::Replaced
}

/// Deletes what lies beside the video of `copy`, which is gone; the sidecar also as what it `says_itself`.
fn delete_rest(
    line: &dyn Target,
    (clip, copy): (ClipId, &CloudCopy),
    (by, says_itself): (By, bool),
    delete: &Delete<'_>,
) -> Deleted {
    let goes = if by.goes_by_records() { delete_own } else { delete_beside };
    let mut is_whole = true;
    for extension in BESIDE {
        let delete = || match goes(line, copy, extension, delete) {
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

/// The same by the record of the file alone. One without a record stays, and what lies there is nobody's. A
/// file whose name was given once goes with whatever lies there ([`Target::delete`]), so it is looked at
/// first where no version tells it from one that came since.
fn delete_own(
    line: &dyn Target,
    copy: &CloudCopy,
    extension: &str,
    delete: &Delete<'_>,
) -> Result<bool, TargetError> {
    if let Some(own) = copy.stored(extension) {
        if own.stat.version.is_none() && line.is_once(&own.object) && !line.names_objects() {
            match there(line, &own.object)? {
                None => return Ok(true),
                Some(now) if !own.stat.matches(&now) => return Ok(false),
                Some(_its_own) => {}
            }
        }
        return is_gone(delete(&own));
    }
    // None where the place names its objects and has none of it.
    let object = copy.sibling(extension).filter(|_| !copy.has_none(extension));
    object.map_or(Ok(true), |object| Ok(there(line, &object)?.is_none()))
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
