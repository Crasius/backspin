//! The player's clock across rates, with a stand-in for the output: no decode thread and no
//! device. The callback's readings are published by hand, as `audio::mixer` does after a buffer.

use std::sync::Arc;
use std::time::Duration;

use bsp_media::SampleInfo;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::FrameRate;
use egui::{Painter, Rect};

use super::{Env, Player, inbox, view};
use crate::audio::gain;
use crate::audio::shared::{Device, Shared};
use crate::clock::AudioReading;
use crate::decode::{Command, DecodeThread, Delivered, Opened, Role, Sound};
use crate::rate::{Rate, Speed};
use crate::render::{Colour, Picture, Surface};
use crate::seek::{Timing, VideoIndex};
use crate::state::{ClipInfo, Listening, PlayerState, TrackInfo};

const OUTPUT_RATE: u32 = 48_000;

struct Blank;

impl Surface for Blank {
    fn show(&mut self, _painter: &Painter, _rect: Rect, _upload: Option<Picture>) {}

    fn release(&mut self, _painter: &Painter) {}

    fn release_again(&mut self, _painter: &Painter) {}

    fn has_picture(&self) -> bool {
        false
    }
}

fn ms(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

/// A paused player on a 3 s clip at 30 fps, its sound playing through `audio`, on `clock`.
fn player(clock: &Arc<ManualClock>, audio: &Arc<Shared>) -> Player {
    let env = Env {
        clock: Arc::clone(clock) as Arc<dyn Clock>,
        sound: Sound::Off,
        wake: Arc::new(|| {}),
    };
    let mut player = Player::with_surface(env, Box::new(Blank));
    let samples: Vec<SampleInfo> = (0..90_u32)
        .map(|i| SampleInfo {
            offset: 0,
            size: 1,
            pts: i64::from(i) * 3000,
            duration: 3000,
            keyframe: i % 30 == 0,
        })
        .collect();
    let timing = Timing { samples: &samples, timescale: 90_000, shift: 0, presented: (0, 270_000) };
    let clip = ClipInfo {
        duration: TimeSpan::from_secs(3),
        width: 320,
        height: 180,
        frame_rate: FrameRate::fps(30),
        truncated: false,
        backend: bsp_decode::Backend::Pattern,
        tracks: vec![TrackInfo { kind: AudioTrackKind::Game, slot: Some(0) }],
        byte_times: crate::state::ByteTimes::default(),
        index: Arc::new(VideoIndex::new(&timing).unwrap()),
    };
    audio.set_device(Device::Live);
    inbox::opened(&mut player, Opened { clip, audio: Some(Arc::clone(audio)) });
    player
}

/// The repaint the player asks for in a frame.
fn asked(player: &Player) -> Duration {
    let ctx = egui::Context::default();
    let frame = || {
        let mut output =
            ctx.run_ui(egui::RawInput::default(), |ui| view::ask_repaint(player, ui.ctx()));
        // Nothing is painted here.
        output.textures_delta.clear();
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    };
    // A context's first frames ask for a repaint of their own.
    let _first = (frame(), frame());
    frame()
}

#[test]
fn normal_play_after_backwards_follows_the_sound_again_from_the_position() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    player.set_volume(0, 0.5);
    player.seek(TimeSpan::from_secs(2));
    player.set_rate(Rate::Back1);
    assert_eq!((player.state(), player.rate()), (PlayerState::Playing, Rate::Back1));
    assert!(!audio.playing(), "backwards is silent");
    clock.advance(ms(500));
    assert_eq!(player.position(), ms(1_500));

    // Normal play: the sound leads from 1.5 s, and until its segment is heard the position holds,
    // whatever the injected clock does.
    player.set_rate(Rate::Forward1);
    assert!(audio.playing());
    clock.advance(ms(200));
    assert_eq!(player.position(), ms(1_500));
    // The callback hands out the segment the play command named: 100 ms, then a buffer heard
    // 4 ms in.
    let reading = AudioReading {
        epoch: player.epoch,
        base: ms(1_500),
        handed: 4_800,
        buffer: 480,
        rate: OUTPUT_RATE,
        stamp: clock.now(),
        latency: TimeSpan::ZERO,
        drained: false,
        speed: Speed::NORMAL,
    };
    audio.publish(&reading);
    clock.advance(ms(4));
    assert_eq!(player.position(), ms(1_604));

    // Two times: silent, on the injected clock from the heard position; the track keeps its
    // volume.
    player.set_rate(Rate::Forward2);
    assert!(!audio.playing());
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(1_804));
    assert!((audio.gain(0) - gain(0.5, false)).abs() < f32::EPSILON);
    player.pause();
    assert_eq!((player.state(), player.rate()), (PlayerState::Ready, Rate::Paused));
}

