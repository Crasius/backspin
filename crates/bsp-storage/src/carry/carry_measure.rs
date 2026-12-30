//! What moving a library costs over a line: how fast it goes from the first second to the last, the
//! calls and the processor time (`bsp_cloud::target::s3::hollow`). Two buckets on this PC's loopback,
//! each a program of its own behind one direction of the line; the clips have a length and no bytes on
//! the disk.
//!
//! `BSP_LINE=<Mbit/s of all>,<of one connection>,<round trip in ms>,<thinks in ms>` (that of one
//! connection as `<slowest>-<fastest>` too) or `BSP_LINE=none`,
//! `BSP_SET=owner|<MB of each clip>`, `BSP_CLIPS=<n>`, `BSP_FAILS=<every so many requests>`,
//! `BSP_DELETES=many` for a service that is known to delete many objects with one call, `BSP_SHARE=<folder>`
//! for a move into a folder as a share is one, which is read back before the copies go, and beside it
//! `BSP_CABLE=<Mbit/s>` for the cable of this PC, over which the clips come and go to the share and come back
//! from it.

use std::fs;
use std::sync::Arc;
use std::sync::mpsc::{channel, sync_channel};

use bsp_cloud::limit::Limits;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::s3::hollow::{Counts, Line, Setup};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_cloud::transfer::{Bringing, ClipUpload, Lanes, PART_SIZE, Transfer};
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_cloud::{TargetId, journal};
use bsp_model::time::{Clock as _, QpcClock};
use bsp_model::units::Bitrate;
use bsp_store::library::clip_move::order::Stand;
use bsp_testkit::cpu::{mark, report};

use super::Carrier;
use super::rig::{Bucket, Rig, bucket, end, tools_of};
use crate::deletes::delete_copy;

const MB: u64 = 1_000_000;

fn said(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|own| !own.is_empty())
}

fn line() -> Option<Line> {
    let own = said("BSP_LINE").unwrap_or_else(|| "2500,121,20,100".to_owned());
    (own != "none").then(|| Line::read(&own).expect("a line"))
}

/// The lengths of the clips.
fn set() -> (String, Vec<u64>) {
    let what = said("BSP_SET").unwrap_or_else(|| "owner".to_owned());
    let wanted = said("BSP_CLIPS").map(|own| own.parse().expect("a number"));
    let lens = if what == "owner" {
        // 107 clips of 80 MB to 2.8 GB, 27 GB in all, the big ones between the others.
        let of = |at: u32| {
            let place = f64::from(at * 41 % 107) / 106.0;
            let mb = 80.0 * 35.0_f64.powf(place.powi(6));
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "< 3e9")]
            let own = (mb * 1e6) as u64;
            own
        };
        (0..107).map(of).collect()
    } else {
        // No two of the same length, as clips are.
        let own: u64 = what.parse::<u64>().expect("megabytes") * MB;
        (0..1000).map(|at| own * 9 / 10 + own / 5000 * at).collect::<Vec<_>>()
    };
    let count = wanted.unwrap_or(lens.len());
    (what, lens.into_iter().cycle().take(count).collect())
}

fn rig_of(lens: &[u64]) -> Rig {
    let fails_every = said("BSP_FAILS").map_or(0, |own| own.parse().expect("a number"));
    let setup = Setup { line: line(), fails_every, holds: None };
    Rig::new("measure", (&setup, &setup), (lens, PART_SIZE))
}

/// Runs `moves` and prints what it cost.
fn measured(rig: &Rig, what: &str, moves: impl FnOnce(&Rig)) {
    let (before, began, since) = (rig.y.counts(), mark().unwrap(), QpcClock.now());
    let first = rig.x.counts();
    moves(rig);
    let seconds = QpcClock.now().since(since).as_secs_f64();
    let used = report(&began, &mark().unwrap());
    let (x, y) = (rig.x.counts(), rig.y.counts());
    let clips = f64::from(u32::try_from(rig.clips.len()).unwrap());
    let bytes: u64 = rig.clips.iter().map(|(_, copy)| copy.size.as_bytes()).sum();
    #[expect(clippy::cast_precision_loss, reason = "far below 2^52")]
    let gigabytes = bytes as f64 / 1e9;
    let rate = gigabytes * 8e3 / seconds;
    println!("{what}: {clips} clips, {gigabytes:.1} GB");
    println!(
        "  {seconds:.1} s, {rate:.0} Mbit/s, {:.2} s a clip, {:.2} CPU s/GB, {:.2} cores",
        seconds / clips,
        used.process_seconds() / gigabytes,
        used.process_seconds() / seconds
    );
    steady(&y, before.came.len());
    for (name, now, then) in [("X", &x, &first), ("Y", &y, &before)] {
        let asked = |own: &Counts| own.requests.values().sum::<u64>();
        println!(
            "  {name}: {} connections, {} requests, {:?}",
            now.connections - then.connections,
            asked(now) - asked(then),
            now.requests
        );
    }
    assert_eq!(bucket(rig.x.endpoint()).objects().unwrap().len(), 0, "all of it left X");
}

