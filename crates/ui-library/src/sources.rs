//! What the page reads and writes through: the data folders, the clock, the picture decoder and
//! the library writes. The app passes the real ones ([`Sources::on_disk`]); tests pass their own.

use std::io;
use std::path::Path;
use std::sync::Arc;

use bsp_decode::stills::{self, StillError};
use bsp_media::{MediaError, RgbaImage};
use bsp_model::clip::tags;
use bsp_model::collection::{Collections, member};
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::collections::{self as on_disk, CollectionWrites};
use bsp_store::library::picture::{self, Moment};
use bsp_store::library::{self, ClipEntry, DeleteOutcome, Trigger};

/// Decodes the frame of a video a clip's picture shows (its [`Moment`]), at most a width wide. The
/// app passes the player's stills (`ui_player::stills`); [`Sources::on_disk`]'s own is the same,
/// `bsp_decode::stills::thumbnail` on the GPU's decoder. Called on a worker thread, only for a clip
/// without a stored picture; a failure says why the clip cannot play, which its card then shows
/// (UW-03).
pub type PictureSource =
    Arc<dyn Fn(&Path, Moment, u32) -> Result<RgbaImage, Unplayable> + Send + Sync>;

/// Why a clip cannot play, in the user's words: its card greys out and says so with the folder to
/// look in. The decoder's own wording names boxes and codes the user cannot act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unplayable {
    /// The video is no longer where its sidecar says.
    Missing,
    /// Windows denied the read.
    Unreadable,
    /// The file ends early: the recording did not finish.
    Incomplete,
    /// The file holds no video in a format the app shows.
    Unsupported,
    /// The decoder could not read the video.
    Damaged,
    /// The graphics card's decoder does not take the clip, or the computer has none Backspin can
    /// use. A clip plays in hardware or not at all, and nothing else makes its picture either.
    /// `sentence` is the decoder's own reason, written for the user
    /// (`bsp_decode::DecodeError::sentence`).
    NoDecoder { sentence: &'static str },
}

impl Unplayable {
    pub fn of(error: &MediaError) -> Self {
        match error {
            MediaError::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => {
                Self::Missing
            }
            MediaError::Io { .. } => Self::Unreadable,
            MediaError::Truncated(_) => Self::Incomplete,
            MediaError::NoVideo | MediaError::Unsupported(_) => Self::Unsupported,
            MediaError::Malformed(_)
            | MediaError::InvalidInput(_)
            | MediaError::TooLarge(_)
            | MediaError::VideoDecoder { .. }
            | MediaError::AudioDecoder(_) => Self::Damaged,
        }
    }

    /// The veil's two or three words: "File missing".
    pub fn headline(self) -> &'static str {
        match self {
            Self::Missing => "File missing",
            Self::Unreadable => "Can't read file",
            Self::Incomplete => "File incomplete",
            Self::Unsupported => "Format not supported",
            Self::Damaged => "Video damaged",
            Self::NoDecoder { .. } => "Can't play",
        }
    }

    /// The reason as a plain sentence, for the card's tooltip and its spoken name.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Missing => "The video file is missing.",
            Self::Unreadable => "Windows denied reading the file; another program may hold it.",
            Self::Incomplete => "The file ends early; its recording did not finish.",
            Self::Unsupported => "The file holds no video in a format Backspin can show.",
            Self::Damaged => "The video could not be decoded.",
            Self::NoDecoder { sentence } => sentence,
        }
    }

    /// What the card shows under the headline: the decoder's own sentence for a clip it does not
    /// take (that is what the user can act on; the folder is one click away under Open folder),
    /// else where the file was looked for or lies ([`Self::place`]).
    pub fn detail(self, folder: &Path) -> String {
        match self {
            Self::NoDecoder { sentence } => sentence.to_owned(),
            _ => self.place(folder),
        }
    }

    /// The line under the headline: where the file was looked for, or where it lies.
    pub fn place(self, folder: &Path) -> String {
        match self {
            Self::Missing => format!("Not found in {}", folder.display()),
            _ => format!("In {}", folder.display()),
        }
    }
}

/// The shipped decoder: the keyframe at the moment, decoded on the GPU (`bsp_decode::stills`); no
/// other decoder makes a picture.
fn decode_picture(video: &Path, moment: Moment, width: u32) -> Result<RgbaImage, Unplayable> {
    stills::thumbnail(video, moment.at, moment.earliest, width).map_err(unplayable)
}

/// Why the card of a clip whose still failed cannot play: a file's fault by its kind, and every
/// answer of the GPU's decoder with that decoder's own sentence.
fn unplayable(error: StillError) -> Unplayable {
    match error {
        StillError::Media(error) => Unplayable::of(&error),
        StillError::Decode(error) => Unplayable::NoDecoder { sentence: error.sentence() },
    }
}

