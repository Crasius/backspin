//! A clip's picture: the JPEG its card shows, stored next to its video as `<stem>.jpg` (rule
//! `desktop`, Clip library), so the library reads a file instead of decoding the video.
//!
//! - **Who writes it.** The app, once, for a clip that has none or whose picture is stale: a new
//!   clip on its card's first view, an old clip, a video cut or rewritten since, a trim the
//!   editor saved. The recorder writes none: it decodes no video. The cloud add-on
//!   writes one that is missing or stale before a clip's video goes up or leaves this PC: once
//!   the clip is only on its copy, nothing decodes it for a picture. All go through
//!   [`write_picture`], an atomic write ([`crate::atomic`]) for the clip it was made of as it is
//!   now: the clip may have another name by then, and another one its old name. What is made with a
//!   picture of its own gets it before it is a clip ([`write_first`]).
//! - **What it shows.** The frame at the clip's [`Moment`]: its first event, else a third in, so
//!   a recording shows play rather than a loading screen. The graphics card's decoder takes the
//!   keyframe at or before that moment (`bsp_decode::stills::thumbnail`). The moment is
//!   one of the whole file: a trim is saved by cutting a file, so the in and out points
//!   an older version kept in a sidecar cut nothing and move no picture.
//! - **Stale or not.** The JPEG carries a comment segment (`COM`, ISO/IEC 10918-1, B.2.4.5)
//!   with its [`Stamp`]: the moment it shows and the video's size in bytes. A stored picture
//!   whose stamp differs from the clip's own is stale and is made again; a rename or a moved
//!   folder changes neither, a cut or rewritten video changes the size. Other programs skip the
//!   comment.
//! - **Size.** [`PICTURE_WIDTH`] 816 pixels wide: the grid's widest card is just under 544 pt (one
//!   column, below two cards of 260 pt and their 24 pt gap), 816 px at 150 %. At
//!   [`PICTURE_QUALITY`] 0.7 such a picture of 1440p footage measured 23 to 56 KB (6 KB for a dark
//!   frame; 0.8 gave up to 71 KB). Smaller cards get it scaled down on decode ([`decode`]).
//! - **Format.** Baseline JPEG through the Windows Imaging Component (`platform::jpeg`), so no
//!   program that links this crate links an image codec.
//! - **Its lifetime.** A rename takes it along with the pair ([`super::rename`]), a delete
//!   deletes it with the clip ([`super::delete_clips`]); it never decides whether a clip exists.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;

use super::ClipEntry;
use super::catalogue::Catalogue;
use super::lock::ClipLock;
use super::proven::read_own;
use crate::{at_path, atomic, platform};

/// The extension of a stored picture, without the dot.
pub(super) const EXTENSION: &str = "jpg";
/// The stored picture's width in pixels (module doc, Size).
pub const PICTURE_WIDTH: u32 = 816;
/// The JPEG quality of a stored picture, 0 to 1 (WIC's `ImageQuality`; module doc, Size).
pub const PICTURE_QUALITY: f32 = 0.7;
/// The start of the comment that carries the stamp; a new layout takes the next number. It is
/// data in every stored picture, never renamed with the product: a changed tag makes every
/// picture a library holds stale (a test pins it).
const STAMP_TAG: &str = "backspin picture 1";
/// The JPEG markers the stamp's reader walks (ISO/IEC 10918-1, Table B.1).
const SOI: u8 = 0xD8;
const APP0: u8 = 0xE0;
const COM: u8 = 0xFE;
const SOS: u8 = 0xDA;
const EOI: u8 = 0xD9;

/// The moment a clip's picture shows (module doc, What it shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moment {
    /// From the clip's first presented frame.
    pub at: TimeSpan,
    /// The earliest presentation time the picture may show: a keyframe presented before it
    /// gives way to the exact frame. [`moment`] always says the clip's first frame; the field
    /// stays because the stamp of every stored picture carries it.
    pub earliest: TimeSpan,
}

/// The moment of `sidecar`'s picture: the file's first event, else a third into it. A trim an
/// older version kept in the sidecar counts for nothing (module doc, What it shows).
pub fn moment(sidecar: &Sidecar) -> Moment {
    let start = TimeSpan::ZERO;
    let end = sidecar.duration.max(start);
    let third = TimeSpan::from_hns(end.as_hns() / 3);
    let inside = sidecar.markers.iter().map(|m| m.at).filter(|at| (start..=end).contains(at));
    Moment { at: inside.min().unwrap_or(third), earliest: start }
}

/// What a stored picture was made for (module doc, Stale or not).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub moment: Moment,
    pub video_bytes: u64,
}

impl Stamp {
    /// The stamp `entry`'s picture must carry.
    pub fn of(entry: &ClipEntry) -> Self {
        Self { moment: moment(&entry.sidecar), video_bytes: entry.size.as_bytes() }
    }

    fn comment(self) -> String {
        format!(
            "{STAMP_TAG} at={} earliest={} bytes={}",
            self.moment.at.as_hns(),
            self.moment.earliest.as_hns(),
            self.video_bytes
        )
    }

    fn parse(comment: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(comment).ok()?.strip_prefix(STAMP_TAG)?;
        let mut fields = text.split_whitespace();
        let mut field = |name: &str| -> Option<i64> {
            fields.next()?.strip_prefix(name)?.strip_prefix('=')?.parse().ok()
        };
        let at = TimeSpan::from_hns(field("at")?);
        let earliest = TimeSpan::from_hns(field("earliest")?);
        let video_bytes = u64::try_from(field("bytes")?).ok()?;
        Some(Self { moment: Moment { at, earliest }, video_bytes })
    }
}