#[test]
fn the_listening_level_reaches_the_mixer_after_the_mix_and_outlives_the_clip() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    player.set_volume(0, 0.5);
    player.set_listening(Listening { volume: 0.4, muted: false });
    assert!((audio.master() - gain(0.4, false)).abs() < f32::EPSILON);
    assert!((player.listening_gain() - gain(0.4, false)).abs() < f32::EPSILON);
    assert!((audio.gain(0) - gain(0.5, false)).abs() < f32::EPSILON, "the track's mix stays");
    player.set_listening(Listening { volume: 0.4, muted: true });
    assert!(audio.master() == 0.0 && player.tracks()[0].volume.to_bits() == 0.5_f32.to_bits());
    // A volume out of range is held at its end.
    player.set_listening(Listening { volume: 3.0, muted: false });
    assert_eq!(player.listening(), Listening { volume: 1.0, muted: false });
    // The next clip's mixer gets the level the user set, before its first buffer.
    player.set_listening(Listening { volume: 0.6, muted: false });
    player.close();
    let next = Arc::new(Shared::new(OUTPUT_RATE));
    let reopened = reopen(player, &next);
    assert!((next.master() - gain(0.6, false)).abs() < f32::EPSILON);
    assert_eq!(reopened.listening(), Listening { volume: 0.6, muted: false });
}

#[test]
fn the_speed_names_the_sound_segments_pace_and_scales_the_shuttle_and_quarter_speed_is_silent() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    let fast = Speed::from_percent(150).unwrap();
    player.set_speed(fast);
    player.play();
    assert!(audio.playing() && player.sounds(), "1.5 times sounds");
    assert_eq!(audio.speed(), fast, "the segment plays at the speed");
    // The callback's first buffer of the segment, heard 10 ms in: 15 ms of the clip.
    audio.publish(&AudioReading {
        epoch: player.epoch,
        base: TimeSpan::ZERO,
        handed: 0,
        buffer: 720,
        rate: OUTPUT_RATE,
        stamp: clock.now(),
        latency: TimeSpan::ZERO,
        drained: false,
        speed: fast,
    });
    clock.advance(ms(10));
    assert_eq!(player.position(), ms(15));
    // L on top: three times, silent, on the injected clock.
    player.set_rate(Rate::Forward2);
    assert!(!audio.playing() && !player.sounds());
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(315));
    // A change of speed while playing goes on at the rate it plays at.
    let quarter = Speed::ALL[0];
    player.set_speed(quarter);
    assert_eq!((player.state(), player.rate()), (PlayerState::Playing, Rate::Forward2));
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(365));
    // Normal play below half speed: silent, a quarter as fast.
    player.set_rate(Rate::Forward1);
    assert!(!audio.playing() && !player.sounds(), "silent below half speed");
    clock.advance(ms(400));
    assert_eq!(player.position(), ms(465));
    player.pause();
    assert_eq!(player.speed(), quarter, "the speed stays while paused");
}

/// `player` with the 3 s clip of [`player`] opened again, its sound through `audio`.
fn reopen(mut player: Player, audio: &Arc<Shared>) -> Player {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let fresh = self::player(&clock, audio);
    let clip = fresh.clip.unwrap();
    inbox::opened(&mut player, Opened { clip, audio: Some(Arc::clone(audio)) });
    player
}

#[test]
fn every_play_tells_the_decode_thread_its_start_before_the_ui_paints_again() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    let (decode, _commands) = DecodeThread::detached();
    player.decode = Some(decode);
    let told = |player: &Player| player.decode.as_ref().unwrap().progress().position();
    // A play at 2.5 s that the UI followed for a frame, then a pause and a seek back.
    player.seek(ms(2_500));
    player.play();
    player.update();
    assert_eq!(told(&player), ms(2_500));
    player.pause();
    player.seek(ms(500));
    // The next play starts at 0.5 s before any frame is painted: the thread would otherwise
    // catch up with 2.5 s and queue frames that are not due for two seconds.
    player.play();
    assert_eq!(told(&player), ms(500));
    // A seek while playing, at two times on the injected clock.
    player.set_rate(Rate::Forward2);
    player.seek(ms(1_200));
    assert_eq!(told(&player), ms(1_200));
}

#[test]
fn a_seek_before_the_start_while_playing_starts_the_sound_at_zero() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    let (decode, commands) = DecodeThread::detached();
    player.decode = Some(decode);
    player.seek(TimeSpan::from_secs(2));
    player.play();
    clock.advance(ms(300));
    player.seek(TimeSpan::from_secs(-1));
    // The seek's first picture arrives, so its sound may play (`transport`, The first picture).
    deliver_play(&mut player, None, 0);
    // The decode thread starts the segment where the last play command says; the callback hands
    // out 100 ms of it.
    let segment = commands
        .try_iter()
        .filter_map(|command| match command {
            Command::Play { sound, .. } => sound,
            Command::Show { .. } | Command::Pause { .. } => None,
        })
        .last()
        .unwrap();
    audio.publish(&AudioReading {
        epoch: segment.epoch,
        base: segment.at,
        handed: 4_800,
        buffer: 480,
        rate: OUTPUT_RATE,
        stamp: clock.now(),
        latency: TimeSpan::ZERO,
        drained: false,
        speed: Speed::NORMAL,
    });
    assert_eq!(player.position(), ms(100), "the sound runs from 0, not from before it");
    assert_eq!(segment.at, TimeSpan::ZERO);
}

