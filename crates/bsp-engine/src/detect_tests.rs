//! The detector's frame step (rule `testing`): the rate gate, the switch and the hand-off as
//! must-tests, and the allocation-free step over 10,000 frames (RS-ENG-02), on a
//! region pass in memory fed with bsp-detect's synthetic banner crops. The same crops on the GPU:
//! [`gpu`].

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};

use bsp_detect::profile::Profile;
use bsp_detect::synthetic::row::{Ground, Row, bare, numbers};
use bsp_detect::synthetic::{self, Crop};
use bsp_model::detect::ClassMasks;
use bsp_model::event::Event;
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::time::{ManualClock, WallTime};
use bsp_testkit::count_allocations;

use super::*;
use crate::control::CONTROL_MESSAGES;

/// A frame period at 60 fps in 100 ns.
const FRAME_60: i64 = 166_667;

pub(super) fn finals() -> GameProfile {
    bsp_games::catalog().by_id(&GameId::new("the-finals")).cloned().unwrap()
}

/// The HUD of a registered game in its first language.
fn first_hud(game: &GameId) -> Option<Hud<'static>> {
    bsp_games::by_id(game).map(|game| Hud { game, language: None })
}

/// THE FINALS' HUD in its first language, the shipped profile of the tests.
pub(super) fn finals_hud() -> Option<Hud<'static>> {
    first_hud(&GameId::new("the-finals"))
}

fn finals_profile() -> Profile {
    finals_hud().expect("THE FINALS is registered").load().expect("its profile loads")
}

/// Frame `n` of a 60 fps game.
pub(super) fn frame_at(n: i64) -> Timestamp {
    Timestamp::from_hns(10_000_000 + n * FRAME_60)
}

/// Pass `k` of a detector ticked exactly at its rate.
fn pass_at(k: i64) -> Timestamp {
    Timestamp::from_hns(10_000_000) + SLOT.mul(k)
}

/// The crops' colour of class `class`: the one of `WHITE`, `ENEMY` and `TEAM` it matches.
fn colour_of(profile: &Profile, class: u8) -> [u8; 3] {
    let class = &profile.classes()[usize::from(class)];
    let matches = |[r, g, b]: &[u8; 3]| class.matches(f32::from(*r), f32::from(*g), f32::from(*b));
    [synthetic::WHITE, synthetic::ENEMY, synthetic::TEAM].into_iter().find(matches).unwrap()
}

/// The masks of a banner of every action of the profile, its name in its class's colour, then
/// of plain noise (index [`NOISE`]).
fn crops(profile: &Profile) -> Vec<ClassMasks> {
    let banners = profile.banner().unwrap().actions.iter().map(|action| {
        synthetic::banner(profile, &action.mask, colour_of(profile, action.name_class), 0)
            .masks(profile)
    });
    banners.chain([Crop::noise(profile, 7).masks(profile)]).collect()
}

/// The `ELIMINATED` banner and the noise in [`crops`].
pub(super) const ELIMINATED: usize = 0;
pub(super) const NOISE: usize = 3;

/// The region pass in memory: a submit queues the masks of crop `frame` as the banner region's;
/// the second poll after it hands them out, like a GPU a frame behind, with the other regions
/// blank; a fourth pending pass overwrites the oldest.
pub(super) struct MemoryPass {
    crops: Vec<ClassMasks>,
    /// Blank masks of every region of the profile.
    blank: Vec<ClassMasks>,
    pending: [Option<(u64, Timestamp, usize, u8)>; 3],
    seq: u64,
    submits: usize,
    polls: usize,
    dropped: u64,
}

impl MemoryPass {
    pub(super) fn new(profile: &Profile) -> Self {
        Self::of(profile, crops(profile))
    }

    /// The pass that shows `crops` as the first region's masks.
    fn of(profile: &Profile, crops: Vec<ClassMasks>) -> Self {
        let classes = u8::try_from(profile.classes().len()).unwrap();
        let blank = profile
            .regions()
            .iter()
            .map(|r| ClassMasks::new(r.grid_w, r.grid_h, classes))
            .collect();
        Self { crops, blank, pending: [None; 3], seq: 0, submits: 0, polls: 0, dropped: 0 }
    }

    fn oldest(&mut self) -> Option<&mut Option<(u64, Timestamp, usize, u8)>> {
        let seq = |slot: &Option<(u64, Timestamp, usize, u8)>| slot.map_or(u64::MAX, |p| p.0);
        self.pending.iter_mut().filter(|slot| slot.is_some()).min_by_key(|slot| seq(slot))
    }
}