/// Decoded picture pixels: 8-bit RGBA, rows top to bottom without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Where the picture of the clip whose video is `video_path` lies: `<stem>.jpg` beside it.
pub fn picture_path(video_path: &Path) -> PathBuf {
    video_path.with_extension(EXTENSION)
}

/// `rgba` (`width` x `height`) as a stored picture's JPEG carrying `stamp`.
pub fn encode(width: u32, height: u32, rgba: &[u8], stamp: Stamp) -> io::Result<Vec<u8>> {
    let jpeg = platform::encode_jpeg(width, height, rgba, PICTURE_QUALITY)?;
    with_comment(&jpeg, &stamp.comment())
}

/// The pixels of a JPEG, scaled down to at most `max_width` wide.
pub fn decode(jpeg: &[u8], max_width: u32) -> io::Result<Picture> {
    let platform::Rgba { width, height, pixels } = platform::decode_jpeg(jpeg, max_width)?;
    Ok(Picture { width, height, pixels })
}

/// The width and height a picture's file says it has, before any of it is decoded.
pub fn size(picture: &[u8]) -> io::Result<(u32, u32)> {
    platform::size_of_picture(picture)
}

/// The stamp a JPEG carries; `None` for a JPEG of another program or a damaged one.
pub fn stamp_of(jpeg: &[u8]) -> Option<Stamp> {
    segments(jpeg).find(|(marker, _)| *marker == COM).and_then(|(_, body)| Stamp::parse(body))
}

/// Writes `jpeg` as the picture of the clip `clip`, whose video is at `video_path`, atomically, and
/// returns its path. Under the clip's lock the files there must be the clip's and `jpeg` must carry the
/// stamp the clip has now, or nothing is written (module doc).
pub fn write_picture(
    library: &Catalogue,
    clip: ClipId,
    video_path: &Path,
    jpeg: &[u8],
) -> io::Result<PathBuf> {
    let _lock = ClipLock::take(clip)?;
    let sidecar = read_own(clip, video_path)?;
    let video_bytes = fs::metadata(video_path).map_err(|error| at_path(error, video_path))?.len();
    if stamp_of(jpeg) != Some(Stamp { moment: moment(&sidecar), video_bytes }) {
        return Err(io::Error::other("the clip changed since its picture was made"));
    }
    let path = picture_path(video_path);
    atomic::write(&path, jpeg)?;
    library.step(&[video_path]);
    Ok(path)
}

/// Writes `jpeg` beside the new video at `video_path`, which gets its sidecar next. The caller holds the
/// clip's name ([`super::ClipName`]), so no other picture is there.
pub fn write_first(video_path: &Path, jpeg: &[u8]) -> io::Result<()> {
    atomic::write_new(&picture_path(video_path), jpeg)
}

/// Logs that the picture of clip `id`, whose video is `video_path`, was made for `by` to carry
/// `stamp`: why (the stored one was missing, stale or did not decode) and how long the decode
/// took. Call it before the new picture is written: it reads the old one.
pub fn log_made(id: ClipId, video_path: &Path, stamp: Stamp, by: &str, decode: TimeSpan) {
    let why = match fs::read(picture_path(video_path)) {
        Err(_) => "it had none",
        Ok(jpeg) if stamp_of(&jpeg) != Some(stamp) => "its picture was stale",
        Ok(_) => "its picture did not decode",
    };
    let ms = decode.as_millis();
    tracing::info!("Made the picture of clip {id} for {by}: {why}; the decode took {ms} ms.");
}

/// The stored picture of `video_path` when it carries `stamp`; `None` when there is none, it
/// is stale or it cannot be read.
pub fn read_stored(video_path: &Path, stamp: Stamp) -> Option<Vec<u8>> {
    let jpeg = fs::read(picture_path(video_path)).ok()?;
    (stamp_of(&jpeg) == Some(stamp)).then_some(jpeg)
}

/// `jpeg` with a comment segment after its SOI and JFIF header.
fn with_comment(jpeg: &[u8], comment: &str) -> io::Result<Vec<u8>> {
    let malformed =
        || io::Error::new(io::ErrorKind::InvalidData, "the encoder's JPEG is malformed");
    if jpeg.get(..2) != Some(&[0xFF, SOI][..]) {
        return Err(malformed());
    }
    let after_jfif = segments(jpeg)
        .next()
        .filter(|(marker, _)| *marker == APP0)
        .map_or(2, |(_, body)| 2 + 4 + body.len());
    let length = u16::try_from(comment.len() + 2).map_err(|_| malformed())?;
    let (head, tail) = jpeg.split_at_checked(after_jfif).ok_or_else(malformed)?;
    let mut out = Vec::with_capacity(jpeg.len() + comment.len() + 4);
    out.extend_from_slice(head);
    out.extend_from_slice(&[0xFF, COM]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(comment.as_bytes());
    out.extend_from_slice(tail);
    Ok(out)
}

/// The marker segments after SOI up to the scan: each marker with its body (length excluded).
fn segments(jpeg: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = if jpeg.get(..2) == Some(&[0xFF, SOI][..]) { 2 } else { jpeg.len() };
    std::iter::from_fn(move || {
        let [0xFF, marker, high, low] = *jpeg.get(at..at + 4)? else { return None };
        if marker == SOS || marker == EOI {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([high, low]));
        let body = jpeg.get(at + 4..at + 2 + length.max(2))?;
        at += 2 + length.max(2);
        Some((marker, body))
    })
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
