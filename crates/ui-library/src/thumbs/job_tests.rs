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
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};

use super::{DiskTier, Maker, Request, backfill, load};
use crate::logic::tests::clip;
use crate::sources::{DiskWrites, PictureSource, Unplayable};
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
        entry.size = ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap());
        entry
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A folder left behind in %TEMP% harms nothing.
        let _left_behind = fs::remove_dir_all(&self.0);
    }
}

/// A decoder that counts its calls and gives a blue picture of the asked width, kept beside the
/// clip as the shipped app keeps it.
pub(in crate::thumbs) fn counting() -> (Maker, Arc<AtomicUsize>) {
    let decodes = Arc::new(AtomicUsize::new(0));
    let counted = decodes.clone();
    let pictures: PictureSource = Arc::new(move |_: &Path, _: Moment, width: u32| {
        counted.fetch_add(1, Ordering::SeqCst);
        let height = width * 9 / 16;
        let pixels = usize::try_from(width * height).unwrap_or(0);
        Ok(RgbaImage { width, height, pixels: [40, 120, 200, 255].repeat(pixels) })
    });
    (Maker { pictures, writes: Arc::new(DiskWrites), clock: clock() }, decodes)
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)))
}

fn request(entry: &ClipEntry, pixels_wide: f32) -> Request {
    Request::of(ThumbKey::of(entry, true, pixels_wide), entry)
}

#[test]
fn a_stored_picture_is_shown_without_the_decoder() {
    let scratch = Scratch::new("job-stored");
    let entry = scratch.clip(1, b"video");
    let stamp = Stamp::of(&entry);
    let grey = vec![90; usize::try_from(PICTURE_WIDTH * 459 * 4).unwrap()];
    let jpeg = picture::encode(PICTURE_WIDTH, 459, &grey, stamp).unwrap();
    picture::write_picture(&entry.video_path, &jpeg).unwrap();
    let (maker, decodes) = counting();
    let shown = load(&request(&entry, 300.0), &scratch.tier(), &maker).unwrap().unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "the stored picture, no video decode");
    assert_eq!(shown.size, [320, 180], "scaled to the card's bucket");
    fs::remove_file(&entry.video_path).unwrap();
    let gone = load(&request(&entry, 300.0), &scratch.tier(), &maker);
    assert_eq!(gone.err(), Some(Unplayable::Missing), "a picture is no video");
    // The same clip with a copy that stands for its video: the video left on purpose, and the card
    // shows the picture that stayed (such a card once had none).
    let on_copy = Request { on_copy: true, ..request(&entry, 300.0) };
    let stayed = load(&on_copy, &scratch.tier(), &maker).unwrap().expect("the picture that stayed");
    assert_eq!(stayed.size, [320, 180]);
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "nothing is decoded for it");
    assert!(!backfill(&on_copy, &scratch.tier(), &maker), "and nothing is made for it");
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    let poster = load(&on_copy, &scratch.tier(), &maker).unwrap().expect("the plain poster");
    assert_eq!(poster.size, [16, 9], "no picture stayed: the poster, not a failure");
    assert_eq!(decodes.load(Ordering::SeqCst), 0);
}

#[test]
fn the_backfill_writes_a_picture_once_and_never_twice() {
    let scratch = Scratch::new("job-backfill");
    let entry = scratch.clip(2, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting());
    assert!(backfill(&request(&entry, 300.0), &tier, &maker));
    let stored = picture::read_stored(&entry.video_path, Stamp::of(&entry));
    assert!(stored.is_some(), "beside the clip, with its stamp");
    assert!(!backfill(&request(&entry, 300.0), &tier, &maker), "nothing to make");
    let shown = load(&request(&entry, 900.0), &tier, &maker).unwrap().unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "made once, then read");
    assert_eq!(shown.size, [816, 459], "the stored width, never scaled up");
}

#[test]
fn a_rewritten_video_gets_a_new_picture_and_a_legacy_trim_does_not() {
    let scratch = Scratch::new("job-rewritten");
    let entry = scratch.clip(3, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting());
    load(&request(&entry, 300.0), &tier, &maker).unwrap();
    let rewritten = scratch.clip(3, b"a re-encoded video");
    load(&request(&rewritten, 300.0), &tier, &maker).unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 2);
    let stored = fs::read(picture::picture_path(&entry.video_path)).unwrap();
    assert_eq!(picture::stamp_of(&stored), Some(Stamp::of(&rewritten)), "the old one replaced");
    let mut trimmed = rewritten;
    trimmed.sidecar.trim = Some(bsp_model::clip::Trim {
        start: bsp_model::time::TimeSpan::from_secs(10),
        end: bsp_model::time::TimeSpan::from_secs(20),
    });
    load(&request(&trimmed, 300.0), &tier, &maker).unwrap();
    assert_eq!(decodes.load(Ordering::SeqCst), 2, "the stored picture still holds");
}

#[test]
fn a_folder_that_takes_no_picture_keeps_it_in_the_disk_cache() {
    let scratch = Scratch::new("job-unwritable");
    let entry = scratch.clip(4, b"video");
    // A folder where the picture would go: the atomic rename onto it fails.
    fs::create_dir_all(picture::picture_path(&entry.video_path)).unwrap();
    let (tier, (maker, decodes)) = (scratch.tier(), counting());
    load(&request(&entry, 300.0), &tier, &maker).unwrap();
    load(&request(&entry, 600.0), &tier, &maker).unwrap();
    assert!(!backfill(&request(&entry, 300.0), &tier, &maker));
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "the second came from the disk cache");
    let broken: PictureSource = Arc::new(|_: &Path, _: Moment, _: u32| {
        Ok(RgbaImage { width: 4, height: 4, pixels: vec![0; 3] })
    });
    let other = scratch.clip(5, b"video");
    let broken = Maker { pictures: broken, writes: Arc::new(DiskWrites), clock: clock() };
    let refused = load(&request(&other, 300.0), &tier, &broken).err();
    assert_eq!(refused, Some(Unplayable::Damaged), "a buffer that misses its size");
}

/// A card without a picture asks for its stand-in and its sharp picture at once, and two jobs take
/// them: only the sharp one decodes (before, both did).
#[test]
fn a_stand_in_without_a_stored_picture_decodes_nothing() {
    let scratch = Scratch::new("job-stand-in");
    let entry = scratch.clip(6, b"video");
    let (tier, (maker, decodes)) = (scratch.tier(), counting());
    let tiny = Request::of(ThumbKey::tiny(&entry, true), &entry);
    assert_eq!(load(&tiny, &tier, &maker), Ok(None), "nothing to blur yet");
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "and nothing decoded for it");
    assert!(load(&request(&entry, 300.0), &tier, &maker).unwrap().is_some());
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "the sharp one made it");
    let blurred = load(&tiny, &tier, &maker).unwrap().expect("the stored picture, blurred");
    assert!(blurred.size[0] < 320, "{:?}", blurred.size);
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
    let away = Request { on_copy: true, ..tiny };
    fs::remove_file(&entry.video_path).unwrap();
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    assert_eq!(load(&away, &tier, &maker), Ok(None), "no poster as a stand-in");
}
