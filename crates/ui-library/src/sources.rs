//! What the page reads and writes through: the data folders, the clock, the picture decoder and
//! the library writes. The app passes the real ones ([`Sources::on_disk`]); tests pass their own.

use std::io;
use std::path::Path;
use std::sync::Arc;

use bsp_decode::DecodeError;
use bsp_decode::stills::{self, StillError};
use bsp_i18n::t;
use bsp_media::{MediaError, RgbaImage};
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// The decoder's own error says why, in a sentence written for the user
    /// ([`DecodeError::sentence`]).
    NoDecoder(DecodeError),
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
            | MediaError::AudioDecoder(_) => Self::Damaged,
        }
    }

    /// The veil's two or three words: "File missing".
    pub fn headline(self) -> &'static str {
        match self {
            Self::Missing => t!("unplayable.missing"),
            Self::Unreadable => t!("unplayable.unreadable"),
            Self::Incomplete => t!("unplayable.incomplete"),
            Self::Unsupported => t!("unplayable.unsupported"),
            Self::Damaged => t!("unplayable.damaged"),
            Self::NoDecoder(_) => t!("unplayable.no_decoder"),
        }
    }

    /// The reason as a plain sentence, for the card's tooltip and its spoken name.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Missing => t!("unplayable.missing_why"),
            Self::Unreadable => t!("unplayable.unreadable_why"),
            Self::Incomplete => t!("unplayable.incomplete_why"),
            Self::Unsupported => t!("unplayable.unsupported_why"),
            Self::Damaged => t!("unplayable.damaged_why"),
            Self::NoDecoder(error) => error.sentence(),
        }
    }

    /// What the card shows under the headline: the decoder's own sentence for a clip it does not
    /// take (that is what the user can act on; the folder is one click away under Open folder),
    /// else where the file was looked for or lies ([`Self::place`]).
    pub fn detail(self, folder: &Path) -> String {
        match self {
            Self::NoDecoder(error) => error.sentence().to_owned(),
            _ => self.place(folder),
        }
    }

    /// The line under the headline: where the file was looked for, or where it lies.
    pub fn place(self, folder: &Path) -> String {
        match self {
            Self::Missing => t!("unplayable.not_found_in", folder = folder.display().to_string()),
            _ => t!("unplayable.lies_in", folder = folder.display().to_string()),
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
        StillError::Decode(error) => Unplayable::NoDecoder(error),
    }
}

/// Every write the page makes next to a clip: the user's (favourite, rename, delete) and the
/// picture a thumbnail job keeps beside the clip. Called on a worker, one at a time, with the entry
/// as the disk holds it; each returns the entry as the disk holds it afterwards. A shot start
/// refuses them all (`bsp-app` `shot`), so its pictures go to the disk cache.
pub trait Writes: Send + Sync {
    fn set_favourite(&self, entry: &ClipEntry, is_favourite: bool) -> io::Result<ClipEntry>;
    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry>;
    /// Deletes the files the clip of `entry` had when the user saw it. `trigger` is
    /// [`Trigger::OwnerSelection`] for a clip of a selection, whose summary line the page logged once.
    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome>;
    /// Keeps `jpeg` as the picture of `clip` beside its `video` (`bsp_store::library::picture`).
    fn write_picture(&self, clip: ClipId, video: &Path, jpeg: &[u8]) -> io::Result<()>;
}

/// The writes of the shipped app: `bsp_store`'s atomic sidecar and picture writes, its rename of
/// the file pair and its delete for good, each with the clip's picture. The library hears of each.
pub struct DiskWrites {
    pub library: Arc<Catalogue>,
}

impl Writes for DiskWrites {
    /// Only the flag: retention protects a favourite by it, and taking the star back gives the
    /// clip back to retention.
    fn set_favourite(&self, entry: &ClipEntry, is_favourite: bool) -> io::Result<ClipEntry> {
        library::update_sidecar(&self.library, entry, |sidecar| sidecar.favourite = is_favourite)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        library::rename(&self.library, entry, title)
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Ok(library::delete_clips(&self.library, std::slice::from_ref(entry), trigger))
    }

    fn write_picture(&self, clip: ClipId, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        picture::write_picture(&self.library, clip, video, jpeg).map(drop)
    }
}

/// Everything the page reads and writes through.
#[derive(Clone)]
pub struct Sources {
    pub paths: AppPaths,
    /// The app's hold of the library.
    pub library: Arc<Catalogue>,
    pub clock: Arc<dyn Clock>,
    /// The local time's offset from UTC in minutes, read at each refresh, so the day headers
    /// follow a time zone or daylight saving change.
    pub utc_offset_minutes: fn() -> i32,
    pub pictures: PictureSource,
    pub writes: Arc<dyn Writes>,
}

impl Sources {
    /// The shipped app's sources: the user's folders, the app's clock, Windows' time zone, the
    /// GPU's decoder (`bsp_decode::stills`) and the writes on disk.
    pub fn on_disk(paths: AppPaths, clock: Arc<dyn Clock>) -> Self {
        let library = Catalogue::of(&paths);
        Self {
            paths,
            library: Arc::clone(&library),
            clock,
            utc_offset_minutes: ui_base::platform::utc_offset_minutes,
            pictures: Arc::new(decode_picture),
            writes: Arc::new(DiskWrites { library }),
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

    use super::{Unplayable, decode_picture};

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
            (MediaError::Malformed("AV1 frame header"), Unplayable::Damaged),
        ];
        for (error, expected) in cases {
            assert_eq!(Unplayable::of(&error), expected, "{error}");
        }
        let folder = Path::new(r"D:\Clips\THE FINALS");
        assert_eq!(Unplayable::Missing.place(folder), r"Not found in D:\Clips\THE FINALS");
        assert_eq!(Unplayable::Damaged.place(folder), r"In D:\Clips\THE FINALS");
    }
}
