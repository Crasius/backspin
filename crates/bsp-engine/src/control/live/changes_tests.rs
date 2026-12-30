//! Live changes on a session without threads (module doc of `changes`): the ring's budget and span
//! follow at once or, after a lower bitrate, a buffer length later; the rate control's change is
//! remembered for the sidecars. No encoder thread and no capture run, so the rate and the cursor
//! have nobody to tell, which a session meets during a rebuild.

use std::sync::Arc;

use bsp_media::codec::FrameSample;
use bsp_model::settings::RateControl;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use super::super::Live;
use super::{apply, apply_holding, follow_budget};
use crate::clips::timeline::SessionSpecs;
use crate::config::{LiveChange, RingPlan};
use crate::ring::SharedRing;
use crate::ring::spill::{FILE_IO, SSD_BLOCK, file_ring};

const SLOWER: Option<RateControl> = Some(RateControl::Bitrate(Bitrate::from_mbps(10)));

fn at(secs: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_secs(secs)
}

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

fn mib(mib: u64) -> ByteSize {
    ByteSize::from_mib(mib)
}

/// A session whose ring of `budget` and `span` got `filled` seconds of 60 fps video from time 0:
/// 2 kB a frame, a keyframe every second.
fn live(budget: ByteSize, span: TimeSpan, filled: i64) -> Live {
    let ring = SharedRing::new(budget, span);
    for n in 0..filled * 60 {
        ring.push_video(
            Timestamp::from_hns(n * 10_000_000 / 60),
            n % 60 == 0,
            FrameSample::Whole(&[7; 2_000]),
        );
    }
    Live::without_threads(Arc::new(ring), Arc::new(SessionSpecs::default()))
}

fn ring_only(budget: ByteSize, span: TimeSpan) -> LiveChange {
    LiveChange { ring: Some((budget, span)), ..LiveChange::default() }
}

#[test]
fn a_lower_bitrate_keeps_the_rings_budget_until_the_old_packets_left() {
    let (span, large, small) = (secs(60), mib(16), mib(4));
    let mut live = live(large, span, 90);
    let held = live.ring().outer().buffer_span;
    assert!(held >= secs(59), "{held}");

    let change = LiveChange { rate: SLOWER, ring: Some((small, span)), ..LiveChange::default() };
    apply(&mut live, &change, at(90)).unwrap();
    assert_eq!(live.rate_changed(), Some(at(90)));
    assert_eq!(live.ring().budget(), large, "the old packets keep the budget they need");
    assert_eq!(live.ring().outer().buffer_span, held, "nothing left the ring");

    follow_budget(&mut live, at(149));
    assert_eq!(live.ring().budget(), large, "a second before the buffer length passed");
    follow_budget(&mut live, at(150));
    assert_eq!(live.ring().budget(), small);
    // This ring got nothing new meanwhile, so the smaller budget cuts what a running one's span
    // let go by now.
    assert!(live.ring().outer().buffer_span < held);
    follow_budget(&mut live, at(151));
    assert_eq!(live.ring().budget(), small);
}

#[test]
fn a_span_alone_takes_its_budget_at_once_and_waits_behind_a_lower_bitrate() {
    let mut live = live(mib(16), secs(60), 90);
    // Shorter: the oldest GOPs go at once, and so does the budget.
    apply(&mut live, &ring_only(mib(8), secs(30)), at(90)).unwrap();
    assert_eq!(live.ring().budget(), mib(8));
    let span = live.ring().outer().buffer_span;
    assert!(span >= secs(29) && span <= secs(31), "{span}");
    assert_eq!(live.rate_changed(), None, "the rate control did not change");

    // Longer: at once, and nothing leaves.
    apply(&mut live, &ring_only(mib(32), secs(120)), at(91)).unwrap();
    assert_eq!(live.ring().budget(), mib(32));
    assert_eq!(live.ring().outer().buffer_span, span);

    // A lower bitrate waits, and a shorter span after it waits with it, from its own time.
    let slower =
        LiveChange { rate: SLOWER, ring: Some((mib(8), secs(120))), ..LiveChange::default() };
    apply(&mut live, &slower, at(92)).unwrap();
    apply(&mut live, &ring_only(mib(2), secs(20)), at(100)).unwrap();
    assert_eq!(live.ring().budget(), mib(32));
    let span = live.ring().outer().buffer_span;
    assert!(span >= secs(19) && span <= secs(21), "the span itself changed at once: {span}");
    follow_budget(&mut live, at(119));
    assert_eq!(live.ring().budget(), mib(32));
    follow_budget(&mut live, at(120));
    assert_eq!(live.ring().budget(), mib(2));
}