/// Every write the page makes next to a clip: the user's (favourite, tags, rename, delete) and the
/// picture a thumbnail job keeps beside the clip. Called on a worker, one at a time, with the entry
/// as the disk holds it; each returns the entry as the disk holds it afterwards. A shot start
/// refuses them all (`bsp-app` `shot`), so its pictures go to the disk cache.
///
/// A sidecar write also drops the ids of deleted collections the clip still holds, against the
/// collections `known` has (`bsp_model::collection::member::cleaned`): a deleted collection's ids
/// leave a sidecar the next time anything of it is written. `known` is `None` while the definitions
/// are not loaded, or did not load cleanly: then no id is dropped, since the tree that would tell a
/// deleted one is not at hand.
pub trait Writes: Send + Sync {
    fn set_favourite(
        &self,
        entry: &ClipEntry,
        is_favourite: bool,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry>;
    /// The clip's tags, stored in their one spelling (`bsp_model::clip::tags::cleaned`).
    fn set_tags(
        &self,
        entry: &ClipEntry,
        tags: &[String],
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry>;
    fn rename(
        &self,
        entry: &ClipEntry,
        title: &str,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry>;
    /// `trigger` is [`Trigger::OwnerSelection`] for a clip of a selection, whose summary line the
    /// page logged once.
    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome>;
    /// Keeps `jpeg` as the picture beside `video` (`bsp_store::library::picture`).
    fn write_picture(&self, video: &Path, jpeg: &[u8]) -> io::Result<()>;
}

/// The writes of the shipped app: `bsp_store`'s atomic sidecar and picture writes, its rename of
/// the file pair and its delete for good, each with the clip's picture.
pub struct DiskWrites;

impl Writes for DiskWrites {
    /// Only the flag: retention protects a favourite by it, and taking the star back gives the
    /// clip back to retention.
    fn set_favourite(
        &self,
        entry: &ClipEntry,
        is_favourite: bool,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        library::update_sidecar(entry, |sidecar| {
            sidecar.favourite = is_favourite;
            clean(sidecar, known);
        })
    }

    fn set_tags(
        &self,
        entry: &ClipEntry,
        tags: &[String],
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        let tags = tags::cleaned(tags);
        library::update_sidecar(entry, |sidecar| {
            sidecar.tags = tags;
            clean(sidecar, known);
        })
    }

    /// `bsp_store::library::rename` takes no change of its own, so a clip that still holds the id
    /// of a deleted collection has it dropped by a second write, and only then.
    fn rename(
        &self,
        entry: &ClipEntry,
        title: &str,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        let renamed = library::rename(entry, title)?;
        let held = &renamed.sidecar.collections;
        let Some(known) = known.filter(|known| member::cleaned(held, known).len() != held.len())
        else {
            return Ok(renamed);
        };
        library::update_sidecar(&renamed, |sidecar| clean(sidecar, Some(known)))
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Ok(library::delete_clips(std::slice::from_ref(entry), trigger))
    }

    fn write_picture(&self, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        picture::write_picture(video, jpeg).map(drop)
    }
}

/// Drops the ids of deleted collections from `sidecar` (the module doc of [`Writes`]).
fn clean(sidecar: &mut bsp_model::clip::Sidecar, known: Option<&Collections>) {
    if let Some(known) = known {
        sidecar.collections = member::cleaned(&sidecar.collections, known);
    }
}

/// Everything the page reads and writes through.
#[derive(Clone)]
pub struct Sources {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// The local time's offset from UTC in minutes, read at each refresh, so the day headers
    /// follow a time zone or daylight saving change.
    pub utc_offset_minutes: fn() -> i32,
    pub pictures: PictureSource,
    pub writes: Arc<dyn Writes>,
    /// The collections' definitions file and a clip's membership (`bsp_store::collections`); a shot
    /// start refuses them as it refuses [`Self::writes`].
    pub collections: Arc<dyn CollectionWrites>,
}

impl Sources {
    /// The shipped app's sources: the user's folders, the app's clock, Windows' time zone, the
    /// GPU's decoder (`bsp_decode::stills`) and the writes on disk.
    pub fn on_disk(paths: AppPaths, clock: Arc<dyn Clock>) -> Self {
        let collections = Arc::new(on_disk::DiskWrites::new(&paths));
        Self {
            paths,
            clock,
            utc_offset_minutes: ui_base::platform::utc_offset_minutes,
            pictures: Arc::new(decode_picture),
            writes: Arc::new(DiskWrites),
            collections,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};

    use bsp_media::MediaError;
    use bsp_model::time::TimeSpan;
    use bsp_store::library::picture::Moment;

    use super::{Unplayable, decode_picture, unplayable};

    /// A clip the GPU's decoder refuses says so in the refusal's own sentence, not "Video damaged";
    /// no other decoder tries.
    #[test]
    fn a_refusal_of_the_gpu_decoder_is_the_cards_sentence() {
        let refusal = bsp_decode::DecodeError::NoBackend { vendor: 0x1414 };
        let card = unplayable(bsp_decode::stills::StillError::Decode(refusal));
        assert_eq!(card, Unplayable::NoDecoder { sentence: refusal.sentence() });
    }

    #[test]
    fn a_picture_that_fails_says_why_the_clip_cannot_play() {
        let missing = std::env::temp_dir().join("bsp-ui-library-no-such-clip.mp4");
        let start = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
        assert_eq!(decode_picture(&missing, start, 320).err(), Some(Unplayable::Missing));
        let denied = MediaError::Io {
            action: "open",
            path: PathBuf::from(r"D:\Clips\a.mp4"),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        };
        let cases = [
            (denied, Unplayable::Unreadable),
            (MediaError::Truncated("moov"), Unplayable::Incomplete),
            (MediaError::NoVideo, Unplayable::Unsupported),
            (MediaError::VideoDecoder { stage: "send", code: -22 }, Unplayable::Damaged),
        ];
        for (error, expected) in cases {
            assert_eq!(Unplayable::of(&error), expected, "{error}");
        }
        let folder = Path::new(r"D:\Clips\THE FINALS");
        assert_eq!(Unplayable::Missing.place(folder), r"Not found in D:\Clips\THE FINALS");
        assert_eq!(Unplayable::Damaged.place(folder), r"In D:\Clips\THE FINALS");
        assert_eq!(Unplayable::Missing.headline(), "File missing");
    }
}