impl RegionPass for MemoryPass {
    type Frame = usize;

    fn masks(&self) -> Vec<ClassMasks> {
        self.blank.clone()
    }

    /// Frames in memory are SDR already.
    fn set_tone(&mut self, _state: bsp_gpu::ToneState) {}

    fn submit(&mut self, frame: &usize, tag: Timestamp) -> Result<(), GpuError> {
        self.submits += 1;
        self.seq += 1;
        let entry = Some((self.seq, tag, *frame, 0));
        if let Some(free) = self.pending.iter_mut().find(|slot| slot.is_none()) {
            *free = entry;
        } else if let Some(oldest) = self.oldest() {
            *oldest = entry;
            self.dropped += 1;
        }
        Ok(())
    }

    fn poll(&mut self, out: &mut [ClassMasks]) -> Result<Option<Timestamp>, GpuError> {
        self.polls += 1;
        let Some(slot) = self.oldest() else { return Ok(None) };
        let Some((seq, tag, frame, polls)) = *slot else { return Ok(None) };
        if polls == 0 {
            *slot = Some((seq, tag, frame, 1));
            return Ok(None);
        }
        *slot = None;
        out[0].words_mut().copy_from_slice(self.crops[frame].words());
        Ok(Some(tag))
    }

    fn dropped(&self) -> u64 {
        self.dropped
    }

    fn take_mean_gpu_us(&mut self) -> Option<u32> {
        None
    }
}

/// The test's ends of a detector's wiring.
pub(super) struct Links {
    pub(super) switch: Arc<Switch>,
    pub(super) events: Receiver<ControlMessage>,
    counters: Arc<StageCounters>,
}

pub(super) fn wiring(channel: usize, clock: SharedClock) -> (Wiring, Links) {
    let (sender, events) = mpsc::sync_channel(channel);
    let switch = Arc::new(Switch::default());
    switch.on.store(true, Ordering::Relaxed);
    let counters = Arc::new(StageCounters::default());
    let counted = Arc::clone(&counters);
    let game = GameId::new("the-finals");
    let wiring =
        Wiring { game, switch: Arc::clone(&switch), events: sender, clock, counters: counted };
    (wiring, Links { switch, events, counters })
}

pub(super) fn manual_clock() -> SharedClock {
    SharedClock::new(Arc::new(ManualClock::new(Timestamp::default(), WallTime::default())))
}

/// The THE FINALS detector on the pass in memory, its events into a channel of `channel`.
fn in_memory(channel: usize) -> (LiveDetector<MemoryPass>, Links) {
    let (wiring, links) = wiring(channel, manual_clock());
    let detector =
        setup(&finals(), finals_hud(), |profile| Ok(MemoryPass::new(profile)), wiring).unwrap();
    (detector, links)
}

/// Shows crop `crop` on the 60 fps frames `frames`.
fn show(detector: &mut LiveDetector<MemoryPass>, crop: usize, frames: std::ops::Range<i64>) {
    for n in frames {
        detector.on_frame(&crop, frame_at(n));
    }
}

pub(super) fn detected(events: &Receiver<ControlMessage>) -> Vec<Event> {
    let detected = |message| match message {
        ControlMessage::Detected(game, event) => {
            assert_eq!(game.as_str(), "the-finals", "each event names the run's game");
            Some(event)
        }
        _ => None,
    };
    events.try_iter().filter_map(detected).collect()
}

fn count(counter: &std::sync::atomic::AtomicU64) -> u64 {
    counter.load(Ordering::Relaxed)
}

#[test]
fn the_gate_admits_the_first_frame_of_each_100_ms_slot_and_no_frame_twice() {
    let mut gate = RateGate::default();
    // 240 fps from 0.5 s to 10.5 s: one pass in each of 100 slots, at most 10 in any second.
    let admitted: Vec<Timestamp> = (0..2_400)
        .map(|n| Timestamp::from_hns(5_000_000 + n * 41_667))
        .filter(|&t| gate.admit(t))
        .collect();
    assert_eq!(admitted.len(), 100);
    for second in 0..11 {
        let start = Timestamp::from_hns(second * 10_000_000);
        let within = admitted.iter().filter(|&&t| t >= start && t.since(start).as_millis() < 1_000);
        assert!(within.count() <= 10, "second {second}");
    }
    // The same frame again, a later frame of the same slot and a late frame get no pass.
    let mut gate = RateGate::default();
    let t = Timestamp::from_hns(123_400_000);
    assert!(gate.admit(t));
    assert!(!gate.admit(t));
    assert!(!gate.admit(t + TimeSpan::from_millis(50)));
    assert!(!gate.admit(t - TimeSpan::from_millis(300)));
    assert!(gate.admit(t + TimeSpan::from_millis(70)));
}