/// How full the line was in each second of the run.
fn steady(y: &Counts, from: usize) {
    let slots = y.came.get(from.saturating_sub(1)..).unwrap_or_default();
    if slots.is_empty() {
        return;
    }
    let first = slots.iter().position(|own| *own > 0).unwrap_or(0);
    let last = slots.iter().rposition(|own| *own > 0).unwrap_or(0);
    let seconds: Vec<u64> =
        slots[first..=last].chunks(10).map(|own| own.iter().sum::<u64>() * 8 / MB).collect();
    let Some(line) = line() else { return println!("  Mbit/s by second: {seconds:?}") };
    let share = |own: u64| own * 100 / (line.rate() / MB);
    let whole = seconds.iter().sum::<u64>() / u64::try_from(seconds.len()).unwrap();
    // Neither the first two seconds nor the last two and the piece after them.
    let middle = seconds.get(2..seconds.len().saturating_sub(3)).unwrap_or_default();
    let low = middle.iter().filter(|own| share(**own) < 80).count();
    println!(
        "  {} % of the line while bytes went, the worst second {} %, {low} of {} seconds below 80 %",
        share(whole),
        middle.iter().min().map_or(0, |own| share(*own)),
        middle.len()
    );
    println!("  Mbit/s by second: {seconds:?}");
}

/// The carrier: many clips at once, right from bucket to bucket, the copies in the first deleted.
#[test]
#[ignore = "measure: clips from bucket to bucket by the carrier; minutes"]
fn carried() {
    let (what, lens) = set();
    let rig = rig_of(&lens);
    let (told, hears) = channel();
    let time = (Arc::new(QpcClock) as _, Timing::real());
    let told = Box::new(move |shown| drop(told.send(shown)));
    let takes_many = said("BSP_DELETES").is_some_and(|own| own == "many");
    let tools = match said("BSP_SHARE") {
        Some(folder) => {
            let limits = Limits::default();
            if let Some(cable) = said("BSP_CABLE") {
                let rate = Some(Bitrate::from_mbps(cable.parse().expect("a number")));
                limits.up.set(rate);
                limits.down.set(rate);
            }
            let share = ShareTarget::new(&folder, None).unwrap().far_away_held_to(&limits);
            let share = Arc::new(share);
            let journals = rig.dir.join("journals/y");
            let y = Bucket::new("y", journals, Box::new(move || Arc::clone(&share) as _));
            let x = end((&rig.dir, takes_many), ("x", rig.x.endpoint()), &limits);
            tools_of(&rig.dir, [x, y], (time, told))
        }
        None => rig.tools(takes_many, (time, told)),
    };
    let carrier = Carrier::new(tools);
    measured(&rig, &format!("carried, {what}"), |rig| {
        carrier.start(rig.order()).unwrap();
        carrier.rest();
    });
    let end = hears.try_iter().last().flatten().unwrap();
    assert_eq!((end.done, end.failed.len(), end.stand), (end.clips, 0, Stand::Ended));
    let is_on_the_disk = rig.clips.iter().any(|(_, copy)| rig.video(copy).exists());
    assert!(!is_on_the_disk, "no video on the disk");
}

/// As the app moved clips up to 0.8.0: one after another over the disk, the next one's video fetched
/// meanwhile. Without what the app's window and the pipes add between two steps.
#[test]
#[ignore = "measure: clips from bucket to bucket one after another; minutes"]
fn one_after_another() {
    let (what, lens) = set();
    let rig = rig_of(&lens);
    measured(&rig, &format!("one after another, {what}"), |rig| {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let pace = Pace::new(&QpcClock, &stop);
        let (x, y) = (bucket(rig.x.endpoint()), bucket(rig.y.endpoint()));
        let (give, take) = sync_channel(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let give = give;
                let transfer = Transfer::new(&x, &pace, &progress);
                for (id, copy) in &rig.clips {
                    let video = rig.video(copy);
                    let bringing = Bringing { copy, dest: &video, map: None, held: None };
                    transfer.download(bringing, &|_, _| {}).unwrap();
                    give.send((*id, copy, video)).unwrap();
                }
            });
            let own = Progress::new();
            let transfer = Transfer::new(&y, &pace, &own).sharing(Arc::new(Lanes::default()), true);
            for (id, copy, video) in take {
                let own = rig.dir.join("journal.json");
                let up = ClipUpload {
                    clip: id,
                    target: &TargetId::new("y").unwrap(),
                    video: &video,
                    recording: false,
                    journal: &own,
                    checksum: false,
                };
                let now = transfer.upload_clip(&up).unwrap();
                assert!(now.verified);
                journal::remove(&own).unwrap();
                y.stat(&RemoteRef::of_copy(&now)).unwrap();
                delete_copy(&x, id, copy).unwrap();
                fs::remove_file(&video).unwrap();
            }
        });
    });
}
