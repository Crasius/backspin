//! The tick's budget (rule `detect`, DT-04; RS-ENG-02): no allocation after warm-up, and a
//! benchmark of its CPU cost on recorded or synthetic masks.

use std::path::Path;

use bsp_model::detect::ClassMasks;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::Detector;
use crate::masklog::MaskReader;
use crate::profile::{Profile, shipped};
use crate::synthetic::{
    BAR, Crop, ENEMY, HEADER, MARKER, Strokes, TEAM, WHITE, banner, dead_masks, line_top,
    marker_masks, off_centre_shift,
};

/// Banners of every action, a name in the wrong colour, a banner off centre and plain noise,
/// each with the dead-state elements gone, then the banners again with both shown; the kill
/// marker shows on every other frame.
fn synthetic_masks(profile: &Profile) -> Vec<Vec<ClassMasks>> {
    let actions = &profile.banner().unwrap().actions;
    let mut crops: Vec<Crop> = actions
        .iter()
        .map(|a| banner(profile, &a.mask, if a.word == "REVIVE" { TEAM } else { ENEMY }, 0))
        .collect();
    crops.push(banner(profile, &actions[0].mask, TEAM, 0));
    crops.push(banner(profile, &actions[0].mask, ENEMY, off_centre_shift(profile)));
    crops.push(Crop::noise(profile, 7));
    let frame = |crop: &Crop, lit: f32| {
        let mut masks = vec![crop.masks(profile)];
        masks.push(dead_masks(profile, 0, BAR, lit, 0.0));
        masks.push(dead_masks(profile, 1, HEADER, lit, 0.0));
        masks
    };
    let alive = crops.iter().map(|c| frame(c, 0.0));
    let dead = crops.iter().take(actions.len()).map(|c| frame(c, 1.0));
    let mut frames: Vec<_> = alive.chain(dead).collect();
    for (i, masks) in frames.iter_mut().enumerate() {
        let strokes = (i % 2 == 0).then(|| Strokes::of(profile, MARKER, 9));
        masks.push(marker_masks(profile, strokes));
    }
    frames
}

/// Rows of score tags on dark ground (Battlefield 6's profile): each tag alone, a kill
/// tag with a count beside it, the assist tag with its second word left of a kill tag, a kill
/// tag between busy rows above and below, and empty ground.
fn tag_masks(profile: &Profile) -> Vec<Vec<ClassMasks>> {
    const GROUND: [u8; 3] = [40, 44, 48];
    let spec = profile.banner().unwrap();
    let top = line_top(profile) - usize::from(spec.word.line_pad);
    let mask = |word: &str| &spec.actions.iter().find(|a| a.word == word).unwrap().mask;
    let tag = |crop: &mut Crop, word: &str, left: usize| {
        crop.draw_mask(mask(word), left, top, WHITE);
        left + usize::from(mask(word).width())
    };
    let mut crops = Vec::new();
    for word in ["KILL", "HEADSHOT"] {
        let mut crop = Crop::even(profile, GROUND);
        tag(&mut crop, word, 300);
        crops.push(crop);
    }
    let mut counted = Crop::even(profile, GROUND);
    let end = tag(&mut counted, "KILL", 200);
    counted.draw_name(end + 7, 2, WHITE);
    crops.push(counted);
    let mut row = Crop::even(profile, GROUND);
    let end = tag(&mut row, "DAMAGE ASSIST", 60);
    let end = row.draw_name(end + 9, 5, WHITE);
    tag(&mut row, "KILL", end + 29);
    crops.push(row);
    let mut busy = Crop::even(profile, GROUND);
    for line in [top - 40, top + 40] {
        for left in (10..400).step_by(60) {
            busy.draw_mask(mask("KILL"), left, line, WHITE);
        }
    }
    tag(&mut busy, "KILL", 300);
    crops.push(busy);
    crops.push(Crop::even(profile, GROUND));
    crops.iter().map(|crop| vec![crop.masks(profile)]).collect()
}

fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

#[test]
fn a_tick_allocates_nothing_after_warm_up() {
    let profile = shipped::the_finals();
    let frames = synthetic_masks(&profile);
    let mut detector = Detector::new(&profile);
    for (i, masks) in frames.iter().enumerate() {
        detector.tick(at(i), masks);
    }
    // Each frame holds for 20 ticks, so banners fire, clear and re-arm throughout.
    let (events, allocations) = count_allocations(|| {
        (0..10_000)
            .filter(|&i| detector.tick(at(i), &frames[(i / 20) % frames.len()]).is_some())
            .count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}

/// The same on a row of tags: the layout of words alone and the ranks walk their own paths.
#[test]
fn a_tick_on_a_row_of_tags_allocates_nothing_after_warm_up() {
    let profile = shipped::battlefield_6();
    let frames = tag_masks(&profile);
    let mut detector = Detector::new(&profile);
    for (i, masks) in frames.iter().enumerate() {
        detector.tick(at(i), masks);
    }
    let (events, allocations) = count_allocations(|| {
        (0..10_000)
            .filter(|&i| detector.tick(at(i), &frames[(i / 20) % frames.len()]).is_some())
            .count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}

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

#[test]
#[ignore = "bench: release mode on request, `cargo test --release -p bsp-detect -- --ignored bench`; \
            BSP_LOCAL_MASKS names a folder of recorded masks, else synthetic masks; \
            BSP_LOCAL_GAME=<game id> takes that game's shipped profile in place of THE FINALS'; \
            synthetic masks exist for THE FINALS and Battlefield 6 only"]
fn bench_tick_cost() {
    let game = std::env::var("BSP_LOCAL_GAME").unwrap_or_else(|_| "the-finals".to_owned());
    let profile = Profile::for_game(shipped::game(&game), None).expect("the shipped profile loads");
    let (source, frames) = match (std::env::var_os("BSP_LOCAL_MASKS"), game.as_str()) {
        (Some(dir), _) => ("recorded", recorded_masks(&profile, Path::new(&dir))),
        (None, "battlefield-6") => ("synthetic", tag_masks(&profile)),
        (None, "the-finals") => ("synthetic", synthetic_masks(&profile)),
        (None, _) => panic!("no synthetic masks for {game}: name recorded ones in BSP_LOCAL_MASKS"),
    };
    assert_ne!(frames.len(), 0, "no masks to replay");
    // The detector is deterministic, so every pass feeds tick i the same masks in the same
    // state. A tick whose work is expensive is slow in every pass; a tick the scheduler
    // preempted (wall time includes that) is slow in one pass only. The fastest pass of each
    // tick is therefore its cost, and the slowest of those is the worst tick DT-04 bounds.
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
    let mut means = Vec::with_capacity(BENCH_PASSES);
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
        means.push(mean);
    }
    println!("  worst tick cost (fastest pass per tick): {:.1} us at tick {cost_at}", us(cost));
    // Our budget (DT-04), meaningful only for an optimised build.
    if !cfg!(debug_assertions) {
        assert!(means.iter().all(|&m| m < 200.0), "mean tick over the 200 us budget: {means:?}");
        assert!(
            us(cost) < 200.0,
            "tick {cost_at} costs {:.1} us, over the 200 us budget",
            us(cost)
        );
    }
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
