//! Device tests. Each captures only the loopback of this test process, never the user's
//! audio (rule `testing`): the include-tree loopback of our own PID hears what this process
//! renders and nothing else.
//!
//! The clock is a stepped one. A loopback packet is stamped by the device, so a test with sound
//! starts its clock at the device's own stamp of the tone's start.

use bsp_model::time::{ManualClock, WallTime};

use super::*;
use crate::platform::tone::TonePlayer;
use crate::queue::{AudioConsumer, QUEUE_CHUNKS, audio_queue};
use crate::timeline::IDLE_HOLD;
use crate::{CHANNELS, SAMPLE_RATE};

/// What arrived through the queue.
struct Received {
    first: Timestamp,
    samples: Vec<f32>,
}

/// Pops blocks until `seconds` of audio arrived, checking that they are contiguous; between them
/// it waits for the capture thread's next push.
fn receive(consumer: &mut AudioConsumer, seconds: u32) -> Received {
    let base = TimeBase::new(1, SAMPLE_RATE);
    let wanted = usize::try_from(seconds * SAMPLE_RATE).unwrap() * CHANNELS;
    let mut first = None;
    let mut samples = Vec::with_capacity(wanted);
    while samples.len() < wanted {
        while consumer.pop(|block| {
            let origin = *first.get_or_insert(block.time);
            let frames = i64::try_from(samples.len() / CHANNELS).unwrap();
            assert_eq!(block.time, origin + base.span_of(frames).unwrap(), "contiguous blocks");
            samples.extend_from_slice(block.frames);
        }) {}
        if samples.len() < wanted {
            consumer.await_chunk();
        }
    }
    Received { first: first.unwrap(), samples }
}

/// The left channel of the second second of sound: what `consumer` brings from its first sample
/// that is not silence on, so the time the stream took to open counts for nothing.
fn second_of_sound(consumer: &mut AudioConsumer) -> Vec<f64> {
    let second = usize::try_from(SAMPLE_RATE).unwrap();
    let mut left = Vec::with_capacity(3 * second);
    while left.len() < 2 * second {
        while consumer.pop(|block| {
            let frames = block.frames.as_chunks::<CHANNELS>().0.iter();
            let samples = frames.map(|&[left, _]| f64::from(left));
            let sounding = !left.is_empty();
            left.extend(samples.skip_while(|&sample| !sounding && sample == 0.0));
        }) {}
        if left.len() < 2 * second {
            consumer.await_chunk();
        }
    }
    left[second..2 * second].to_vec()
}

fn own_tree() -> CaptureSource {
    CaptureSource::GameTree { pid: std::process::id() }
}

