//! One picture on a worker, cheapest first:
//!
//! 1. **Stored.** The clip's picture beside its video (`bsp_store::library::picture`), when its
//!    stamp matches the clip: a file read and a JPEG decode scaled to the card's width bucket.
//! 2. **Cached.** The disk cache, which holds pictures only for clips whose folder cannot be
//!    written (a read-only share, a drive without rights); it opens on the first job that needs
//!    it, so the UI thread never lists the cache folder.
//! 3. **Made.** Else the decoder's frame at the stored width, encoded as the stored JPEG with its
//!    stamp and written beside the clip through the page's [`Writes`], or into the disk cache when
//!    that write fails or is refused (a shot start's); then shown as in 1. A new clip, an old clip,
//!    a trimmed export and a clip whose in point moved take this step once: the recorder decodes no
//!    video, so it writes no picture, and the decoder is the graphics card's. A blurred stand-in
//!    never takes it: it has nothing to show when 1 and 2 have nothing, and the sharp picture's job
//!    makes the picture (the store's module doc). Each made picture logs one line: the clip, why it
//!    was made and how long the decode took.
//!
//! [`backfill`] takes step 3 for a clip off screen when 1 and 2 have nothing, without a texture. A
//! clip whose video is gone shows why (UW-03), even when its picture is still there. A clip that is
//! only on a copy ([`Request::on_copy`]) is not gone: its video left this PC on purpose and its
//! picture stayed beside its sidecar, so the card shows that picture (step 1 or 2 alone, nothing is
//! decoded or fetched), and the plain poster when there is none. Before, the look for the video
//! came first and such a card had no picture.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_media::RgbaImage;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::cache::{DiskCache, THUMBS_LIMIT};
use bsp_store::library::ClipEntry;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Picture};
use egui::ColorImage;

use super::key::ThumbKey;
use super::stand_in;
use crate::sources::{PictureSource, Sources, Unplayable, Writes};

/// A picture a card asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub key: ThumbKey,
    pub video: PathBuf,
    /// A copy stands for the clip's video (module doc): without the video here, the stored
    /// picture is the clip's.
    pub on_copy: bool,
}

impl Request {
    /// The picture `key` of `entry`.
    pub fn of(key: ThumbKey, entry: &ClipEntry) -> Self {
        let on_copy = entry.sidecar.copies.iter().any(|copy| copy.stands_for_video);
        Self { key, video: entry.video_path.clone(), on_copy }
    }
}

/// The disk tier, opened by the first job that needs it.
pub enum DiskTier {
    Closed {
        paths: AppPaths,
        clock: Arc<dyn Clock>,
    },
    Open(DiskCache),
    /// The folder could not be opened: a clip whose folder cannot be written decodes every time.
    Off,
}

impl DiskTier {
    fn cache(&mut self) -> Option<&mut DiskCache> {
        if let Self::Closed { paths, clock } = self {
            let opened = paths
                .thumbs_dir()
                .and_then(|dir| DiskCache::open(dir, THUMBS_LIMIT, clock.clone()));
            *self = opened.map_or(Self::Off, Self::Open);
        }
        match self {
            Self::Open(cache) => Some(cache),
            Self::Closed { .. } | Self::Off => None,
        }
    }
}

/// How a clip without a picture gets one (module doc, step 3): the decoder, the writes that
/// keep the picture beside the clip, and the clock its log line times the decode by.
#[derive(Clone)]
pub struct Maker {
    pub pictures: PictureSource,
    pub writes: Arc<dyn Writes>,
    pub clock: Arc<dyn Clock>,
}

impl Maker {
    pub fn of(sources: &Sources) -> Self {
        Self {
            pictures: sources.pictures.clone(),
            writes: Arc::clone(&sources.writes),
            clock: Arc::clone(&sources.clock),
        }
    }
}

