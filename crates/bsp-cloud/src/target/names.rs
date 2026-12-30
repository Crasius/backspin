//! Which names are free at a target (`free_among`, `own`), and whose the sidecar under one is
//! ([`whose`]) (`super`, A name that is taken).

use std::sync::atomic::{AtomicU64, Ordering};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, QpcClock};

use super::{Problem, Recorded, RemoteRef, RemoteStat, Target, TargetError, read_named, there};
use crate::CloudCopy;
use crate::beside::SIDECAR;

/// Names tried for one object (our own), as in the library.
const MOST: u32 = 999;
/// The largest sidecar that is read to see whose it is (our own).
pub(crate) const LARGEST_SIDECAR: u64 = 16 << 20;

/// An object's name without its extension, and that with its dot.
pub(crate) fn split(name: &str) -> (&str, &str) {
    let file = name.rfind('/').map_or(0, |at| at + 1);
    let dot = name.rfind('.').filter(|at| *at > file);
    dot.and_then(|at| name.split_at_checked(at)).unwrap_or((name, ""))
}

/// The first of `name` and it with ` (2)`, ` (3)`, .. whose part before the extension `is_taken` by
/// nothing.
pub(crate) fn free_among(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let (stem, extension) = split(name);
    let numbered = (2..=MOST).map(|n| format!("{stem} ({n})"));
    let free = std::iter::once(stem.to_owned()).chain(numbered).find(|stem| !is_taken(stem));
    free.map_or_else(|| own(name), |stem| format!("{stem}{extension}"))
}

/// `name` with a mark that nobody else gives.
pub(crate) fn own(name: &str) -> String {
    let (stem, extension) = split(name);
    format!("{stem} ({}){extension}", new_id())
}

/// An id no other call and no other program gives: the time, the process and a count (our own).
pub(crate) fn new_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let millis = QpcClock.wall_now().as_unix_millis();
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}{:x}{count:x}", millis & 0xff_ffff_ffff, std::process::id())
}

/// Whether `id` is one that [`new_id`] gives, here or on another PC: the time has ten digits until 2039,
/// the process one to eight and the count one to sixteen.
pub(crate) fn is_id(id: &str) -> bool {
    (12..=34).contains(&id.len()) && id.bytes().all(|own| matches!(own, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whose the sidecar is that lies beside a clip's video ([`whose`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// There is none.
    Nobodys,
    /// The clip's, as it lies there now.
    Clips(RemoteStat),
    /// Somebody else's, or nobody can tell.
    Others,
}

/// Whose the sidecar beside the video of `copy` is, which is `video` or gone. What the copy records of it
/// decides nothing here: it is of a build that recorded nothing, or another PC with the same clip replaced
/// it since. It is the clip's when it names the clip and no other video has the name. Any other file
/// beside a video does not say whose it is, and nothing is concluded from what lies beside it.
pub fn whose(
    line: &dyn Target,
    clip: ClipId,
    (copy, video): (&CloudCopy, Option<&Recorded>),
) -> Result<Whose, TargetError> {
    let Some(object) = copy.sibling(SIDECAR) else { return Ok(Whose::Nobodys) };
    let Some((stat, bytes)) = read_named(line, &object, LARGEST_SIDECAR)? else {
        // There is none, or it is no sidecar by its length.
        let is_none = there(line, &object)?.is_none();
        return Ok(if is_none { Whose::Nobodys } else { Whose::Others });
    };
    let is_clips = serde_json::from_slice::<Sidecar>(&bytes).is_ok_and(|own| own.id == clip);
    if !is_clips || !is_free_for(line, &copy.object, video)? {
        return Ok(Whose::Others);
    }
    Ok(Whose::Clips(stat))
}

/// Whether nothing lies under the name `object`, or `video`, which was recorded there. It is asked for as
/// it was recorded: only then does a share name its bytes the same way, and say so without a doubt.
fn is_free_for(
    line: &dyn Target,
    object: &str,
    video: Option<&Recorded>,
) -> Result<bool, TargetError> {
    let Some(video) = video else { return Ok(there(line, object)?.is_none()) };
    match line.stat(&RemoteRef::of(video)) {
        Ok(now) => Ok(video.stat.matches(&now)),
        Err(error) if error.is(Problem::Missing) => Ok(true),
        Err(error) if error.is(Problem::Replaced) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_free_when_nothing_lies_under_it_with_any_extension() {
        let free = |name: &str, lying: &[&str]| {
            free_among(name, |stem| lying.iter().any(|own| own.starts_with(&format!("{stem}."))))
        };
        assert_eq!(free("p/cs2/a.b.mp4", &["p/cs2/a.b c.mp4"]), "p/cs2/a.b.mp4");
        assert_eq!(free("cs2/a.mp4", &["cs2/a.json"]), "cs2/a (2).mp4");
        assert_eq!(free("cs2/a.mp4", &["cs2/a.jpg", "cs2/a (2).mp4"]), "cs2/a (3).mp4");
        assert_eq!(free("v1.2/a", &[]), "v1.2/a", "no extension");
        let (first, second) = (own("cs2/a.mp4"), own("cs2/a.mp4"));
        assert!(first.starts_with("cs2/a (") && first.ends_with(").mp4"), "{first}");
        assert_ne!(first, second);
        let everything = free_among("a.mp4", |_| true);
        assert!(everything.starts_with("a (") && everything.len() > "a (999).mp4".len());
    }
}
