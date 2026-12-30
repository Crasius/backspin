use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bsp_media::RgbaImage;
use bsp_model::clip::ClipKind;
use bsp_model::time::{Clock, ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};
use egui::ColorImage;

use super::{DiskTier, Maker, Request, keep};
use crate::logic::tests::clip;
use crate::sources::{DiskWrites, PictureSource, Unplayable, Writes as _};
use crate::thumbs::key::ThumbKey;

/// A folder of this test's own, gone when the test ends.
pub(in crate::thumbs) struct Scratch(pub(in crate::thumbs) PathBuf);

impl Scratch {
    pub(in crate::thumbs) fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("bsp-ui-library-{name}-{}", std::process::id()));
        // A folder a crashed run left behind.
        let _fresh = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("clips")).unwrap();
        Self(dir)
    }

    fn tier(&self) -> Mutex<DiskTier> {
        let root = &self.0;
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        Mutex::new(DiskTier::Closed { paths, clock: clock() })
    }

    /// A clip whose "video" is `bytes`, beside which its picture lands.
    pub(in crate::thumbs) fn clip(&self, id: u128, bytes: &[u8]) -> ClipEntry {
        let mut entry = clip(id, "cs2", ClipKind::Manual, &[]);
        entry.video_path = self.0.join("clips").join(format!("clip {id}.mp4"));
        fs::write(&entry.video_path, bytes).unwrap();
        let own = serde_json::to_vec(&entry.sidecar).unwrap();
        fs::write(entry.video_path.with_extension("json"), own).unwrap();
        entry.size = ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap());
        entry
    }
}

/// The writes of the shipped app into the library of `scratch`.
pub(in crate::thumbs) fn writes(scratch: &Scratch) -> Arc<DiskWrites> {
    let own = |name| scratch.0.join(name);
    let library = Catalogue::of(&AppPaths::new(own("config"), own("local"), own("clips")));
    Arc::new(DiskWrites { library })
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A folder left behind in %TEMP% harms nothing.
        let _left_behind = fs::remove_dir_all(&self.0);
    }
}

/// A decoder that counts its calls and gives a blue picture of the asked width, kept beside the
/// clip as the shipped app keeps it.
pub(in crate::thumbs) fn counting(scratch: &Scratch) -> (Maker, Arc<AtomicUsize>) {
    let decodes = Arc::new(AtomicUsize::new(0));
    let counted = decodes.clone();
    let pictures: PictureSource = Arc::new(move |_: &Path, _: Moment, width: u32| {
        counted.fetch_add(1, Ordering::SeqCst);
        let height = width * 9 / 16;
        let pixels = usize::try_from(width * height).unwrap_or(0);
        Ok(RgbaImage { width, height, pixels: [40, 120, 200, 255].repeat(pixels) })
    });
    (Maker { pictures, writes: writes(scratch), clock: clock() }, decodes)
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)))
}

fn request(entry: &ClipEntry, pixels_wide: f32) -> Request {
    Request::of(ThumbKey::of(entry, true, pixels_wide), entry)
}

/// The picture of a card that shows one already.
fn load(
    request: &Request,
    tier: &Mutex<DiskTier>,
    maker: &Maker,
) -> Result<ColorImage, Unplayable> {
    super::load(request, tier, maker, |_| unreachable!("nobody asked for a stand-in"))
}

#[test]
fn a_stored_picture_is_shown_without_the_decoder() {
    let scratch = Scratch::new("job-stored");
    let entry = scratch.clip(1, b"video");
    let stamp = Stamp::of(&entry);
    let grey = vec![90; usize::try_from(PICTURE_WIDTH * 459 * 4).unwrap()];
    let jpeg = picture::encode(PICTURE_WIDTH, 459, &grey, stamp).unwrap();
    writes(&scratch).write_picture(entry.id, &entry.video_path, &jpeg).unwrap();
    let (maker, decodes) = counting(&scratch);
    let shown = load(&request(&entry, 300.0), &scratch.tier(), &maker).unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "the stored picture, no video decode");
    assert_eq!(shown.size, [320, 180], "scaled to the card's bucket");
    fs::remove_file(&entry.video_path).unwrap();
    let gone = load(&request(&entry, 300.0), &scratch.tier(), &maker);
    assert_eq!(gone.err(), Some(Unplayable::Missing), "a picture is no video");
    // The same clip with a copy that stands for its video: the video left on purpose, and the card
    // shows the picture that stayed (such a card once had none).
    let on_copy = Request { on_copy: true, ..request(&entry, 300.0) };
    let stayed = load(&on_copy, &scratch.tier(), &maker).unwrap();
    assert_eq!(stayed.size, [320, 180], "the picture that stayed");
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    let poster = load(&on_copy, &scratch.tier(), &maker).unwrap();
    assert_eq!(poster.size, [16, 9], "no picture stayed: the poster, not a failure");
    assert_eq!(decodes.load(Ordering::SeqCst), 0);
}

