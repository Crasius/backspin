//! The player's clock across rates, with a stand-in for the output: no decode thread and no
//! device. The callback's readings are published by hand, as `audio::mixer` does after a buffer.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use bsp_media::SampleInfo;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::FrameRate;

use super::core::{Core, REST};
use super::rest::Rest;
use super::turn::turn;
use super::{Env, Marks, Player, inbox, lock, rest, view};
use crate::audio::gain;
use crate::audio::shared::{Device, Shared};
use crate::clock::{AudioReading, span_to_duration};
use crate::decode::{Command, DecodeThread, Delivered, Opened, Role, Sound};
use crate::rate::{Rate, Speed};
use crate::render::{Colour, Picture};
use crate::seek::{Timing, VideoIndex};
use crate::share::{OneDecoder, Share};
use crate::state::{ClipInfo, FailReason, Listening, PlayerState, TrackInfo};
use crate::surface::Nowhere;

const OUTPUT_RATE: u32 = 48_000;

fn ms(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

fn env(clock: &Arc<ManualClock>, decoder: &OneDecoder) -> Env {
    Env {
        clock: Arc::clone(clock) as Arc<dyn Clock>,
        sound: Sound::Off,
        wake: Arc::new(|| {}),
        redraw: Arc::new(|| {}),
        decoder: decoder.clone(),
    }
}

/// A paused player on a 3 s clip at 30 fps, its sound playing through `audio`, on `clock`.
pub(super) fn player(clock: &Arc<ManualClock>, audio: &Arc<Shared>) -> Core {
    let mut player = Core::new(env(clock, &OneDecoder::default()), None);
    player.share.takes();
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
        tracks: vec![TrackInfo { kind: AudioTrackKind::Game, slot: Some(0) }],
        byte_times: crate::state::ByteTimes::default(),
        index: Arc::new(VideoIndex::new(&timing).unwrap()),
    };
    audio.set_device(Device::Live);
    inbox::opened(&mut player, Opened { clip, audio: Some(Arc::clone(audio)) });
    player
}

/// Moves `player` on, and the desktop takes its picture at once.
fn show(player: &mut Core) {
    if let Some(chosen) = turn(player).picture {
        player.accept(chosen.picture.index());
    }
}