#[test]
fn a_gap_in_the_frames_skips_its_slots_instead_of_bursting() {
    let mut gate = RateGate::default();
    let before: Vec<i64> = (0..60).filter(|&n| gate.admit(frame_at(n))).collect();
    assert_eq!(before.len(), 10, "{before:?}");
    // Nothing for 4 s, then 60 fps again: one pass at the first frame, the next a slot later.
    let after: Vec<i64> = (300..360).filter(|&n| gate.admit(frame_at(n))).collect();
    assert_eq!(after.len(), 10, "{after:?}");
    assert_eq!(after[0], 300);
    assert!(after.windows(2).all(|pair| pair[1] - pair[0] >= 5), "{after:?}");
}

#[test]
fn the_detector_runs_for_a_detector_game_unless_auto_clips_are_off_for_it() {
    let catalog = bsp_games::catalog();
    let cs2 = catalog.by_id(&GameId::new("cs2")).unwrap();
    let finals = finals();
    let integration = bsp_games::by_id(&finals.id);
    let mut settings = Settings::default();
    assert!(runs_for(&finals, integration, &settings));
    assert!(!runs_for(cs2, bsp_games::by_id(&cs2.id), &settings), "CS2 without its integration");
    settings.integrations.installed.insert(cs2.id.clone());
    let own = bsp_games::by_id(&cs2.id);
    assert!(runs_for(cs2, own, &settings), "for what its payloads lack");
    settings.auto_clips.disabled_games = vec![cs2.id.clone()];
    assert!(!runs_for(cs2, own, &settings));
    assert!(runs_for(&finals, integration, &settings), "another game's switch leaves it on");
    settings.auto_clips.disabled_games = vec![finals.id.clone()];
    assert!(!runs_for(&finals, integration, &settings));
    let owners = GameProfile { sources: Vec::new(), ..finals };
    assert!(!runs_for(&owners, integration, &Settings::default()), "the user's entry wins");
}

/// A game with a match report and screen rules: the detector runs only while the report's
/// switch is off (module doc, When).
#[test]
fn the_detector_of_a_game_whose_match_report_runs_stays_off() {
    let catalog = bsp_games::catalog();
    let valorant = catalog.by_id(&GameId::new("valorant")).unwrap();
    assert!(
        valorant.has_source(GameSource::MatchReport)
            && valorant.has_source(GameSource::ScreenRules)
    );
    let integration = bsp_games::by_id(&valorant.id);
    let mut settings = Settings::default();
    let off = "the report is off by default: the kill banner runs";
    assert!(runs_for(valorant, integration, &settings), "{off}");
    settings.integrations.set_report(&valorant.id, true, false);
    assert!(!runs_for(valorant, integration, &settings), "the report on: no live clip beside it");
}

#[test]
fn a_switched_off_detector_runs_no_pass_no_poll_and_no_tick() {
    let (mut detector, links) = in_memory(CONTROL_MESSAGES);
    links.switch.on.store(false, Ordering::Relaxed);
    show(&mut detector, ELIMINATED, 0..600);
    assert_eq!((detector.pass.submits, detector.pass.polls), (0, 0));
    let events = detected(&links.events);
    assert!(events.is_empty(), "{events:?}");
    links.switch.on.store(true, Ordering::Relaxed);
    show(&mut detector, ELIMINATED, 600..660);
    assert_eq!(detector.pass.submits, 10);
    assert_eq!(detected(&links.events).len(), 1);
}

#[test]
fn switched_on_again_the_detector_starts_fresh_and_skips_older_passes() {
    let (mut detector, links) = in_memory(CONTROL_MESSAGES);
    // Two passes of the banner are read and a third is pending when the user switches it off;
    // a third hit would fire.
    show(&mut detector, ELIMINATED, 0..13);
    links.switch.on.store(false, Ordering::Relaxed);
    show(&mut detector, ELIMINATED, 13..600);
    links.switch.on.store(true, Ordering::Relaxed);
    show(&mut detector, ELIMINATED, 600..700);
    let events = detected(&links.events);
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].time >= frame_at(600), "the event's run began after the switch");
}