/// The picture of `request` at its width (module doc); `None` for a stand-in without a stored
/// picture; else why the clip cannot play.
pub fn load(
    request: &Request,
    tier: &Mutex<DiskTier>,
    maker: &Maker,
) -> Result<Option<ColorImage>, Unplayable> {
    if let Err(error) = fs::metadata(&request.video) {
        return match error.kind() {
            io::ErrorKind::NotFound if request.on_copy => {
                let stored = find(request, tier).and_then(|jpeg| shown(&jpeg, &request.key));
                Ok(stored.or_else(|| (!request.key.is_tiny()).then(plain)))
            }
            io::ErrorKind::NotFound => Err(Unplayable::Missing),
            _ => Err(Unplayable::Unreadable),
        };
    }
    // A damaged picture is made again below.
    if let Some(image) = find(request, tier).and_then(|jpeg| shown(&jpeg, &request.key)) {
        return Ok(Some(image));
    }
    if request.key.is_tiny() {
        return Ok(None);
    }
    let jpeg = make(request, tier, maker, "its card")?;
    shown(&jpeg, &request.key).map(Some).ok_or(Unplayable::Damaged)
}

/// The poster of a clip only on a copy without a picture (module doc).
fn plain() -> ColorImage {
    let RgbaImage { width, height, pixels } = stand_in::plain();
    let size = [usize::try_from(width).unwrap_or(1), usize::try_from(height).unwrap_or(1)];
    ColorImage::from_rgba_unmultiplied(size, &pixels)
}

/// Makes and keeps the picture of a clip off screen when it has none (module doc); whether it
/// decoded one.
pub fn backfill(request: &Request, tier: &Mutex<DiskTier>, maker: &Maker) -> bool {
    // A clip only on a copy has no video here to make a picture from.
    let has_video = !request.on_copy || request.video.is_file();
    has_video && find(request, tier).is_none() && make(request, tier, maker, "the backfill").is_ok()
}

/// The stored or cached picture (steps 1 and 2).
fn find(request: &Request, tier: &Mutex<DiskTier>) -> Option<Vec<u8>> {
    picture::read_stored(&request.video, request.key.stamp()).or_else(|| {
        let path = lock(tier).cache()?.get(&request.key.cache_name())?;
        fs::read(path).ok()
    })
}

/// The decoder's picture as the stored JPEG, kept beside the clip or in the cache (step 3);
/// `by` names who asked, for the log line.
fn make(
    request: &Request,
    tier: &Mutex<DiskTier>,
    maker: &Maker,
    by: &str,
) -> Result<Vec<u8>, Unplayable> {
    let started = maker.clock.now();
    let image = (maker.pictures)(&request.video, request.key.moment, PICTURE_WIDTH)?;
    let (key, took) = (&request.key, maker.clock.now() - started);
    picture::log_made(key.id, &request.video, key.stamp(), by, took);
    let jpeg = picture::encode(image.width, image.height, &image.pixels, request.key.stamp())
        .map_err(|_| Unplayable::Damaged)?;
    if maker.writes.write_picture(&request.video, &jpeg).is_err()
        && let Some(cache) = lock(tier).cache()
    {
        // Not kept: the next start decodes it again.
        let _not_cached = cache.put(&request.key.cache_name(), &jpeg);
    }
    Ok(jpeg)
}

fn lock(tier: &Mutex<DiskTier>) -> MutexGuard<'_, DiskTier> {
    tier.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A JPEG as egui's image at most `key`'s width wide, or as the blurred stand-in for the tiny
/// key; `None` when it does not decode.
fn shown(jpeg: &[u8], key: &ThumbKey) -> Option<ColorImage> {
    let Picture { width, height, pixels } = picture::decode(jpeg, key.width).ok()?;
    let RgbaImage { width, height, pixels } = if key.is_tiny() {
        stand_in::of(&RgbaImage { width, height, pixels })
    } else {
        RgbaImage { width, height, pixels }
    };
    let size = [usize::try_from(width).ok()?, usize::try_from(height).ok()?];
    // egui refuses a buffer that misses its size by panicking.
    (pixels.len() == size[0].checked_mul(size[1])?.checked_mul(4)?)
        .then(|| ColorImage::from_rgba_unmultiplied(size, &pixels))
}

#[cfg(test)]
#[path = "job_tests.rs"]
pub(super) mod tests;