/// When the interface of a player by hand draws next.
fn asked(player: &mut Core) -> Duration {
    let next = turn(player).next;
    view::asked(player, next).unwrap_or(Duration::MAX)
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
    // The output runs already and hands out silence of the segment before.
    let silence =
        AudioReading { epoch: player.epoch - 1, stamp: clock.now(), ..Default::default() };
    audio.publish(&silence);
    assert_eq!((player.position(), player.sound_taken_at()), (ms(1_500), None));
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
    assert_eq!(player.sound_taken_at(), Some(clock.now()));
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
fn reopen(mut player: Core, audio: &Arc<Shared>) -> Core {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let fresh = self::player(&clock, audio);
    let clip = Arc::into_inner(fresh.clip.unwrap()).unwrap();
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
    let told = |player: &Core| player.decode.as_ref().unwrap().progress().position();
    // A play at 2.5 s that the UI followed for a frame, then a pause and a seek back.
    player.seek(ms(2_500));
    player.play();
    turn(&mut player);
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
            Command::Show { .. } | Command::Pause | Command::Rest => None,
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
/// `generation` (`None`: the player's own), and lets it show it.
fn deliver_play(player: &mut Core, generation: Option<u64>, index: usize) {
    let generation = generation.unwrap_or(player.generation);
    let frame = bsp_media::Frame::full_chroma(2, 2, 8, 0, vec![0; 12]).unwrap();
    let picture = Picture::host(frame, Colour::of(None), index);
    inbox::deliver(player, Delivered { generation, index, role: Role::Play, picture });
    show(player);
}

/// The pictures `commands` asked the decode thread to show since the last look.
fn shows(commands: &Receiver<Command>) -> Vec<(usize, bool)> {
    let show = |command| match command {
        Command::Show { target, exact, .. } => Some((target, exact)),
        Command::Play { .. } | Command::Pause | Command::Rest => None,
    };
    commands.try_iter().filter_map(show).collect()
}

/// Regression (a clip played from a bucket): after a seek the sound played before the picture had
/// caught up. The clock and the sound started with the play command, while the picture's GOP was
/// still read and decoded.
#[test]
fn a_play_and_a_seek_hold_the_clock_and_the_sound_until_their_first_picture_shows() {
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
    turn(&mut player);
    assert!(!audio.playing() && !audio.paused(), "no sound before the picture, and no pause");
    assert_eq!(player.position(), ms(1_000), "the clock waits for the picture");
    assert_eq!(
        asked(&mut player),
        Duration::MAX,
        "the picture's own wake brings the next UI frame"
    );
    // Its frame arrives: the sound's segment may play, and the position follows it.
    deliver_play(&mut player, None, 30);
    assert!(asked(&mut player) <= Duration::from_millis(34), "it plays: paced by the clip again");
    assert!(audio.playing() && audio.plays(player.epoch));
    let heard = |player: &Core, base: i64| AudioReading {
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
    turn(&mut player);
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
    turn(&mut player);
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

/// The one at the stop is the first that is no part of the play, also when the thread comes late.
#[test]
fn a_play_ends_on_the_last_picture_before_its_stop_at_every_speed() {
    let last_of = |percent: u16, is_paused: bool| {
        let clock =
            Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
        let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
        let (decode, _commands) = DecodeThread::detached();
        player.decode = Some(decode);
        player.set_speed(Speed::from_percent(percent).unwrap());
        player.set_stop(player.video().unwrap().time(10));
        player.set_rate(Rate::Forward2);
        for index in 0..=12 {
            deliver_play(&mut player, None, index);
        }
        assert_eq!(player.shown().map(|shown| shown.index), Some(0));
        clock.advance(ms(700));
        if is_paused {
            player.pause();
        }
        show(&mut player);
        show(&mut player);
        assert_eq!(player.state() == PlayerState::Ready, is_paused);
        player.shown().map(|shown| shown.index)
    };
    let cases = [(100, false), (100, true), (150, false), (50, false)];
    let seen = cases.map(|(percent, is_paused)| last_of(percent, is_paused));
    assert_eq!(seen, [Some(9); 4], "{cases:?}");
}

/// Minimized, the player gave its decoder back, and a play backwards opened another one with its next
/// step.
#[test]
fn a_player_nobody_sees_asks_for_no_picture_until_somebody_does() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, commands) = DecodeThread::detached();
    player.decode = Some(decode);
    player.seek(ms(2_500));
    player.set_rate(Rate::Back1);
    player.set_unseen(true);
    rest::rest(&mut player);
    assert_eq!(shows(&commands), [(75, true)], "the seek");
    for _ in 0..3 {
        clock.advance(ms(500));
        let next = turn(&mut player).next;
        assert_eq!(next, Some(span_to_duration(player.position())), "at the clip's start");
    }
    assert_eq!(shows(&commands), []);
    player.set_unseen(false);
    rest::show_up(&mut player);
    turn(&mut player);
    assert_eq!(shows(&commands), [(30, true)], "where it stands by now");

    // A playhead that was let go just before.
    player.pause();
    player.scrub(ms(2_100));
    assert_eq!(shows(&commands).last(), Some(&(60, false)));
    rest::rest(&mut player);
    clock.advance(REST);
    turn(&mut player);
    assert_eq!(shows(&commands), []);
    rest::show_up(&mut player);
    assert_eq!(shows(&commands), [(63, true)]);
}

/// A clip that was still loading when its window lost the card, or gave it back, opened on the old one
/// and kept it.
#[test]
fn a_clip_that_is_still_loading_rests_too_and_shows_its_picture_once_somebody_sees_it() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let audio = Arc::new(Shared::new(OUTPUT_RATE));
    for (asked, target) in [(None, 0), (Some(ms(1_000)), 30)] {
        let mut player = player(&clock, &audio);
        player.close();
        let (decode, commands) = DecodeThread::detached();
        player.decode = Some(decode);
        player.state = PlayerState::Loading;
        if let Some(at) = asked {
            player.seek(at);
        }
        rest::rest(&mut player);
        assert!(matches!(commands.try_recv(), Ok(Command::Rest)));
        let player = &mut reopen(player, &audio);
        assert_eq!(turn(player).rest, Rest::Gone);
        assert_eq!(shows(&commands), []);
        rest::show_up(player);
        assert_eq!(shows(&commands), [(target, true)]);
        assert_eq!(turn(player).rest, Rest::No);
    }
}

/// A clip that is read from far away says at its marks how far its bytes are, also after its last
/// picture.
#[test]
fn a_play_comes_to_its_marks_when_no_picture_does() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, _commands) = DecodeThread::detached();
    player.decode = Some(decode);
    let (at, over, turns) = (vec![ms(1_010)], vec![], vec![]);
    player.watch(Some(Marks { every: ms(100), at, head: Some(ms(40)), over, turns }));
    player.set_rate(Rate::Forward2);
    deliver_play(&mut player, None, 0);
    let next = |player: &mut Core| turn(player).next.unwrap();
    assert_eq!(next(&mut player), Duration::from_millis(20), "the playhead's");
    clock.advance(ms(504));
    assert_eq!(next(&mut player), Duration::from_millis(1), "one of its own");
    deliver_play(&mut player, None, 31);
    assert_eq!(player.position(), ms(1_008));
    let to_picture = player.video().unwrap().time(31).unwrap() - ms(1_008);
    let to_picture = span_to_duration(TimeSpan::from_hns(to_picture.as_hns() / 2));
    assert_eq!(next(&mut player), to_picture, "a picture brings the mark before it along");
    player.set_unseen(true);
    assert_eq!(next(&mut player), Duration::from_millis(996), "nobody looks: the clip's end");
}