#[test]
fn a_larger_budget_is_taken_at_once_and_ends_a_wait() {
    let mut live = live(mib(16), secs(60), 10);
    let slower =
        LiveChange { rate: SLOWER, ring: Some((mib(4), secs(60))), ..LiveChange::default() };
    apply(&mut live, &slower, at(10)).unwrap();
    assert_eq!(live.ring().budget(), mib(16));

    let rate = Some(RateControl::Bitrate(Bitrate::from_mbps(80)));
    let faster = LiveChange { rate, ring: Some((mib(24), secs(60))), ..LiveChange::default() };
    apply(&mut live, &faster, at(20)).unwrap();
    assert_eq!(live.ring().budget(), mib(24));
    assert_eq!(live.rate_changed(), Some(at(20)));
    follow_budget(&mut live, at(1_000));
    assert_eq!(live.ring().budget(), mib(24), "the smaller budget no longer waits");
}

/// A session in SSD mode on `plan`, its ring file in a folder of the test's own (whatever its
/// drive is), with `filled` seconds of video as [`live`] pushes them. The folder goes with the
/// returned guard.
fn live_on_file(name: &str, plan: RingPlan, filled: i64) -> (impl Drop, Live) {
    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _gone = std::fs::remove_dir_all(&self.0);
        }
    }
    let root = std::env::temp_dir().join(format!("bsp-hold-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&root);
    let paths =
        bsp_store::AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let clock = ManualClock::new(Timestamp::default(), WallTime::default());
    let clock = crate::clock::SharedClock::new(Arc::new(clock));
    let (ring, spill) = file_ring(plan, &paths, &clock, (SSD_BLOCK, FILE_IO)).unwrap();
    let ring = SharedRing::of(ring);
    for n in 0..filled * 60 {
        ring.push_video(
            Timestamp::from_hns(n * 10_000_000 / 60),
            n % 60 == 0,
            FrameSample::Whole(&[7; 2_000]),
        );
    }
    let mut live = Live::without_threads(Arc::new(ring), Arc::new(SessionSpecs::default()));
    live.spill = Some(spill);
    (Folder(root), live)
}

fn plan(span: TimeSpan, budget: ByteSize) -> RingPlan {
    RingPlan { span, budget }
}

/// The hold comes with the report's switch and grows the ring, a new bitrate re-budgets
/// the held span and never shrinks the ring to the user's length, and the switch releases it.
#[test]
fn a_hold_grows_the_ring_a_new_bitrate_keeps_the_held_span_and_the_switch_releases_it() {
    let owner = plan(secs(30), mib(16));
    let held = plan(secs(300), mib(64));
    let (_folder, mut live) = live_on_file("grow", owner, 60);
    let span_of = |live: &Live| live.ring().outer().buffer_span;
    assert!(span_of(&live) <= secs(31), "the user's 30 s: {}", span_of(&live));
    assert_eq!(live.held(), None);

    // The report is switched on: no other change, the ring takes the match's plan.
    apply_holding(&mut live, &LiveChange::default(), (owner, Some(held)), at(60)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (Some(secs(300)), mib(64)));
    // Nothing changed: nothing is done again.
    apply_holding(&mut live, &LiveChange::default(), (owner, Some(held)), at(61)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (Some(secs(300)), mib(64)));

    // A higher bitrate: the settings' ring step names the user's plan, the run's plan holds.
    let rate = Some(RateControl::Bitrate(Bitrate::from_mbps(80)));
    let faster = LiveChange { rate, ring: Some((mib(32), secs(30))), ..LiveChange::default() };
    let (owner, held) = (plan(secs(30), mib(32)), plan(secs(300), mib(128)));
    apply_holding(&mut live, &faster, (owner, Some(held)), at(62)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (Some(secs(300)), mib(128)));
    assert_eq!(live.rate_changed(), Some(at(62)));
    for n in 60 * 60..200 * 60 {
        live.ring().push_video(
            Timestamp::from_hns(n * 10_000_000 / 60),
            n % 60 == 0,
            FrameSample::Whole(&[7; 2_000]),
        );
    }
    assert!(span_of(&live) > secs(150), "the ring keeps more than the user's: {}", span_of(&live));

    // The switch goes off: the user's plan at once.
    apply_holding(&mut live, &LiveChange::default(), (owner, None), at(200)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (None, mib(32)));
    assert!(span_of(&live) <= secs(31), "{}", span_of(&live));
}

/// A ring in memory never takes the plan that holds a match, and its changes are the
/// user's as before.
#[test]
fn a_ring_in_memory_never_holds_a_match() {
    let mut live = live(mib(16), secs(60), 10);
    let (owner, held) = (plan(secs(60), mib(16)), plan(secs(600), mib(160)));
    apply_holding(&mut live, &LiveChange::default(), (owner, Some(held)), at(10)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (None, mib(16)));
    let longer = plan(secs(120), mib(32));
    apply_holding(&mut live, &ring_only(mib(32), secs(120)), (longer, Some(held)), at(11)).unwrap();
    assert_eq!((live.held(), live.ring().budget()), (None, mib(32)));
}
