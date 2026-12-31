//! The time from the page opening until every visible card shows its picture, on real clips
//! (rule `testing`: `#[ignore = "measure: ..."]`, the folder from `BSP_LOCAL_CLIPS`).
//! [`JOBS`] workers take the visible cards' requests in drawing order, as the store's jobs do;
//! the frames between them are not counted. The test writes each clip's picture beside it, so
//! point it at copies. Run it in release:
//! `BSP_LOCAL_CLIPS=<folder of .mp4> cargo test --release -p ui-library --lib measure -- --ignored --nocapture`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::clip::ClipKind;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};

use super::JOBS;
use super::job::{DiskTier, Maker, Request, load};
use super::key::ThumbKey;
use crate::logic::tests::clip;
use crate::sources::Sources;

/// A page of cards: three rows of four at 1440p.
const VISIBLE: usize = 12;
/// A card of 355 pt at 150 % (three columns in a 1,200 pt wide grid).
const CARD_PIXELS: f32 = 532.0;

fn entry(index: usize, video: &Path) -> ClipEntry {
    let id = u128::try_from(index).unwrap() + 1;
    let mut entry = clip(id, "the-finals", ClipKind::Manual, &[]);
    entry.video_path = video.to_owned();
    entry.size = ByteSize::from_bytes(fs::metadata(video).unwrap().len());
    entry.sidecar.duration = bsp_media::probe(video).unwrap().duration;
    entry
}

/// Every request through [`JOBS`] workers; the time until the last picture is in.
fn page(entries: &[ClipEntry], tier: &Mutex<DiskTier>, maker: &Maker) -> TimeSpan {
    let wanted: Vec<Request> =
        entries.iter().map(|e| Request::of(ThumbKey::of(e, true, CARD_PIXELS), e)).collect();
    let queue = Mutex::new(wanted);
    let started = QpcClock.now();
    std::thread::scope(|scope| {
        for _ in 0..JOBS {
            scope.spawn(|| work(&queue, tier, maker));
        }
    });
    QpcClock.now() - started
}

/// One worker: the first request still waiting, until none is.
fn work(queue: &Mutex<Vec<Request>>, tier: &Mutex<DiskTier>, maker: &Maker) {
    loop {
        let next = {
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.is_empty() { None } else { Some(queue.remove(0)) }
        };
        let Some(request) = next else { return };
        load(&request, tier, maker, drop).unwrap();
    }
}

/// The step that makes one clip's picture: decode on the graphics card, encode, write; the time and
/// the bytes.
fn make_step(entry: &ClipEntry) -> (TimeSpan, usize) {
    let started = QpcClock.now();
    let stamp = Stamp::of(entry);
    let moment = stamp.moment;
    let image =
        bsp_decode::stills::thumbnail(&entry.video_path, moment.at, moment.earliest, PICTURE_WIDTH)
            .unwrap();
    let jpeg = picture::encode(image.width, image.height, &image.pixels, stamp).unwrap();
    bsp_store::atomic::write(&picture::picture_path(&entry.video_path), &jpeg).unwrap();
    (QpcClock.now() - started, jpeg.len())
}

#[test]
#[ignore = "measure: the time to a page of pictures; the clips under BSP_LOCAL_CLIPS, writes beside them"]
fn time_until_every_visible_card_shows_its_picture() {
    let dir = PathBuf::from(std::env::var_os("BSP_LOCAL_CLIPS").expect("BSP_LOCAL_CLIPS"));
    let mut videos: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "mp4"))
        .collect();
    videos.sort();
    videos.truncate(VISIBLE);
    let entries: Vec<ClipEntry> =
        videos.iter().enumerate().map(|(index, video)| entry(index, video)).collect();
    let remove_pictures = || {
        for e in &entries {
            // Absent the first time.
            let _absent = fs::remove_file(picture::picture_path(&e.video_path));
        }
    };
    let root = std::env::temp_dir().join(format!("bsp-ui-library-measure-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let sources = Sources::on_disk(paths.clone(), clock.clone());
    let tier = Mutex::new(DiskTier::Closed { paths, clock });
    remove_pictures();
    let cards = entries.len();
    let made = page(&entries, &tier, &Maker::of(&sources));
    eprintln!("old clips, first open: {} ms until {cards} cards show", made.as_millis());
    let stored = page(&entries, &tier, &Maker::of(&sources));
    eprintln!("stored pictures: {} ms until {cards} cards show", stored.as_millis());
    remove_pictures();
    let steps: Vec<(TimeSpan, usize)> = entries.iter().map(make_step).collect();
    let count = i64::try_from(steps.len()).unwrap();
    let mean = steps.iter().map(|(took, _)| took.as_hns()).sum::<i64>() / count;
    let slowest = steps.iter().map(|(took, _)| took.as_millis()).max().unwrap_or(0);
    let sizes: Vec<usize> = steps.iter().map(|(_, bytes)| bytes / 1024).collect();
    let mean_ms = TimeSpan::from_hns(mean).as_millis();
    eprintln!("make step: mean {mean_ms} ms, slowest {slowest} ms; JPEG KB {sizes:?}");
    // A folder left behind in %TEMP% harms nothing.
    let _left_behind = fs::remove_dir_all(root);
}