/// Regression: a page that shows another second is drawn once for it. The marks it then asked for lay
/// elsewhere, which counted as news and had it drawn a second time.
#[test]
fn a_page_that_asks_for_other_marks_hears_nothing_new_before_the_next_one() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, _commands) = DecodeThread::detached();
    player.decode = Some(decode);
    let around = |from, to| {
        let (every, head) = (ms(60_000), ms(60_000));
        let head = Some(head);
        Some(Marks { every, at: vec![ms(from), ms(to)], head, over: vec![], turns: vec![] })
    };
    player.watch(around(0, 501));
    player.set_rate(Rate::Forward2);
    deliver_play(&mut player, None, 0);
    player.look();
    clock.advance(ms(251));
    assert!(turn(&mut player).is_news, "the page has another second to show");
    player.look();
    player.watch(around(500, 1_001));
    assert!(!turn(&mut player).is_news, "it has shown that");
    // One that is passed while the page is drawn is news all the same.
    clock.advance(ms(250));
    player.look();
    clock.advance(ms(1));
    player.watch(around(1_001, 1_003));
    assert!(turn(&mut player).is_news);
}

/// Another player with the same decoder takes the place.
pub(super) fn another_takes_the_place(player: &Core) -> Share {
    let another = player.env.decoder.share();
    another.takes();
    another
}

/// Another player takes the decoder: the clip stands at its last picture, which stays, asks for nothing, and
/// goes on from there when it has the place again.
#[test]
fn a_parked_clip_keeps_its_picture_and_goes_on_from_it() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, commands) = DecodeThread::detached();
    player.decode = Some(decode);
    player.set_rate(Rate::Forward2);
    for index in 0..3 {
        deliver_play(&mut player, None, index);
    }
    clock.advance(ms(17));
    show(&mut player);
    assert_eq!(player.shown().map(|shown| shown.index), Some(1));

    another_takes_the_place(&player);
    assert_eq!((turn(&mut player).rest, player.state()), (Rest::Parked, PlayerState::Ready));
    assert!(matches!(commands.try_iter().last(), Some(Command::Rest)));
    assert_eq!(player.shown().map(|shown| shown.index), Some(1));
    assert!(player.is_at_rest(), "that is where it stands");
    // What moves it meanwhile asks for no picture.
    player.seek(ms(1_000));
    assert_eq!(shows(&commands), []);
    player.share.takes();
    rest::show_up(&mut player);
    assert_eq!(shows(&commands), [(30, true)]);

    another_takes_the_place(&player);
    turn(&mut player);
    rest::rest(&mut player);
    assert_eq!((player.shown(), turn(&mut player).rest), (None, Rest::Gone), "its card went too");
}

