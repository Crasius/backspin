//! What the store asks its workers for: one job and one decode for a card, and the pictures of the
//! clips nobody sees ([`super::fill`]) without a frame, and only while nothing else wants one.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, Stamp};
use bsp_store::library::{ClipEntry, scan};
use ui_base::runtime::Background;

use super::job::tests::{Scratch, counting};
use super::{Thumb, ThumbStore};
use crate::logic::tests::copied;
use crate::sources::{PictureSource, Sources, Unplayable};

/// A card's width in physical pixels: the 320 bucket.
const CARD: f32 = 300.0;

fn sources(scratch: &Scratch, pictures: PictureSource) -> Sources {
    let root = &scratch.0;
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let library = Catalogue::of(&paths);
    Sources {
        paths,
        library: Arc::clone(&library),
        clock: Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0))),
        utc_offset_minutes: || 0,
        pictures,
        writes: Arc::new(crate::sources::DiskWrites { library }),
    }
}

/// One frame of a page that shows `entry`'s card, its video here or not, and waits until the
/// jobs it started end; what the card shows after them.
fn frame(
    store: &mut ThumbStore,
    (background, ctx): (&Background, &egui::Context),
    entry: &ClipEntry,
    here: bool,
    pass: u64,
) -> Thumb {
    store.receive(pass, 0.0);
    store.thumb(entry, here, CARD, pass, 0.0);
    store.dispatch(&background.spawner(), ctx, pass, 0.0);
    background.wait_idle();
    store.receive(pass + 1, 0.0);
    let shown = store.thumb(entry, here, CARD, pass + 1, 0.0);
    store.dispatch(&background.spawner(), ctx, pass + 1, 0.0);
    shown
}

/// The library of the clips `ids`, on the disk and in the catalogue, each without a picture.
fn library(
    scratch: &Scratch,
    sources: &Sources,
    ids: std::ops::RangeInclusive<u128>,
) -> Vec<ClipEntry> {
    for id in ids {
        scratch.clip(id, b"a clip without a picture");
    }
    scan(&sources.library).entries
}

