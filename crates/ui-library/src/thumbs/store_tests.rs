//! What the store says of its own work between two frames ([`ThumbStore::is_busy`]): the
//! walkthroughs wait on it before they go on.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use std::fs;

use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::picture::{self, Stamp};
use ui_base::runtime::Background;

use super::job::tests::{Scratch, counting};
use super::{Thumb, ThumbStore};
use crate::logic::tests::copied;
use crate::sources::{PictureSource, Sources};

/// The hang guard: far above what one picture takes here.
const LIMIT: Duration = Duration::from_secs(10);
/// A card's width in physical pixels: the 320 bucket.
const CARD: f32 = 300.0;

fn sources(scratch: &Scratch, pictures: PictureSource) -> Sources {
    let root = &scratch.0;
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    Sources {
        collections: Arc::new(bsp_store::collections::DiskWrites::new(&paths)),
        paths,
        clock: Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0))),
        utc_offset_minutes: || 0,
        pictures,
        writes: Arc::new(crate::sources::DiskWrites),
    }
}

/// One frame of a page that shows `entry`'s card, its video here or not, and waits until the
/// jobs it started end; what the card shows after them.
fn frame(
    store: &mut ThumbStore,
    (background, ctx): (&Background, &egui::Context),
    entry: &bsp_store::library::ClipEntry,
    here: bool,
    pass: u64,
) -> Thumb {
    store.receive(pass, 0.0);
    store.thumb(entry, here, CARD, pass, 0.0);
    store.dispatch(&background.spawner(), ctx, pass, 0.0);
    assert!(background.wait_idle(LIMIT), "the jobs end");
    store.receive(pass + 1, 0.0);
    let shown = store.thumb(entry, here, CARD, pass + 1, 0.0);
    store.dispatch(&background.spawner(), ctx, pass + 1, 0.0);
    shown
}

/// Regression: a frame in which a picture job still ran started no backfill and did not look for
/// one either, so the store went on saying that no clip was left. The job ended before the next
/// look, the store read as idle with every clip unchecked, and the backfill began only in the
/// frames after it. The app's walkthroughs took that for a settled library, left it for Settings in
/// the middle of the backfill, where it pauses, and then waited 10 s for it (under load: 7 of 16
/// runs).
#[test]
fn a_clip_not_checked_yet_is_work_left_while_a_picture_job_holds_the_backfill_back() {
    let scratch = Scratch::new("store-backfill-left");
    let (maker, decodes) = counting();
    let sources = sources(&scratch, maker.pictures);
    let library = [scratch.clip(1, b"a clip without a picture")];
    let background = Background::new(egui::Context::default());
    let spawner = background.spawner();
    let mut store = ThumbStore::new(&sources);
    assert!(!store.is_busy(), "no frame has shown a clip yet");

    // The frame in which a visible card's picture still decodes.
    store.jobs.fetch_add(1, Ordering::SeqCst);
    store.backfill(&spawner, &library, |_| true);
    assert_eq!(background.running(), 0, "the backfill waits for the card's picture");
    // That job ends before anyone looks again.
    store.jobs.fetch_sub(1, Ordering::SeqCst);
    assert!(store.is_busy(), "the clip is still to check");

    // The next frame starts its job, and the one after finds nothing left.
    store.backfill(&spawner, &library, |_| true);
    assert!(store.is_busy(), "the backfill runs");
    assert!(background.wait_idle(LIMIT), "the backfill ends");
    store.backfill(&spawner, &library, |_| true);
    assert!(!store.is_busy(), "every clip is checked");
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "the clip's picture was made once");
    let stored = picture::read_stored(&library[0].video_path, Stamp::of(&library[0]));
    assert!(stored.is_some(), "and lies beside the clip");
}

/// A card without a picture asks for its stand-in and its sharp picture in one frame, and two jobs
/// take them: the clip is decoded once and the card ends sharp (before, both jobs decoded it).
#[test]
fn a_card_without_a_picture_decodes_its_clip_once() {
    let scratch = Scratch::new("store-one-decode");
    let (maker, decodes) = counting();
    let mut store = ThumbStore::new(&sources(&scratch, maker.pictures));
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let entry = scratch.clip(1, b"a clip without a picture");
    let shown = frame(&mut store, (&background, &ctx), &entry, true, 1);
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "one decode for the stand-in and the card");
    assert!(matches!(shown, Thumb::Ready { is_blurred: false, .. }), "{shown:?}");
    assert_eq!(store.picture_size(entry.id), Some([320, 180]));
}

/// Regression: a clip brought back from a copy kept the poster it showed while away until the app
/// restarted, and the backfill never made its picture: the download restores the size and the time
/// the card's key and the backfill's check were made of.
#[test]
fn a_brought_back_clip_asks_for_its_picture_again() {
    let scratch = Scratch::new("store-brought-back");
    let (maker, decodes) = counting();
    let mut store = ThumbStore::new(&sources(&scratch, maker.pictures));
    let ctx = egui::Context::default();
    let background = Background::new(ctx.clone());
    let entry = copied(scratch.clip(1, b"a clip brought back"), "Backblaze B2");
    let video = fs::read(&entry.video_path).unwrap();
    fs::remove_file(&entry.video_path).unwrap();
    let library = [entry.clone()];

    frame(&mut store, (&background, &ctx), &entry, false, 1);
    assert_eq!(store.picture_size(entry.id), Some([16, 9]), "away without a picture: the poster");
    store.backfill(&background.spawner(), &library, |_| false);
    assert!(background.wait_idle(LIMIT));
    assert_eq!(decodes.load(Ordering::SeqCst), 0, "no video here to make one from");

    // Bring back: the same entry, its video here again.
    fs::write(&entry.video_path, video).unwrap();
    frame(&mut store, (&background, &ctx), &entry, true, 3);
    assert_eq!(store.picture_size(entry.id), Some([320, 180]), "the poster replaced");
    assert_eq!(decodes.load(Ordering::SeqCst), 1);
    fs::remove_file(picture::picture_path(&entry.video_path)).unwrap();
    store.backfill(&background.spawner(), &library, |_| true);
    assert!(background.wait_idle(LIMIT));
    assert_eq!(decodes.load(Ordering::SeqCst), 2, "the backfill checks it again, now here");
    assert!(picture::read_stored(&entry.video_path, Stamp::of(&entry)).is_some());
}
