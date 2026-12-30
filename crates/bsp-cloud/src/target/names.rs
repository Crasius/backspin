//! The names of objects: one that is given once ([`once`]), which are free in a folder people look into
//! (`free_among`), and whose the sidecar under a name is ([`whose`]) (`super`, A name that is given once;
//! A name that is taken).

use std::sync::atomic::{AtomicU64, Ordering};

use bsp_i18n::text;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, QpcClock};
use ring::rand::{SecureRandom as _, SystemRandom};

use super::{Problem, Recorded, RemoteRef, RemoteStat, Target, TargetError, read_named, there};
use crate::CloudCopy;
use crate::beside::SIDECAR;

/// Names tried for one object (our own), as in the library.
const MOST: u32 = 999;
/// What the mark of a name that is given once begins with. An earlier build gave one of hexadecimal digits
/// alone, made of the time, the process and a count, which says less.
const ONCE: char = 'x';
/// The first digit of that one, from the time those builds ran.
const BEFORE: char = 'a';
/// The largest sidecar that is read to see whose it is (our own).
pub(crate) const LARGEST_SIDECAR: u64 = 16 << 20;

/// An object's name without its extension, and that with its dot.
pub(crate) fn split(name: &str) -> (&str, &str) {
    let file = name.rfind('/').map_or(0, |at| at + 1);
    let dot = name.rfind('.').filter(|at| *at > file);
    dot.and_then(|at| name.split_at_checked(at)).unwrap_or((name, ""))
}

/// `name` with a mark before its extension, in the place of the one it may have: a name nobody ever had
/// and nobody will have (`super`, A name that is given once).
pub fn once(name: &str) -> Result<String, TargetError> {
    let mut id = [0; 8];
    let failed = |_unspecified| {
        TargetError::of_call(Problem::Busy, text!("call.begin"), text!("why.no_random"))
    };
    SystemRandom::new().fill(&mut id).map_err(failed)?;
    let (stem, extension) = split(name);
    let id = u64::from_be_bytes(id);
    Ok(format!("{} ({ONCE}{id:016x}){extension}", unmarked(stem)))
}

/// Whether [`once`] made `name`, or gave its mark to the video it lies beside.
pub fn is_once(name: &str) -> bool {
    marked(split(name).0).is_some_and(|(_, mark)| is_given_once(mark))
}

/// `name` as the clip was called, without the mark of this or of an earlier build: what people see.
pub fn bare(name: &str) -> String {
    let (stem, extension) = split(name);
    format!("{}{extension}", unmarked(stem))
}

/// `stem` without its mark.
fn unmarked(stem: &str) -> &str {
    let is_ours = |mark: &str| is_given_once(mark) || is_id(mark) && mark.starts_with(BEFORE);
    marked(stem).filter(|(_, mark)| is_ours(mark)).map_or(stem, |(own, _)| own)
}

/// What stands before the last ` (..)` that ends `stem`, and what is in it.
fn marked(stem: &str) -> Option<(&str, &str)> {
    let (own, mark) = stem.strip_suffix(')')?.rsplit_once(" (")?;
    let has_name = own.rsplit('/').next().is_some_and(|name| !name.is_empty());
    has_name.then_some((own, mark))
}

/// Whether `mark` is one [`once`] gives.
fn is_given_once(mark: &str) -> bool {
    mark.strip_prefix(ONCE).is_some_and(|id| id.len() == 16 && id.bytes().all(is_hex))
}

const fn is_hex(own: u8) -> bool {
    matches!(own, b'0'..=b'9' | b'a'..=b'f')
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
    (12..=34).contains(&id.len()) && id.bytes().all(is_hex)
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

    /// The name stays readable, and what is given out again gets another mark in the place of its own.
    #[test]
    fn a_name_is_given_once_and_read_without_its_mark() {
        let first = once("p/cs2/Ace (2).mp4").unwrap();
        let again = once(&first).unwrap();
        for own in [&first, &again] {
            assert!(own.starts_with("p/cs2/Ace (2) (x") && own.ends_with(").mp4"), "{own}");
            assert_eq!(own.len(), "p/cs2/Ace (2) (x0123456789abcdef).mp4".len(), "{own}");
            assert!(is_once(own) && is_once(&own.replace("mp4", "json")), "{own}");
            assert_eq!(bare(own), "p/cs2/Ace (2).mp4");
        }
        assert_ne!(first, again);
        let clip = |mark: &str| format!("cs2/Ace ({mark}).mp4");
        let before = clip("a2c5baa80014e7c0");
        assert_eq!((is_once(&before), bare(&before)), (false, "cs2/Ace.mp4".to_owned()));
        for own in [
            "2",
            "202612301530",
            "x012",
            "x0123456789abcdeF",
            "x0123456789abcdef0",
            "y0123456789abcdef",
        ] {
            let named = clip(own);
            assert_eq!((is_once(&named), bare(&named)), (false, named.clone()));
        }
        let alone = "cs2/ (x0123456789abcdef).mp4";
        assert_eq!((is_once(alone), bare(alone)), (false, alone.to_owned()), "no name is left");
        assert!(!is_once("a (x0123456789abcdef)/clip.mp4"), "a folder's");
    }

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
