//! A word at a place for the user's other PCs: a small file right under the target's folder that says that
//! something is under way there. It is a courtesy and never a proof: another PC may not look, a file may stay
//! behind, and nothing is ever deleted because of one.
//!
//! When a word was written is the place's own time, and so is that of every other one beside it
//! ([`Target::words`]), so the clocks of the PCs need not agree.

use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::{ObjectPlan, Over, Piece, Problem, Recorded, RemoteStat, Target, TargetError};
use crate::verify::Md5;

/// A word that lies at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its name under the target's folder, and its full name there.
    pub name: String,
    pub object: String,
    /// When the place got it, by its own clock.
    pub written: WallTime,
}

/// Puts `text` under `name` at `target`, in the place of `before`, which was there; what lies there now.
pub fn write(
    target: &dyn Target,
    (name, text): (&str, &str),
    before: Option<&Recorded>,
) -> Result<Recorded, TargetError> {
    let (len, md5) = (text.len() as u64, Md5::of(text.as_bytes()));
    let size = ByteSize::from_bytes(len);
    let plan = ObjectPlan {
        name: name.to_owned(),
        is_full_name: false,
        size,
        part_size: size,
        checksum: false,
        over: before.map(|own| Over::One(own.stat.clone())),
    };
    let session = target.begin(&plan, None)?;
    let mut body = text.as_bytes();
    let piece =
        Piece { number: 1, len, md5: Some(md5), crc64nvme: None, body: &mut body, cut: None };
    let sent = target.send(&session, piece)?;
    let made = target.finish(&session, &[sent], None)?;
    let (etag, version) = (made.etag.unwrap_or_default(), made.version);
    let stat = RemoteStat { size, etag, version, ..RemoteStat::default() };
    // A place that keeps versions would keep them all.
    if let Some(before) = before.filter(|own| own.stat.version.is_some())
        && let Err(error) = target.delete(before)
        && !matches!(error.problem, Problem::Missing | Problem::Replaced)
    {
        tracing::debug!("An older word stays: {error}");
    }
    Ok(Recorded { object: made.object, stat })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::share::ShareTarget;
    use crate::transfer::test_support::Bench;

    /// On a share a word is a file in its folder with the time of the computer it lies on; it takes the place
    /// of the one before, and nothing else there is one.
    #[test]
    fn a_word_on_a_share_is_one_file_with_its_time() {
        let bench = Bench::new("word-share");
        let folder = bench.path("clips");
        std::fs::create_dir_all(folder.join("cs2")).unwrap();
        std::fs::write(folder.join("cs2/backspin-move-0.json"), b"{}").unwrap();
        std::fs::write(folder.join("notes.txt"), b"theirs").unwrap();
        let share = ShareTarget::new(&folder.display().to_string(), None).unwrap();
        assert_eq!(share.words("backspin-").unwrap(), []);
        let first = write(&share, ("backspin-move-1.json", "one"), None).unwrap();
        let second = write(&share, ("backspin-move-1.json", "two"), Some(&first)).unwrap();
        let words = share.words("backspin-").unwrap();
        let file = folder.join("backspin-move-1.json");
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        let written = bsp_store::library::wall_time(written);
        let object = "backspin-move-1.json".to_owned();
        assert_eq!(words, [Word { name: object.clone(), object, written }]);
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        share.delete(&second).unwrap();
        assert_eq!(share.words("backspin-").unwrap(), []);
    }
}