/// Module doc, Numbers: Counter-Strike 2's profile reads only numbers. No pass runs until the
/// game's code wants them; then a change of them reaches the control thread with its game and
/// its form, and a new look reads anew what the last one read. Nothing of it allocates.
#[test]
fn numbers_are_read_only_while_the_game_wants_them() {
    const BARE: usize = 3;
    let cs2 = bsp_games::catalog().by_id(&GameId::new("cs2")).cloned().unwrap();
    let (mut wiring, links) = wiring(CONTROL_MESSAGES, manual_clock());
    wiring.game = cs2.id.clone();
    let pass = |profile: &Profile| {
        let light = (215.0, Ground::Even(35.0));
        let rows = [[5, 5], [2, 3], [1, 3]].map(|own| numbers(profile, Row::of(0), own, light));
        let bare = bare(profile, Ground::Even(35.0));
        Ok(MemoryPass::of(profile, rows.into_iter().chain([bare]).collect()))
    };
    let mut detector = setup(&cs2, first_hud(&cs2.id), pass, wiring).unwrap();
    let counted = || {
        let counted = |message| match message {
            ControlMessage::Counted(game, counts, form) => {
                assert_eq!((game.as_str(), &*form), ("cs2", "small"));
                Some([counts.left.value, counts.right.value])
            }
            _ => None,
        };
        links.events.try_iter().filter_map(counted).collect::<Vec<_>>()
    };
    show(&mut detector, 0, 0..600);
    assert_eq!((detector.pass.submits, detector.pass.polls), (0, 0), "nobody asked");

    links.switch.look.store(true, Ordering::Relaxed);
    let ((), allocations) = count_allocations(|| {
        // Long enough for both searches of the row, at 10 passes a second.
        show(&mut detector, 0, 600..12_600);
        show(&mut detector, 1, 12_600..12_660);
        show(&mut detector, 2, 12_660..12_720);
        links.switch.look.store(false, Ordering::Relaxed);
        show(&mut detector, BARE, 12_720..13_320);
    });
    assert_eq!(allocations, 0);
    assert_eq!(counted(), [[5, 5], [2, 3], [1, 3]]);
    let submits = detector.pass.submits;
    show(&mut detector, BARE, 13_320..13_920);
    assert_eq!(detector.pass.submits, submits, "the look is over");

    links.switch.look.store(true, Ordering::Relaxed);
    show(&mut detector, 2, 13_920..13_980);
    assert_eq!(counted(), [[1, 3]], "read anew at the known place");
    assert_eq!(count(&links.counters.detector_events), 4);
}

#[test]
fn a_full_control_channel_drops_the_event_and_counts_it() {
    let (mut detector, links) = in_memory(1);
    // A banner fires, the noise re-arms (15 empty ticks), the banner fires again.
    show(&mut detector, ELIMINATED, 0..120);
    show(&mut detector, NOISE, 120..240);
    show(&mut detector, ELIMINATED, 240..360);
    assert_eq!(count(&links.counters.detector_events), 1);
    assert_eq!(count(&links.counters.detector_results_lost), 1);
    assert_eq!(detected(&links.events).len(), 1, "the channel holds the first");
}

#[test]
fn overwritten_passes_count_as_lost_results() {
    let (mut detector, links) = in_memory(CONTROL_MESSAGES);
    // Four passes submitted without a poll between them: the oldest is overwritten.
    for k in 0..4 {
        assert!(detector.submit_due(&NOISE, pass_at(k)));
    }
    detector.publish();
    assert_eq!(count(&links.counters.detector_results_lost), 1);
}

#[test]
fn the_frame_step_allocates_nothing_over_10_000_frames_with_events_firing() {
    let (mut detector, links) = in_memory(CONTROL_MESSAGES);
    // Each crop holds for 2 s (20 passes): every banner fires, the noise re-arms.
    let crop = |n: i64| usize::try_from(n / 120).unwrap() % (NOISE + 1);
    let mut received = 0_u64;
    let mut step = |n: i64| {
        detector.on_frame(&crop(n), frame_at(n));
        if n % 60 == 0 {
            detector.publish();
        }
        received += u64::try_from(links.events.try_iter().count()).unwrap();
    };
    for n in 0..1_000 {
        step(n);
    }
    let ((), allocations) = count_allocations(|| {
        for n in 1_000..11_000 {
            step(n);
        }
    });
    assert_eq!(allocations, 0);
    assert!(received > 40, "{received} events");
    assert_eq!(count(&links.counters.detector_events), received);
    assert_eq!(count(&links.counters.detector_results_lost), 0);
}

#[path = "detect_gpu_tests.rs"]
mod gpu;