/// A context that counts the frames it is asked for.
fn counting_wakes() -> (egui::Context, Arc<AtomicUsize>) {
    let (ctx, wakes) = (egui::Context::default(), Arc::new(AtomicUsize::new(0)));
    let counted = wakes.clone();
    ctx.set_request_repaint_callback(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    (ctx, wakes)
}

fn is_pictured(entry: &ClipEntry) -> bool {
    picture::read_stored(&entry.video_path, Stamp::of(entry)).is_some()
}

/// Regression: every start looked at the picture of every clip, one job and one painted frame per
/// clip: 22.7 s for 4,770 clips whose pictures were all there.
#[test]
fn the_missing_pictures_are_made_without_a_frame_and_a_start_with_none_missing_does_nothing() {
    let scratch = Scratch::new("store-fill");
    let (maker, decodes) = counting(&scratch);
    let sources = sources(&scratch, maker.pictures);
    let clips = library(&scratch, &sources, 1..=3);
    let (ctx, wakes) = counting_wakes();
    let background = Background::new(ctx);
    for _start in 0..2 {
        let mut store = ThumbStore::new(&sources);
        store.look_for_missing();
        store.fill(true, &background.spawner());
        background.wait_idle();
        assert!(clips.iter().all(is_pictured));
        assert_eq!((decodes.load(Ordering::SeqCst), wakes.load(Ordering::SeqCst)), (3, 0));
        store.fill(true, &background.spawner());
        assert_eq!(background.running(), 0, "the next frame finds nothing to do");
    }
}

/// The page went away, or a card waits: the picture at hand is finished and no other begun, and
/// they go on when the page is back.
#[test]
fn the_missing_pictures_wait_for_the_page_and_for_its_cards() {
    let scratch = Scratch::new("store-fill-waits");
    let (says, said) = mpsc::channel();
    let (goes, go) = mpsc::channel::<()>();
    let (maker, _) = counting(&scratch);
    let go = std::sync::Mutex::new(go);
    let pictures: PictureSource = Arc::new(move |video: &Path, moment, width| {
        says.send(()).unwrap();
        go.lock().unwrap().recv().unwrap();
        (maker.pictures)(video, moment, width)
    });
    let sources = sources(&scratch, pictures);
    let clips = library(&scratch, &sources, 1..=3);
    let done = || clips.iter().filter(|own| is_pictured(own)).count();
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let spawner = background.spawner();
    let mut store = ThumbStore::new(&sources);
    store.look_for_missing();
    store.fill(true, &spawner);
    said.recv().unwrap();
    store.fill(false, &spawner);
    goes.send(()).unwrap();
    background.wait_idle();
    assert_eq!(done(), 1);
    assert!(is_pictured(&clips[0]), "the newest first");

    // A card asks for the last one: only its own job runs.
    store.receive(1, 0.0);
    store.thumb(&clips[2], true, CARD, 1, 0.0);
    store.dispatch(&spawner, &ctx, 1, 0.0);
    store.fill(true, &spawner);
    said.recv().unwrap();
    goes.send(()).unwrap();
    background.wait_idle();
    assert_eq!((done(), is_pictured(&clips[2])), (2, true));

    store.receive(2, 0.0);
    store.dispatch(&spawner, &ctx, 2, 0.0);
    goes.send(()).unwrap();
    store.fill(true, &spawner);
    background.wait_idle();
    assert_eq!(done(), 3);
}

/// A clip whose video does not decode, and one whose folder takes no picture, are tried once and
/// hold up none behind them.
#[test]
fn a_clip_that_gets_no_picture_is_tried_once() {
    let scratch = Scratch::new("store-fill-vain");
    let (maker, decodes) = counting(&scratch);
    let pictures: PictureSource = {
        let decodes = decodes.clone();
        Arc::new(move |video: &Path, moment, width| {
            if video.ends_with("clip 2.mp4") {
                decodes.fetch_add(1, Ordering::SeqCst);
                return Err(Unplayable::Damaged);
            }
            (maker.pictures)(video, moment, width)
        })
    };
    let sources = sources(&scratch, pictures);
    let clips = library(&scratch, &sources, 1..=3);
    fs::create_dir_all(picture::picture_path(&clips[0].video_path)).unwrap();
    let background = Background::new(egui::Context::default());
    let mut store = ThumbStore::new(&sources);
    for _news in 0..2 {
        store.look_for_missing();
        store.fill(true, &background.spawner());
        background.wait_idle();
    }
    assert_eq!(decodes.load(Ordering::SeqCst), 3);
    assert_eq!(clips.iter().map(is_pictured).collect::<Vec<_>>(), [false, false, true]);
}

/// Regression (review of 30 December): a clip whose video did not open once, because its drive was out,
/// was grey until the app started anew.
#[test]
fn a_picture_that_failed_is_asked_for_again_after_the_next_news() {
    let scratch = Scratch::new("store-failed");
    let (maker, decodes) = counting(&scratch);
    let mut store = ThumbStore::new(&sources(&scratch, maker.pictures));
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let entry = scratch.clip(1, b"a clip on a drive that is out");
    let out = entry.video_path.with_extension("out");
    fs::rename(&entry.video_path, &out).unwrap();
    let missing = Thumb::Failed(Unplayable::Missing);
    assert_eq!(frame(&mut store, (&background, &ctx), &entry, true, 1), missing);
    fs::rename(&out, &entry.video_path).unwrap();
    assert_eq!(frame(&mut store, (&background, &ctx), &entry, true, 3), missing, "no news yet");
    store.look_for_missing();
    store.receive(5, 0.0);
    assert_eq!(store.thumb(&entry, true, CARD, 5, 0.0), missing, "until the answer is there");
    let shown = frame(&mut store, (&background, &ctx), &entry, true, 6);
    assert!(matches!(shown, Thumb::Ready { is_blurred: false, .. }), "{shown:?}");
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
}

/// A card without a picture decodes its clip once and ends sharp (before, its stand-in and its
/// sharp picture were two jobs, and both decoded it).
#[test]
fn a_card_without_a_picture_decodes_its_clip_once() {
    let scratch = Scratch::new("store-one-decode");
    let (maker, decodes) = counting(&scratch);
    let mut store = ThumbStore::new(&sources(&scratch, maker.pictures));
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let entry = scratch.clip(1, b"a clip without a picture");
    let shown = frame(&mut store, (&background, &ctx), &entry, true, 1);
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
    assert!(matches!(shown, Thumb::Ready { is_blurred: false, .. }), "{shown:?}");
    assert_eq!(store.picture_size(entry.id), Some([320, 180]));
}

/// Regression: a clip brought back from a copy kept the poster it showed while away until the app
/// restarted, and nobody made its picture: the download restores the size and the time the card's
/// key and the backfill's check were made of.
#[test]
fn a_brought_back_clip_asks_for_its_picture_again() {
    let scratch = Scratch::new("store-brought-back");
    let (maker, decodes) = counting(&scratch);
    let sources = sources(&scratch, maker.pictures);
    let mut store = ThumbStore::new(&sources);
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let entry = copied(scratch.clip(1, b"a clip brought back"), "Backblaze B2");
    bsp_store::atomic::write_json(&entry.sidecar_path, &entry.sidecar).unwrap();
    let video = fs::read(&entry.video_path).unwrap();
    fs::remove_file(&entry.video_path).unwrap();
    let news = |store: &mut ThumbStore| {
        scan(&sources.library);
        store.look_for_missing();
        store.fill(true, &background.spawner());
        background.wait_idle();
    };

    frame(&mut store, (&background, &ctx), &entry, false, 1);
    assert_eq!(store.picture_size(entry.id), Some([16, 9]), "away without a picture: the poster");
    news(&mut store);
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "no video here to make one from");

    // Bring back: the same entry, its video here again.
    fs::write(&entry.video_path, video).unwrap();
    frame(&mut store, (&background, &ctx), &entry, true, 3);
    assert_eq!(store.picture_size(entry.id), Some([320, 180]), "the poster replaced");
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    news(&mut store);
    assert_eq!(decodes.load(Ordering::SeqCst), 2);
    assert!(is_pictured(&entry));
}
