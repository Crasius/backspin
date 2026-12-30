use std::sync::Arc;

use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use rtrb::{Producer, RingBuffer};

use super::{MixFeed, gain};
use crate::audio::shared::Shared;
use crate::rate::Speed;

const RATE: u32 = 48_000;
/// The fade in at 48 kHz: 5 ms.
const FADE_FRAMES: usize = 240;

struct Rig {
    feed: MixFeed,
    shared: Arc<Shared>,
    rings: Vec<Producer<f32>>,
}

fn rig(tracks: usize) -> Rig {
    let shared = Arc::new(Shared::new(RATE));
    let (rings, consumers): (Vec<_>, Vec<_>) = (0..tracks).map(|_| RingBuffer::new(8192)).unzip();
    let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
    let feed = MixFeed::new(consumers, Arc::clone(&shared), Arc::new(clock));
    Rig { feed, shared, rings }
}

fn push(ring: &mut Producer<f32>, frames: usize, (left, right): (f32, f32)) {
    for _ in 0..frames {
        ring.push(left).unwrap();
        ring.push(right).unwrap();
    }
}

fn fill(rig: &mut Rig, frames: usize) -> Vec<(f32, f32)> {
    let mut out = vec![9.0; frames * 2];
    let _decode_wanted = rig.feed.fill(&mut out, TimeSpan::from_millis(20));
    out.chunks(2).map(|frame| (frame[0], frame[1])).collect()
}

fn all_near(frames: &[(f32, f32)], expected: (f32, f32)) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    frames.iter().all(|&(l, r)| near(l, expected.0) && near(r, expected.1))
}

#[test]
fn the_volume_curve_is_cubic_and_mute_is_silence() {
    assert!((gain(1.0, false) - 1.0).abs() < 1e-6);
    assert!((gain(0.5, false) - 0.125).abs() < 1e-6);
    assert!((gain(2.0, false) - 1.0).abs() < 1e-6, "clamped to full volume");
    assert!(gain(-1.0, false) == 0.0 && gain(f32::NAN, false) == 0.0 && gain(1.0, true) == 0.0);
}

#[test]
fn tracks_sum_with_their_gains_and_clamp_at_full_scale() {
    let mut rig = rig(2);
    push(&mut rig.rings[0], 2000, (0.5, -0.5));
    push(&mut rig.rings[1], 2000, (0.75, 0.75));
    // Paused: silence, and nothing is taken.
    assert!(all_near(&fill(&mut rig, 100), (0.0, 0.0)));
    rig.shared.play(0);
    fill(&mut rig, FADE_FRAMES);
    // 0.5 + 0.75 clips at full scale; -0.5 + 0.75 does not.
    assert!(all_near(&fill(&mut rig, 100), (1.0, 0.25)));
    // Muting the second track ramps it out over one buffer.
    rig.shared.set_gain(1, gain(1.0, true));
    let ramp = fill(&mut rig, 100);
    assert!(ramp.windows(2).all(|pair| pair[1].1 <= pair[0].1), "the ramp falls");
    assert!(all_near(&fill(&mut rig, 100), (0.5, -0.5)));
    // Half volume on the first: a quarter of the loudness step, an eighth of the amplitude.
    rig.shared.set_gain(0, gain(0.5, false));
    fill(&mut rig, 100);
    assert!(all_near(&fill(&mut rig, 100), (0.0625, -0.0625)));
    assert_eq!(rig.shared.starved(), 0);
}

#[test]
fn the_listening_gain_scales_the_finished_mix_and_leaves_the_tracks_gains() {
    let mut rig = rig(2);
    push(&mut rig.rings[0], 4000, (0.5, -0.5));
    push(&mut rig.rings[1], 4000, (0.75, 0.75));
    rig.shared.play(0);
    fill(&mut rig, FADE_FRAMES);
    // Half volume: an eighth of the sum (1.25, 0.25), taken before the clamp, so a turned-down
    // mix does not clip.
    rig.shared.set_master(gain(0.5, false));
    let ramp = fill(&mut rig, 100);
    assert!(ramp.windows(2).all(|pair| pair[1].1 <= pair[0].1), "the change ramps");
    assert!(all_near(&fill(&mut rig, 100), (1.25 * 0.125, 0.25 * 0.125)));
    assert!((rig.shared.gain(0) - 1.0).abs() < 1e-6 && (rig.shared.gain(1) - 1.0).abs() < 1e-6);
    // Muted: silence while the frames are still taken, so the clock runs on.
    rig.shared.set_master(gain(0.5, true));
    fill(&mut rig, 100);
    assert!(all_near(&fill(&mut rig, 100), (0.0, 0.0)));
    assert_eq!(rig.shared.reading().unwrap().buffer, 100, "the sound plays on, unheard");
}