/// Hands `player` the play frame of sample `index` as the decode thread would, under
/// `generation` (`None`: the player's own), and lets it take it.
fn deliver_play(player: &mut Player, generation: Option<u64>, index: usize) {
    let generation = generation.unwrap_or(player.generation);
    let frame = bsp_media::Frame::full_chroma(2, 2, 8, 0, vec![0; 12]).unwrap();
    let picture = Picture::host(frame, Colour::of(None), index);
    inbox::deliver(player, Delivered { generation, index, role: Role::Play, picture });
    player.update();
}

/// Regression (a clip played from a bucket): after a seek the sound played before the picture had
/// caught up. The clock and the sound started with the play command, while the picture's GOP was
/// still read and decoded.
#[test]
fn a_play_and_a_seek_hold_the_clock_and_the_sound_until_their_first_picture_is_queued() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    let (decode, _commands) = DecodeThread::detached();
    player.decode = Some(decode);

    // A play whose first frame the decode thread has to bring: nothing runs and nothing sounds,
    // however long the bytes take.
    player.seek(ms(1_000));
    player.play();
    assert_eq!(player.state(), PlayerState::Playing);
    clock.advance(ms(700));
    player.update();
    assert!(!audio.playing() && !audio.paused(), "no sound before the picture, and no pause");
    assert_eq!(player.position(), ms(1_000), "the clock waits for the picture");
    assert_eq!(asked(&player), Duration::MAX, "the picture's own wake brings the next UI frame");
    // Its frame arrives: the sound's segment may play, and the position follows it.
    deliver_play(&mut player, None, 30);
    assert!(asked(&player) <= Duration::from_millis(34), "it plays: paced by the clip again");
    assert!(audio.playing() && audio.plays(player.epoch));
    let heard = |player: &Player, base: i64| AudioReading {
        epoch: player.epoch,
        base: ms(base),
        handed: 4_800,
        buffer: 480,
        rate: OUTPUT_RATE,
        stamp: clock.now(),
        latency: TimeSpan::ZERO,
        drained: false,
        speed: Speed::NORMAL,
    };
    audio.publish(&heard(&player, 1_000));
    assert_eq!(player.position(), ms(1_100));

    // A seek while playing: silent at once, the position on the target, also when a frame of
    // the play before still arrives.
    let before = player.generation;
    player.seek(ms(2_000));
    assert!(
        !audio.playing() && !audio.paused(),
        "the old position's sound stops with the seek, and its output runs on"
    );
    clock.advance(ms(900));
    deliver_play(&mut player, Some(before), 34);
    assert!(!audio.playing());
    assert_eq!(player.position(), ms(2_000));
    deliver_play(&mut player, None, 60);
    assert!(audio.plays(player.epoch), "the picture is there: the sound starts with it");
    audio.publish(&heard(&player, 2_000));
    assert_eq!(player.position(), ms(2_100));

    // Without sound (two times, on the injected clock) the clock waits the same way and then
    // runs from the target.
    player.set_rate(Rate::Forward2);
    player.seek(ms(500));
    clock.advance(ms(400));
    player.update();
    assert_eq!(player.position(), ms(500));
    deliver_play(&mut player, None, 15);
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(700));
    // A pause ends a wait.
    player.seek(ms(1_500));
    player.pause();
    assert_eq!((player.state(), player.position()), (PlayerState::Ready, ms(1_500)));
    assert!(audio.paused());
}

#[test]
fn a_starved_source_holds_a_play_where_it_is_until_enough_lies_ahead() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    let mut player = player(&clock, &audio);
    let (decode, _commands) = DecodeThread::detached();
    player.decode = Some(decode);
    player.set_rate(Rate::Forward2);
    player.seek(ms(500));
    deliver_play(&mut player, None, 15);
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(700), "it plays");

    // Too little lies ahead: the clock stops where it is, and a frame that arrives starts
    // nothing, however many follow.
    player.set_starved(true);
    assert!(player.waits_for_picture());
    assert_eq!(player.state(), PlayerState::Playing, "held, not paused");
    clock.advance(ms(300));
    deliver_play(&mut player, None, 21);
    deliver_play(&mut player, None, 22);
    assert_eq!(player.position(), ms(700), "no frame plays as it arrives");
    // Enough lies ahead again: the play goes on from where it stopped.
    player.set_starved(false);
    player.update();
    assert!(!player.waits_for_picture());
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(900));

    // A play that starts while the source is starved waits as well; a pause ends the wait.
    player.pause();
    player.set_starved(true);
    player.play();
    deliver_play(&mut player, None, 28);
    assert!(player.waits_for_picture());
    player.pause();
    assert!(!player.waits_for_picture());
}
