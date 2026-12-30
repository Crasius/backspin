//! The CPU time of a tick on recorded or synthetic masks. Our budget is 200 us, for the mean and for
//! the worst tick (rule `detect`, DT-04), on an optimised build:
//! `cargo test --release -p bsp-detect tick_cost -- --ignored --nocapture`.
//!
//! `BSP_LOCAL_MASKS` names a folder of recorded masks, else the masks are synthetic;
//! `BSP_LOCAL_GAME=<game id>` takes that game's shipped profile in place of THE FINALS'. Synthetic
//! masks exist for THE FINALS, Battlefield 6 and Counter-Strike 2 only.

use std::path::Path;

use bsp_model::detect::ClassMasks;
use bsp_model::time::{Clock, QpcClock, TimeSpan};

use super::Detector;
use super::tests::{at, synthetic_masks, tag_masks};
use crate::masklog::MaskReader;
use crate::profile::{Profile, shipped};
use crate::synthetic::row::{self, Ground, Row};

/// Every fifth frame of the recorded sequences in `dir` (`tools/detect-eval --cache`) made with
/// the profile's regions and colour classes; files of another shape or format are skipped.
fn recorded_masks(profile: &Profile, dir: &Path) -> Vec<Vec<ClassMasks>> {
    let classes = u8::try_from(profile.classes().len()).unwrap();
    let shape: Vec<_> =
        profile.regions().iter().map(|r| ClassMasks::new(r.grid_w, r.grid_h, classes)).collect();
    let mut frames = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "masks"))
        .collect();
    paths.sort();
    for path in paths {
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let Ok(mut reader) = MaskReader::new(file) else { continue };
        let mut masks = reader.blank();
        if masks != shape {
            continue;
        }
        let mut i = 0;
        while reader.read_into(&mut masks).unwrap() {
            if i % 5 == 0 {
                frames.push(masks.clone());
            }
            i += 1;
        }
    }
    frames
}

/// Two minutes with both numbers on uneven ground, then two without a row, in which every tick
/// looks for one.
fn row_masks(profile: &Profile) -> Vec<Vec<ClassMasks>> {
    let shown = vec![row::numbers(profile, Row::of(0), [4, 5], (215.0, Ground::Slope))];
    let bare = vec![row::bare(profile, Ground::Slope)];
    [vec![shown; 1200], vec![bare; 1200]].concat()
}

#[test]
#[ignore = "measure: the CPU time of a detector tick; release mode, --nocapture"]
fn tick_cost() {
    let game = std::env::var("BSP_LOCAL_GAME").unwrap_or_else(|_| "the-finals".to_owned());
    let profile = Profile::for_game(shipped::game(&game), None).expect("the shipped profile loads");
    let (source, frames) = match (std::env::var_os("BSP_LOCAL_MASKS"), game.as_str()) {
        (Some(dir), _) => ("recorded", recorded_masks(&profile, Path::new(&dir))),
        (None, "battlefield-6") => ("synthetic", tag_masks(&profile)),
        (None, "the-finals") => ("synthetic", synthetic_masks(&profile)),
        (None, "cs2") => ("synthetic", row_masks(&profile)),
        (None, _) => panic!("no synthetic masks for {game}: name recorded ones in BSP_LOCAL_MASKS"),
    };
    assert_ne!(frames.len(), 0, "no masks to replay");
    // The detector is deterministic, so every pass feeds tick i the same masks in the same
    // state. A tick whose work is expensive is slow in every pass; a tick the scheduler
    // preempted (wall time includes that) is slow in one pass only. The fastest pass of each
    // tick is therefore its cost, and the slowest of those is the worst tick.
    let mut passes = vec![vec![TimeSpan::ZERO; BENCH_TICKS]; BENCH_PASSES];
    for took in &mut passes {
        replay(&profile, &frames, took);
    }
    let (mut cost_at, mut cost) = (0, TimeSpan::ZERO);
    for i in 0..BENCH_TICKS {
        let fastest = passes.iter().map(|took| took[i]).min().unwrap();
        if fastest > cost {
            (cost_at, cost) = (i, fastest);
        }
    }
    println!("{BENCH_TICKS} ticks on {} {source} frames, {BENCH_PASSES} passes:", frames.len());
    for (pass, took) in passes.iter().enumerate() {
        let mut sorted = took.clone();
        sorted.sort_unstable();
        let total = took.iter().fold(TimeSpan::ZERO, |sum, &t| sum + t);
        let mean = us(total) / f64::from(u32::try_from(BENCH_TICKS).unwrap());
        let (worst_at, worst) = took.iter().copied().enumerate().max_by_key(|&(_, t)| t).unwrap();
        println!(
            "  pass {pass}: mean {mean:.1} us, p50 {:.1}, p99 {:.1}, p99.9 {:.1}, wall worst {:.1} us \
             at tick {worst_at} (its fastest pass {:.1} us)",
            us(sorted[BENCH_TICKS / 2]),
            us(sorted[BENCH_TICKS * 99 / 100]),
            us(sorted[BENCH_TICKS * 999 / 1000]),
            us(worst),
            us(passes.iter().map(|t| t[worst_at]).min().unwrap()),
        );
    }
    println!("  worst tick cost (fastest pass per tick): {:.1} us at tick {cost_at}", us(cost));
}

/// Ticks per benchmark pass: 1000 s of play at 10 ticks a second.
const BENCH_TICKS: usize = 10_000;
/// Replays of the same input; three keep a preemption from hitting one tick in every pass.
const BENCH_PASSES: usize = 3;

/// Wall time of every tick of one replay of `frames` on a fresh detector.
fn replay(profile: &Profile, frames: &[Vec<ClassMasks>], took: &mut [TimeSpan]) {
    let mut detector = Detector::new(profile);
    let clock = QpcClock;
    for (i, slot) in took.iter_mut().enumerate() {
        let masks = &frames[i % frames.len()];
        let start = clock.now();
        let fired = detector.tick(at(i), masks);
        *slot = clock.now().since(start);
        std::hint::black_box(fired);
    }
}

fn us(span: TimeSpan) -> f64 {
    span.as_secs_f64() * 1e6
}