#[test]
#[ignore = "audio: opens a process-loopback stream of this test process, which plays nothing"]
fn own_process_loopback_is_a_gap_free_silent_track() {
    let (producer, mut consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let clock = ManualClock::default();
    let capture =
        AudioCapture::start(AudioTrackKind::Game, own_tree(), clock.clone(), producer).unwrap();
    // Process loopback brings no packet while the tree plays nothing (`crate::timeline`), so the
    // silence is what the capture thread fills up to its clock.
    clock.advance(TimeSpan::from_secs(2) + IDLE_HOLD);
    let received = receive(&mut consumer, 2);
    let stats = capture.stats();
    drop(capture);
    eprintln!("own-process loopback: {stats:?}, first block at {:?}", received.first);
    assert!(received.samples.iter().all(|&s| s == 0.0), "this process plays nothing");
    assert!(!stats.device_lost);
    assert_eq!(consumer.stats().lost_chunks, 0);
}

#[test]
#[ignore = "audio: plays a -70 dBFS 1 kHz tone on the default output device; run it by hand"]
fn own_process_loopback_hears_the_tone_this_process_renders() {
    let (producer, mut consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    // -70 dBFS: far below what anyone hears at a normal listening level.
    let amplitude = 10_f64.powf(-70.0 / 20.0);
    let tone = TonePlayer::start(1000.0, amplitude).unwrap();
    let clock = ManualClock::new(tone.heard(), WallTime::default());
    let capture = AudioCapture::start(AudioTrackKind::Game, own_tree(), clock, producer).unwrap();
    let left = second_of_sound(&mut consumer);
    tone.finish().unwrap();
    let stats = capture.stats();
    drop(capture);
    eprintln!("own-process tone: {stats:?}");
    let rms = (left.iter().map(|s| s * s).sum::<f64>() / 48_000.0).sqrt();
    let want = amplitude / 2_f64.sqrt();
    assert!((rms / want).log10().abs() * 20.0 < 3.0, "rms {rms} against {want}");
    let at = |frequency| goertzel(&left, frequency);
    assert!(at(1000.0) > 100.0 * at(1500.0), "the energy sits at 1 kHz");
}

/// Endpoint loopback hears everything the PC plays, so the tone is checked at its own frequency
/// and level only, whatever else plays; the samples stay in memory and are never written.
#[test]
#[ignore = "audio: plays a -70 dBFS 1 kHz tone and hears the whole PC sound; run it by hand"]
fn whole_system_loopback_hears_the_tone_this_process_renders() {
    let (producer, mut consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let source = CaptureSource::WholeSystem;
    let amplitude = 10_f64.powf(-70.0 / 20.0);
    let tone = TonePlayer::start(1000.0, amplitude).unwrap();
    let clock = ManualClock::new(tone.heard(), WallTime::default());
    let capture = AudioCapture::start(AudioTrackKind::Game, source, clock, producer).unwrap();
    assert_eq!(capture.source(), &CaptureSource::WholeSystem);
    let left = second_of_sound(&mut consumer);
    tone.finish().unwrap();
    let stats = capture.stats();
    drop(capture);
    eprintln!("whole-system tone: {stats:?}");
    // A sine of amplitude `a` over `n` samples at a whole number of cycles has a Goertzel power
    // of (a * n / 2)^2.
    let heard = goertzel(&left, 1000.0).sqrt() * 2.0 / 48_000.0;
    assert!((heard / amplitude).log10().abs() * 20.0 < 3.0, "1 kHz at {heard}, want {amplitude}");
}

/// The first open with an injected result per source: what was asked, in order, and what came
/// back.
fn first_open(
    source: &CaptureSource,
    result: impl Fn(&CaptureSource) -> Result<(), AudioError>,
) -> (Vec<CaptureSource>, Result<CaptureSource, AudioError>) {
    let mut asked = Vec::new();
    let opened = open_first(source, |source| {
        asked.push(source.clone());
        result(source)
    });
    (asked, opened.map(|(source, ())| source))
}

fn unavailable() -> AudioError {
    AudioError::LoopbackUnavailable { call: "process loopback activation", hresult: 0x8000_4001 }
}

#[test]
fn only_an_unavailable_process_loopback_of_the_game_falls_back_to_the_whole_system() {
    let game = CaptureSource::GameTree { pid: 42 };
    let fails_unless_whole = |error: fn() -> AudioError| {
        move |source: &CaptureSource| match source {
            CaptureSource::WholeSystem => Ok(()),
            _ => Err(error()),
        }
    };

    let (asked, opened) = first_open(&game, fails_unless_whole(unavailable));
    assert_eq!(asked, [game.clone(), CaptureSource::WholeSystem]);
    assert_eq!(opened.unwrap(), CaptureSource::WholeSystem);

    let (asked, opened) = first_open(&game, |_| Ok(()));
    assert_eq!((asked, opened.unwrap()), (vec![game.clone()], game.clone()), "loopback works");

    let transient: [fn() -> AudioError; 3] = [
        || AudioError::ActivationTimeout(5_000),
        || AudioError::DeviceLost,
        || AudioError::Os { call: "IAudioClient::Initialize", hresult: 0x8889_0008 },
    ];
    for error in transient {
        let (asked, opened) = first_open(&game, fails_unless_whole(error));
        assert_eq!(asked, std::slice::from_ref(&game), "{:?}: no fallback", error());
        assert_eq!(opened.unwrap_err().to_string(), error().to_string());
    }

    let others = CaptureSource::AllButTree { pid: 42 };
    let (asked, opened) = first_open(&others, fails_unless_whole(unavailable));
    assert_eq!(asked, [others], "the other-apps track never falls back");
    assert!(matches!(opened, Err(AudioError::LoopbackUnavailable { .. })));
}

#[test]
fn a_whole_system_fallback_that_fails_returns_its_own_error() {
    let game = CaptureSource::GameTree { pid: 42 };
    let (asked, opened) = first_open(&game, |source| match source {
        CaptureSource::WholeSystem => Err(AudioError::DeviceLost),
        _ => Err(unavailable()),
    });
    assert_eq!(asked, [game, CaptureSource::WholeSystem]);
    assert!(matches!(opened, Err(AudioError::DeviceLost)));
}

/// The power of `samples` at `frequency` (48 kHz).
fn goertzel(samples: &[f64], frequency: f64) -> f64 {
    let coefficient = 2.0 * (std::f64::consts::TAU * frequency / 48_000.0).cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in samples {
        let s0 = x + coefficient * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coefficient * s1 * s2
}