#[test]
fn an_ended_track_adds_silence_an_empty_ring_starves_and_a_seek_drops_old_frames() {
    let mut rig = rig(2);
    push(&mut rig.rings[0], 1000, (0.25, 0.25));
    push(&mut rig.rings[1], 300, (0.5, 0.5));
    rig.shared.set_finished(1, true);
    rig.shared.play(0);
    let out = fill(&mut rig, 500);
    // After the fade: both tracks to frame 300, then the first alone.
    assert!(all_near(&out[FADE_FRAMES..300], (0.75, 0.75)));
    assert!(all_near(&out[300..], (0.25, 0.25)));
    assert_eq!(rig.shared.starved(), 0, "an ended track is no underrun");
    // The first track runs dry: 500 frames of sound, 100 of silence, counted.
    let out = fill(&mut rig, 600);
    assert!(all_near(&out[..500], (0.25, 0.25)) && all_near(&out[500..], (0.0, 0.0)));
    assert_eq!(rig.shared.starved(), 100);
    let reading = rig.shared.reading().unwrap();
    assert_eq!((reading.handed, reading.buffer, reading.epoch), (500, 500, 0));
    assert_eq!(reading.latency, TimeSpan::from_millis(20));

    // A seek after the decode thread wrote 200 more frames of the old position.
    push(&mut rig.rings[0], 200, (0.1, 0.1));
    let epoch = 1;
    rig.shared.play(epoch);
    // The UI wants the new segment before the decode thread started it: the old sound fades out.
    let out = fill(&mut rig, 50);
    assert!(out.windows(2).all(|pair| pair[1].0 <= pair[0].0) && out[49].0 < 0.1);
    assert_eq!(rig.shared.starved(), 100, "waiting for a segment is no underrun");
    rig.shared.begin_segment(epoch, TimeSpan::from_secs(2), &[1200, 300], &[false, true]);
    assert!(!rig.shared.is_acked(epoch));
    let out = fill(&mut rig, 50);
    assert!(rig.shared.is_acked(epoch) && all_near(&out, (0.0, 0.0)), "the old frames are gone");
    assert_eq!(rig.shared.starved(), 100, "no underrun before the segment's first frame");
    push(&mut rig.rings[0], 400, (0.9, 0.9));
    let fade_in = fill(&mut rig, FADE_FRAMES);
    assert!(fade_in[0].0 < 0.01 && fade_in.windows(2).all(|pair| pair[1].0 >= pair[0].0));
    assert!(all_near(&fill(&mut rig, 100), (0.9, 0.9)));
    let reading = rig.shared.reading().unwrap();
    let expected = (epoch, TimeSpan::from_secs(2), 240, 100);
    assert_eq!((reading.epoch, reading.base, reading.handed, reading.buffer), expected);
}

/// The decode thread sleeps until the output says that it has work: a ring that nobody tops up
/// starves, and a new segment that nobody hears of stays silent.
#[test]
fn the_decode_thread_is_wanted_for_a_segment_for_each_20_ms_for_a_short_ring_and_at_the_end() {
    let mut rig = rig(1);
    let wants =
        |rig: &mut Rig, frames: usize| rig.feed.fill(&mut vec![0.0; frames * 2], TimeSpan::ZERO);
    assert!(!wants(&mut rig, 480), "nothing plays");
    rig.shared.begin_segment(1, TimeSpan::ZERO, &[0], &[false]);
    assert!(wants(&mut rig, 0), "an empty buffer takes the segment on, also while paused");
    push(&mut rig.rings[0], 2000, (0.5, 0.5));
    assert!(!wants(&mut rig, 480), "paused, nothing is taken");
    rig.shared.play(1);
    // 10 ms a buffer.
    let taken: Vec<bool> = (0..4).map(|_| wants(&mut rig, 480)).collect();
    assert_eq!(taken, [false, true, false, true]);
    // 80 frames are left of 2000.
    assert!(wants(&mut rig, 480), "the ring ran short");
    assert!(wants(&mut rig, 480), "and stays short until it is topped up");
    rig.shared.set_finished(0, true);
    assert!(wants(&mut rig, 480), "the player's clock goes on without the sound that ended");
    assert!(!wants(&mut rig, 480), "an ended track needs no more");
}

/// A paused clip's stream stops: the callback says once that the pause has faded out, not before.
/// A play that waits for its picture is silent too, and no pause.
#[test]
fn a_pause_is_told_once_when_its_fade_has_sounded_and_a_held_play_never() {
    let mut rig = rig(1);
    let wants =
        |rig: &mut Rig, frames: usize| rig.feed.fill(&mut vec![0.0; frames * 2], TimeSpan::ZERO);
    rig.shared.begin_segment(1, TimeSpan::ZERO, &[0], &[false]);
    push(&mut rig.rings[0], 4000, (0.5, 0.5));
    rig.shared.hold();
    assert!(wants(&mut rig, 0), "the segment");
    assert!(!wants(&mut rig, 480) && !rig.shared.may_rest(), "held, not paused");
    rig.shared.play(1);
    assert!(!wants(&mut rig, FADE_FRAMES) && !rig.shared.may_rest());
    rig.shared.pause();
    assert!(!wants(&mut rig, FADE_FRAMES) && !rig.shared.may_rest(), "it fades out");
    assert!(wants(&mut rig, 480) && rig.shared.may_rest());
    assert!(!wants(&mut rig, 480), "told already");
    rig.shared.play(1);
    assert!(!rig.shared.may_rest(), "asked for again, also before a buffer goes out");
    assert!(!wants(&mut rig, 480));
}

#[test]
fn away_from_normal_speed_the_mix_goes_through_the_stretch_and_counts_clip_frames() {
    let mut rig = rig(1);
    push(&mut rig.rings[0], 3000, (0.25, -0.25));
    rig.shared.set_speed(Speed::from_percent(150).unwrap());
    rig.shared.play(1);
    rig.shared.begin_segment(1, TimeSpan::ZERO, &[0], &[false]);
    fill(&mut rig, 480);
    // The windows add up to the input's level: the steady sound comes out as it went in.
    assert!(all_near(&fill(&mut rig, 480), (0.25, -0.25)));
    let reading = rig.shared.reading().unwrap();
    assert_eq!(reading.speed, Speed::from_percent(150).unwrap());
    // 480 output frames each are 720 frames of the clip.
    assert_eq!((reading.handed, reading.buffer), (720, 720));
    assert_eq!(rig.shared.starved(), 0);
}