/// One that has the place back before it looked goes on as if nothing had been.
#[test]
fn a_clip_that_has_the_place_back_at_once_plays_on() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, commands) = DecodeThread::detached();
    player.decode = Some(decode);
    player.set_rate(Rate::Forward2);
    deliver_play(&mut player, None, 0);
    another_takes_the_place(&player);
    player.share.takes();
    assert_eq!((turn(&mut player).rest, player.state()), (Rest::No, PlayerState::Playing));
    assert!(!commands.try_iter().any(|own| matches!(own, Command::Rest)));
}

/// Regression: a play that began without a device had the decode thread make a decoder all the same, and waited
/// for a picture that nobody took. The player that got the place next waited for that decoder for good.
#[test]
fn a_play_without_a_device_runs_without_pictures_and_makes_no_decoder() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, commands) = DecodeThread::detached();
    player.decode = Some(decode);
    rest::rest(&mut player);
    player.set_rate(Rate::Forward2);
    assert!(!player.waits_for_picture());
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(200));
    player.seek(ms(1_000));
    clock.advance(ms(100));
    assert_eq!(player.position(), ms(1_200));
    let wants_pictures = |own: &Command| matches!(own, Command::Play { from: Some(_), .. });
    assert!(!commands.try_iter().any(|own| wants_pictures(&own)));

    // Another player takes the place: what played stands.
    another_takes_the_place(&player);
    assert_eq!((turn(&mut player).rest, player.state()), (Rest::Gone, PlayerState::Ready));
    assert!(matches!(commands.try_iter().last(), Some(Command::Rest)));

    // Shown again it goes on with its pictures.
    player.share.takes();
    rest::show_up(&mut player);
    player.set_rate(Rate::Forward2);
    assert!(commands.try_iter().any(|own| wants_pictures(&own)));
}

/// Regression: a clip that had failed kept the place, so the next one opened without a picture.
#[test]
fn a_clip_that_fails_gives_the_place_back() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let another = player.env.decoder.share();
    assert!(!another.takes_if_free());
    rest::fail(&mut player, FailReason::Locked);
    assert!(another.takes_if_free());
}

/// Whoever tries a clip again has to know whether it played.
#[test]
fn a_clip_that_fails_while_it_plays_says_so() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    for plays in [true, false] {
        let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
        if plays {
            player.set_rate(Rate::Forward1);
        }
        rest::fail(&mut player, FailReason::Unreadable);
        assert_eq!(player.broke_off, plays);
        player.close();
        assert!(!player.broke_off);
    }
}

/// Regression: without a playhead on the page the player slept until the next picture, whatever the page had to
/// show before that.
#[test]
fn a_page_without_a_playhead_is_drawn_at_its_time_between_two_pictures() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let mut player = player(&clock, &Arc::new(Shared::new(OUTPUT_RATE)));
    let (decode, _commands) = DecodeThread::detached();
    (player.decode, player.audio) = (Some(decode), None);
    player.set_rate(Rate::Forward1);
    let marks = |at| {
        let (every, over, turns) = (TimeSpan::from_secs(3_600), vec![], vec![]);
        Some(Marks { every, at: vec![at], head: None, over, turns })
    };
    player.watch(marks(ms(2_900)));
    deliver_play(&mut player, None, 0);
    deliver_play(&mut player, None, 60);
    clock.advance(ms(900));
    let next = |player: &mut Core| turn(player).next.unwrap();
    assert_eq!(next(&mut player), Duration::from_millis(1_100), "the picture at two seconds");
    assert!(player.watch(marks(ms(1_000))), "whoever sleeps until then hears of an earlier time");
    assert!(!player.watch(marks(ms(1_000))), "once");
    assert_eq!(next(&mut player), Duration::from_millis(100));
    assert!(!player.watch(marks(ms(1_500))), "a later one is seen when it wakes");
}

/// Regression: whoever took the place waited for the thread that was moving the player before on.
#[test]
fn taking_the_place_waits_for_no_other_player() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let decoder = OneDecoder::default();
    let [mut left, mut right] =
        [(); 2].map(|()| Player::with_surface(env(&clock, &decoder), Box::new(Nowhere)));
    left.open(Path::new("no such clip.mp4"));
    let first = left.take_over();
    let is_moved_on = Arc::clone(&left.core);
    let is_moved_on = lock(&is_moved_on);
    right.take_over();
    drop(is_moved_on);
    assert!(!left.holds(first));
}
