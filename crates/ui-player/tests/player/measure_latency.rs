//! Open and seek latency of the player on a generated clip, for performance reports ("Open to the
//! first frame", "Exact seek to a GOP's last frame"). The clip is the fixture's three GOPs
//! repeated, so the run needs no recorded clip and compares two builds on the same bytes, on the
//! real adapter's decoder. `BSP_PLAYER_CLIP` names a recorded clip whose opening is measured in its
//! place, one after the other as "Next" opens them. Run it in release, alone: `cargo test --release -p
//! ui-player --test player -- --ignored latency --nocapture`.

use std::path::{Path, PathBuf};

use bsp_media::test_support::{FRAMES, TempDir, fixture, frames};
use bsp_media::{ClipTrack, ClipWriter, Sample};
use bsp_model::time::{Clock, QpcClock, TimeSpan};

use crate::support::Rig;

/// How often the fixture's 90 frames repeat in the clip: 30 s, 30 GOPs.
const REPEATS: usize = 10;
/// Opens measured, each followed by one seek per entry of [`SEEK_GOPS`].
const ROUNDS: usize = 30;
/// The GOPs whose last frame a seek asks for, each in another GOP than the one before, so every
/// seek decodes its whole GOP from the keyframe (as `local.rs` does on recorded clips).
const SEEK_GOPS: [usize; 3] = [3, 7, 5];
/// The fixture's GOP.
const GOP: usize = 30;

/// The fixture's video [`REPEATS`] times in a row as one fast-start clip; every repeat starts on
/// a keyframe, so the stream decodes.
fn write_long_clip(path: &Path) {
    let fx = fixture();
    let ticks = fx.frame_ticks();
    let samples: Vec<Sample<'_>> = (0..FRAMES * REPEATS)
        .map(|n| Sample {
            data: &fx.frames[n % FRAMES],
            pts: i64::try_from(n).unwrap() * ticks,
            duration: u32::try_from(ticks).unwrap(),
            keyframe: fx.keyframes[n % FRAMES],
        })
        .collect();
    let tracks = [ClipTrack { spec: &fx.video, samples: &samples }];
    ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap();
}

/// The median, the least and the most of `spans`, in microseconds.
fn summary(spans: &mut [TimeSpan]) -> String {
    spans.sort_unstable();
    let micros = |span: &TimeSpan| span.as_hns() / 10;
    format!(
        "median {} us, min {} us, max {} us over {} runs",
        micros(&spans[spans.len() / 2]),
        micros(spans.first().unwrap()),
        micros(spans.last().unwrap()),
        spans.len(),
    )
}

#[test]
#[ignore = "measure: open and seek latency of a generated clip on the real clock, for a performance report"]
fn open_and_seek_latency_of_a_generated_clip() {
    let dir = TempDir::new("latency");
    let recorded = std::env::var_os("BSP_PLAYER_CLIP").map(PathBuf::from);
    let path = recorded.clone().unwrap_or_else(|| {
        let path = dir.join("long.mp4");
        write_long_clip(&path);
        path
    });
    let (mut opens, mut seeks) = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        let started = QpcClock.now();
        let mut rig = Rig::open_for_measuring(&path);
        opens.push(QpcClock.now().since(started));
        for gop in SEEK_GOPS.into_iter().filter(|_| recorded.is_none()) {
            let target = gop * GOP + GOP - 1;
            let at = frames(i64::try_from(target).unwrap());
            let started = QpcClock.now();
            rig.player().seek(at);
            rig.settle_on(target);
            seeks.push(QpcClock.now().since(started));
        }
    }
    eprintln!("open to the first frame: {}", summary(&mut opens));
    if !seeks.is_empty() {
        eprintln!("exact seek to a GOP's last frame ({GOP} frames): {}", summary(&mut seeks));
    }
}