#[test]
fn the_backfill_writes_a_picture_once_and_never_twice() {
    let scratch = Scratch::new("job-backfill");
    let entry = scratch.clip(2, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting(&scratch));
    assert!(keep(&request(&entry, 300.0), &tier, &maker));
    let stored = picture::read_stored(&entry.video_path, Stamp::of(&entry));
    assert!(stored.is_some(), "beside the clip, with its stamp");
    assert!(keep(&request(&entry, 300.0), &tier, &maker));
    let shown = load(&request(&entry, 900.0), &tier, &maker).unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "made once, then read");
    assert_eq!(shown.size, [816, 459], "the stored width, never scaled up");
}

#[test]
fn a_rewritten_video_gets_a_new_picture() {
    let scratch = Scratch::new("job-rewritten");
    let entry = scratch.clip(3, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting(&scratch));
    load(&request(&entry, 300.0), &tier, &maker).unwrap();
    let rewritten = scratch.clip(3, b"a re-encoded video");
    load(&request(&rewritten, 300.0), &tier, &maker).unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 2);
    let stored = fs::read(picture::picture_path(&entry.video_path)).unwrap();
    assert_eq!(picture::stamp_of(&stored), Some(Stamp::of(&rewritten)), "the old one replaced");
}

#[test]
fn a_folder_that_takes_no_picture_keeps_it_in_the_disk_cache() {
    let scratch = Scratch::new("job-unwritable");
    let entry = scratch.clip(4, b"video");
    // A folder where the picture would go: the atomic rename onto it fails.
    fs::create_dir_all(picture::picture_path(&entry.video_path)).unwrap();
    let (tier, (maker, decodes)) = (scratch.tier(), counting(&scratch));
    load(&request(&entry, 300.0), &tier, &maker).unwrap();
    load(&request(&entry, 600.0), &tier, &maker).unwrap();
    assert!(!keep(&request(&entry, 300.0), &tier, &maker), "none lies beside the clip");
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "the second came from the disk cache");
    let broken: PictureSource = Arc::new(|_: &Path, _: Moment, _: u32| {
        Ok(RgbaImage { width: 4, height: 4, pixels: vec![0; 3] })
    });
    let other = scratch.clip(5, b"video");
    let broken = Maker { pictures: broken, writes: writes(&scratch), clock: clock() };
    let refused = load(&request(&other, 300.0), &tier, &broken).err();
    assert_eq!(refused, Some(Unplayable::Damaged), "a buffer that misses its size");
}

/// A card that shows nothing yet gets a blurred stand-in out of the stored picture before the sharp
/// one, and none where the picture is only made now.
#[test]
fn a_stand_in_comes_from_the_stored_picture_only() {
    let scratch = Scratch::new("job-stand-in");
    let entry = scratch.clip(6, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting(&scratch));
    let first = Request { wants_stand_in: true, ..request(&entry, 300.0) };
    let sizes = |request: &Request| {
        let mut sizes = Vec::new();
        let sharp = super::load(request, &tier, &maker, |blurred| sizes.push(blurred.size));
        sizes.push(sharp.unwrap().size);
        sizes
    };
    assert_eq!(sizes(&first), [[320, 180]], "nothing to blur yet");
    let own = sizes(&first);
    assert!(own.len() == 2 && own[0][0] < 320 && own[1] == [320, 180], "{own:?}");
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
    let away = Request { on_copy: true, ..first };
    fs::remove_file(&entry.video_path).unwrap();
    assert_eq!(sizes(&away), own);
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    assert_eq!(sizes(&away), [[16, 9]], "the poster is no stand-in");
}
