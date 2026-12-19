//! A clip of two tracks through the add-on's pipes (`Playback::TwoTracks`): the fixture's video and
//! audio renditions (`bsp_media::read::write_rendition`) served as two tracks, each on its own
//! pipes with its own stored layout. What they hold: the clip plays on one clock with the sound
//! leading (the player's null output) and either track delayed; an add-on killed while it plays
//! fails the player; and, ignored as measurements, the first frame and a seek against one track,
//! four seconds on the real clock, and a minute of play with each track delayed.
//!
//! # A driven play
//! What a play shows (every frame, in order, the position following the sound) is tested on a
//! clock the test moves ([`Driven`], [`play_driven`]), never on the real one: a play on the real
//! clock shows every frame only while the thread that updates the player runs once per frame,
//! and on a loaded host it does not (the test that counted frames on the real clock failed in
//! parallel runs and passed alone). How long things take on the real clock (the start, the
//! longest still picture, the drift) is a measurement and lives in the ignored `perf_` tests.
//!
//! The pipes, the decode thread and the null output still run on their own threads in real
//! time, so the driven clock waits for each of them by its state before it moves on, blocking on
//! the player's wakes in between (the decode thread's results, the null output's takes):
//! - **The sound.** The null output takes the mix for the clock's time when its thread next
//!   wakes. The clock notes the time that thread read last (it knows the thread by its name,
//!   `ui_player`'s `player-null-output`), and a step waits until that is the clock's time. The
//!   output is then at most two steps behind when it takes the mix, so one take is one buffer
//!   and the position never jumps by more than six steps between two updates; a step is an
//!   eighth of a frame ([`STEP_DIVISOR`]), so no update finds two new frames due.
//! - **The picture.** A step also waits until the frame due at the position is on screen, so
//!   the decode thread, delayed by its blocks, is never outrun.
//! - **Silence.** While the sound's ring is empty the output hands out nothing and the position
//!   holds (`ui_player`, the mixer's underruns): the play takes more steps and shows the same
//!   frames. That happens at the start, while the first blocks are on their way in real time
//!   (each track is one block here), so how many steps it takes is the scheduler's; the run
//!   counts the position against the clock from the moment the sound started, and [`SLACK`]
//!   bounds how far it may fall behind from then on.

use std::sync::atomic::{AtomicI64, Ordering as AtomicOrdering};
use std::time::Duration;

use bsp_addon::block::BLOCK;
use bsp_media::Layout;
use bsp_media::read::{CountingSource, Half, write_rendition};
use bsp_media::test_support::frames;
use bsp_model::time::{Clock, ManualClock, Timestamp};

use ui_theme::test_support::wait::Wakes;

use super::*;
use crate::app::walkthrough::{WATCHDOG, Watchdog};

/// One track a fake add-on serves: its bytes, how its pipes answer, and its stored layout.
type TrackServe = (Arc<[u8]>, Serve, Option<Arc<[u8]>>);
/// A rendition's bytes and its stored layout.
type Rendered = (Arc<[u8]>, Arc<[u8]>);

/// What a fake add-on serves for a stream.
#[derive(Clone)]
struct Served {
    tracks: Vec<TrackServe>,
}

/// The in-memory add-on that serves `served`'s tracks for every stream it opens.
fn serving(served: Served) -> Arc<FakeDial> {
    FakeDial::new(Arc::new(move |message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::OpenStream { stream, .. } => {
            let tracks = served
                .tracks
                .iter()
                .map(|(bytes, serve, layout)| {
                    let pipes = vec![fake::pipe_name("now"), fake::pipe_name("ahead")];
                    for pipe in &pipes {
                        fake::serve_track(pipe, Arc::clone(bytes), *serve);
                    }
                    let layout_pipe = layout.as_ref().map(|layout| {
                        let pipe = fake::pipe_name("layout");
                        fake::serve_track(&pipe, Arc::clone(layout), Serve::Blocks);
                        pipe
                    });
                    let len = u64::try_from(bytes.len()).unwrap();
                    Track { len, identity: "\"etag\"".to_owned(), pipes, layout_pipe }
                })
                .collect();
            vec![FromAddon::Opened { stream: *stream, tracks }]
        }
        _ => Vec::new(),
    }))
}

/// `bytes`'s layout as the add-on stores it, bound to the identity its track gets.
fn layout_of(bytes: &[u8]) -> Arc<[u8]> {
    let walked = Layout::walk(&CountingSource::new(bytes.to_vec(), "local")).unwrap();
    let identity = bsp_media::SourceIdentity::new(b"\"etag\"").unwrap();
    walked.bound_to(identity).encode().unwrap().into()
}

/// The fixture's renditions, `cycles` times three seconds, and their layouts.
fn renditions(temp: &Temp, cycles: usize) -> [Rendered; 2] {
    [Half::Video, Half::Audio].map(|half| {
        let path = temp.0.join(format!("{half:?}.mp4"));
        write_rendition(&path, half, cycles).unwrap();
        let bytes: Arc<[u8]> = std::fs::read(&path).unwrap().into();
        let layout = layout_of(&bytes);
        (bytes, layout)
    })
}

/// A host with the add-on of `served` switched on, and the clip `id` it plays, `seconds` long.
fn hosted(
    temp: &Temp,
    id: u128,
    served: Served,
    seconds: i64,
) -> (Addons, Arc<FakeDial>, ClipEntry) {
    let mut entry = copied(&Clip::new(id).real().write(&temp.paths()), ID);
    entry.sidecar.duration = TimeSpan::from_secs(seconds);
    let dial = serving(served);
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    (addons, dial, entry)
}

fn player(sound: Sound) -> (Player, Wakes) {
    player_on(Arc::new(QpcClock), sound)
}

/// A player on `clock` and the wakes of its threads.
fn player_on(clock: Arc<dyn Clock>, sound: Sound) -> (Player, Wakes) {
    let wakes = Wakes::new();
    let env = Env { clock, sound, wake: wakes.wake() };
    (Player::with_surface(env, Box::<NoSurface>::default()), wakes)
}

/// The name `ui_player` gives the thread of its null output (`Sound::Null`).
const NULL_OUTPUT: &str = "player-null-output";

/// Steps of the driven clock per frame of the clip (module doc, A driven play).
const STEP_DIVISOR: i64 = 8;

/// How late each block of a delayed track comes, in milliseconds ([`delayed_tracks`]).
const BLOCK_DELAY_MS: u32 = 40;

/// How far the position of a driven play may fall behind its clock, once its sound started,
/// before the play counts as not following it (module doc, Silence). Our own: 200 ms of a 3.5 s
/// play, far above the output's own lag of a step or two.
const SLACK: TimeSpan = TimeSpan::from_millis(5 * BLOCK_DELAY_MS as i64);

/// The clock of a driven play (module doc, A driven play): it moves when the test steps it, and
/// it knows whether the null output read its time.
struct Driven {
    time: ManualClock,
    /// The newest time the null output's thread read, in 100 ns.
    output_read: AtomicI64,
}

impl Driven {
    fn new() -> Self {
        let time = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        Self { time, output_read: AtomicI64::new(i64::MIN) }
    }

    /// Whether the null output read the clock's time, so it takes the mix up to it.
    fn output_is_here(&self) -> bool {
        self.output_read.load(AtomicOrdering::SeqCst) >= self.time.now().as_hns()
    }
}

impl Clock for Driven {
    fn now(&self) -> Timestamp {
        let now = self.time.now();
        if std::thread::current().name() == Some(NULL_OUTPUT) {
            self.output_read.fetch_max(now.as_hns(), AtomicOrdering::SeqCst);
        }
        now
    }

    fn wall_now(&self) -> WallTime {
        self.time.wall_now()
    }
}

/// What a driven play did.
#[derive(Debug)]
struct DrivenRun {
    /// Frames that reached the screen after the first, each the next of the one before.
    shown: usize,
    /// Frames presented between the start and the end position.
    due: usize,
    /// How far the position ended behind the clock since the sound started: the steps it had
    /// nothing to play in.
    behind: TimeSpan,
}

/// Plays `player` forward by `span` on `clock`, an eighth of a frame per step, each step
/// waiting for the sound and the picture on `wakes` (module doc, A driven play). It fails when a
/// frame is skipped, when a step's waits run into the hang guard, or when the position falls
/// [`SLACK`] behind the clock after the sound started.
fn play_driven(player: &mut Player, wakes: &Wakes, clock: &Driven, span: TimeSpan) -> DrivenRun {
    let step = TimeSpan::from_hns(frames(1).as_hns() / STEP_DIVISOR);
    let begin = player.position();
    let mut on_screen = player.shown().expect("a first frame").index;
    let mut shown = 0;
    // The clock and the position when the sound started (module doc, Silence).
    let mut sounding: Option<(Timestamp, TimeSpan)> = None;
    let behind = |sounding: Option<(Timestamp, TimeSpan)>, position: TimeSpan| {
        sounding.map_or(TimeSpan::ZERO, |(at, from)| clock.now().since(at) - (position - from))
    };
    player.play();
    while player.position() - begin < span {
        let late = behind(sounding, player.position());
        assert!(late < SLACK, "the position does not follow its clock: {late:?} behind");
        clock.time.advance(step);
        let mut watchdog = Watchdog::new(WATCHDOG);
        loop {
            wakes.drain();
            player.update();
            assert_eq!(player.state(), PlayerState::Playing);
            if let Some(frame) = player.shown().filter(|frame| frame.index != on_screen) {
                assert_eq!(frame.index, on_screen + 1, "a frame was skipped");
                assert_eq!(frame.at, frames(i64::try_from(frame.index).unwrap()));
                on_screen = frame.index;
                shown += 1;
            }
            let next_frame = frames(i64::try_from(on_screen).unwrap() + 1);
            let (heard, drawn) = (clock.output_is_here(), player.position() < next_frame);
            if heard && drawn {
                break;
            }
            assert!(
                wakes.wait(&mut watchdog),
                "a step never settled: the output took the mix: {heard}; the due frame is on \
                 screen: {drawn}; frame {on_screen} at {:?}",
                player.position()
            );
        }
        if sounding.is_none() && player.position() > begin {
            sounding = Some((clock.now(), player.position()));
        }
    }
    let due = usize::try_from((player.position() - begin).as_hns() / frames(1).as_hns()).unwrap();
    DrivenRun { shown, due, behind: behind(sounding, player.position()) }
}

/// Updates `player` until `done` holds, blocking on its `wakes` in between under the hang guard;
/// how long it took on the real clock, for the measurements.
fn wait_for(
    player: &mut Player,
    wakes: &Wakes,
    what: &str,
    done: impl Fn(&Player) -> bool,
) -> TimeSpan {
    let started = QpcClock.now();
    let mut watchdog = Watchdog::new(WATCHDOG);
    loop {
        wakes.drain();
        player.update();
        if done(player) {
            return QpcClock.now().since(started);
        }
        assert!(wakes.wait(&mut watchdog), "{what}: {:?}", player.state());
    }
}

/// One play on the real clock, the UI updating at 60 Hz ([`play_for`]). Everything but `start`
/// counts from the first new frame on: the start waits for the first blocks once.
#[derive(Debug)]
#[expect(dead_code, reason = "a measurement: printed whole, never asserted (RS-TEST-06)")]
struct Run {
    /// From the play to the first new frame on screen.
    start: TimeSpan,
    /// Distinct frames that reached the screen after the first.
    shown: usize,
    /// Frames presented between the start and the end position.
    due: usize,
    /// The longest the picture stood still.
    still: TimeSpan,
    /// The furthest the frame on screen trailed the position.
    max_lag: TimeSpan,
    /// The furthest the position ran from the real time.
    drift: TimeSpan,
}

/// Plays `player` for `span` (or to its end) on the real clock, updating it once per 60 Hz
/// refresh, the way the app's frames do.
fn play_for(player: &mut Player, span: TimeSpan) -> Run {
    let refresh = TimeSpan::from_hns(10_000_000 / 60);
    let begin = player.position();
    player.play();
    let started = QpcClock.now();
    let mut next = started;
    let mut on_screen = player.shown().map(|shown| shown.index);
    // When the first new frame showed, and the position then.
    let mut moving: Option<(Timestamp, TimeSpan)> = None;
    let mut changed = started;
    let (mut shown, mut still, mut max_lag, mut drift) = (0, TimeSpan::ZERO, TimeSpan::ZERO, 0);
    while player.state() == PlayerState::Playing && QpcClock.now().since(started) < span {
        next = next + refresh;
        while next.since(QpcClock.now()) > TimeSpan::ZERO {
            std::thread::yield_now();
        }
        player.update();
        let now = QpcClock.now();
        let position = player.position();
        if let Some(frame) = player.shown()
            && Some(frame.index) != on_screen
        {
            on_screen = Some(frame.index);
            shown += 1;
            changed = now;
            moving.get_or_insert((now, position));
        }
        let Some((since, from)) = moving else { continue };
        if let Some(frame) = player.shown() {
            max_lag = max_lag.max(position - frame.at);
        }
        still = still.max(now.since(changed));
        drift = drift.max(((position - from) - now.since(since)).as_hns().abs());
    }
    let span = player.position() - begin;
    let due = usize::try_from(span.as_hns() / frames(1).as_hns()).unwrap();
    let start = moving.map_or(QpcClock.now().since(started), |(since, _)| since.since(started));
    Run { start, shown, due, still, max_lag, drift: TimeSpan::from_hns(drift) }
}

/// The fixture's renditions, six seconds, as two tracks whose blocks each come
/// [`BLOCK_DELAY_MS`] late.
fn delayed_tracks(temp: &Temp) -> Served {
    let [(video, video_layout), (audio, audio_layout)] = renditions(temp, 2);
    let wait = Serve::Delayed(Duration::from_millis(BLOCK_DELAY_MS.into()));
    Served { tracks: vec![(video, wait, Some(video_layout)), (audio, wait, Some(audio_layout))] }
}

/// The clip of two tracks, both delayed per block, plays on one clock with its sound leading:
/// the position follows the sound of the second track, and every frame of the first reaches
/// the screen, each the next of the one before. Regression: the test played on the real clock
/// and counted the frames a 60 Hz loop saw, which a loaded host cut short (module doc, A driven
/// play).
#[test]
fn a_clip_of_two_tracks_plays_on_one_clock_with_each_track_delayed() {
    let temp = Temp::new("two-tracks-play");
    let (addons, _dial, entry) = hosted(&temp, 1, delayed_tracks(&temp), 6);
    let prepared = addons.streamer().open(&entry).unwrap();
    assert!(matches!(prepared.clip, ClipSource::TwoFiles(_)));
    let clock = Arc::new(Driven::new());
    let (mut player, wakes) = player_on(Arc::clone(&clock) as Arc<dyn Clock>, Sound::Null);
    player.open_source(prepared.clip);
    wait_for(&mut player, &wakes, "the first frame", |player| player.shown().is_some());
    assert_eq!(player.tracks().len(), 1, "the sound of the second track");
    // Past the fixture's first three seconds, into its second run.
    let run = play_driven(&mut player, &wakes, &clock, TimeSpan::from_millis(3_500));
    eprintln!("observed: two tracks delayed 40 ms a block, 3.5 s on a driven clock: {run:?}");
    assert!(player.sounds(), "the sound leads the clock");
    assert!(run.due >= 104, "the play ran its span: {run:?}");
    assert!(run.shown + 1 >= run.due, "every due frame shown: {run:?}");
    assert!(run.behind < SLACK, "the position follows its clock: {run:?}");
    assert_eq!(prepared.stream.state(), PipeState::Ready);
    drop(player);
    prepared.stream.close();
}

/// The add-on ends while the clip plays: both tracks are lost, and the player fails as soon as
/// it needs a block the app does not hold; it never hangs and never runs on to the end. Two
/// minutes of video are four blocks, one more than the window holds (`open::window_blocks`).
#[test]
fn an_addon_killed_while_two_tracks_play_fails_the_player() {
    let temp = Temp::new("two-tracks-killed");
    let [(video, _), (audio, _)] = renditions(&temp, 40);
    assert!(u64::try_from(video.len()).unwrap() > 3 * BLOCK);
    let served =
        Served { tracks: vec![(video, Serve::Blocks, None), (audio, Serve::Blocks, None)] };
    let (addons, dial, entry) = hosted(&temp, 1, served, 120);
    let prepared = addons.streamer().open(&entry).unwrap();
    let clock = Arc::new(Driven::new());
    let (mut player, wakes) = player_on(Arc::clone(&clock) as Arc<dyn Clock>, Sound::Null);
    player.open_source(prepared.clip);
    wait_for(&mut player, &wakes, "the first frame", |player| player.shown().is_some());
    // Half a second of play on the test's clock.
    play_driven(&mut player, &wakes, &clock, TimeSpan::from_millis(500));
    dial.kill();
    assert_eq!(prepared.stream.state(), PipeState::Lost);
    for track in prepared.stream.tracks() {
        assert_eq!(track.state(), PipeState::Lost);
    }
    player.seek(frames(3_500));
    let took = wait_for(&mut player, &wakes, "the failure", |player| {
        matches!(player.state(), PlayerState::Failed(_))
    });
    eprintln!("observed: the player failed {} ms after the seek", took.as_millis());
}

/// First frame and seek of the same clip from the fake add-on, as one track (the muxed clip) and as
/// two (its renditions), each with its stored layout; the budgets are 19 ms and 11 ms (our own).
#[test]
#[ignore = "perf: prints the first frame and the seek of one track and of two; run with --nocapture"]
fn perf_first_frame_and_seek_of_one_track_and_of_two() {
    let temp = Temp::new("two-tracks-perf");
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 1);
    let local = Temp::new("two-tracks-perf-muxed");
    let clip = Clip::new(1).real().write(&local.paths());
    let muxed: Arc<[u8]> = std::fs::read(&clip.video_path).unwrap().into();
    let muxed_layout = layout_of(&muxed);
    let one = Served { tracks: vec![(muxed, Serve::Blocks, Some(muxed_layout))] };
    let two = Served {
        tracks: vec![
            (video, Serve::Blocks, Some(video_layout)),
            (audio, Serve::Blocks, Some(audio_layout)),
        ],
    };
    for (id, name, served) in [(1, "one track", one), (2, "two tracks", two)] {
        let (addons, _dial, entry) = hosted(&temp, id, served, 3);
        let streamer = addons.streamer();
        let (mut firsts, mut seeks) = (Vec::new(), Vec::new());
        for _ in 0..30 {
            let started = QpcClock.now();
            let prepared = streamer.open(&entry).unwrap();
            let (mut player, wakes) = player(Sound::Null);
            player.open_source(prepared.clip);
            wait_for(&mut player, &wakes, "the first frame", |player| player.shown().is_some());
            firsts.push(QpcClock.now().since(started));
            player.seek(frames(75));
            seeks.push(wait_for(&mut player, &wakes, "the seek", |player| {
                player.shown().is_some_and(|shown| shown.index == 75)
            }));
            drop(player);
            prepared.stream.close();
        }
        firsts.sort();
        seeks.sort();
        let us = |span: TimeSpan| span.as_hns() / 10;
        eprintln!(
            "observed: {name}: first frame p50 {} us p90 {} us; seek p50 {} us p90 {} us",
            us(firsts[15]),
            us(firsts[27]),
            us(seeks[15]),
            us(seeks[27])
        );
    }
}

/// Four seconds of the two tracks, both delayed per block, on the real clock with a 60 Hz
/// update: the start, the longest still picture, the lag and the drift, printed. A play paced by
/// the real clock measures and asserts no count (RS-TEST-06): what it sees is the scheduler's
/// (module doc, A driven play).
#[test]
#[ignore = "perf: plays four seconds on the real clock; run alone with --nocapture"]
fn perf_four_seconds_of_two_tracks_delayed_on_the_real_clock() {
    let temp = Temp::new("two-tracks-real-clock");
    let (addons, _dial, entry) = hosted(&temp, 1, delayed_tracks(&temp), 6);
    let prepared = addons.streamer().open(&entry).unwrap();
    let (mut player, wakes) = player(Sound::Null);
    player.open_source(prepared.clip);
    wait_for(&mut player, &wakes, "the first frame", |player| player.shown().is_some());
    let run = play_for(&mut player, TimeSpan::from_secs(4));
    let dropped = run.due.saturating_sub(run.shown + 1);
    eprintln!("observed: two tracks delayed 40 ms a block, 4 s: {run:?}, dropped {dropped}");
    drop(player);
    prepared.stream.close();
}

/// A minute of play of the two tracks, once with the picture's blocks delayed and once with the
/// sound's: frame times on a 60 Hz update and the frames that did not reach the screen, printed
/// (a measurement, RS-TEST-06).
#[test]
#[ignore = "perf: plays two minutes on the real clock; run with --nocapture"]
fn perf_a_minute_of_two_tracks_with_either_delayed() {
    let temp = Temp::new("two-tracks-minute");
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 20);
    let wait = Serve::Delayed(Duration::from_millis(150));
    for (id, name, video_serve, audio_serve) in
        [(1, "video delayed", wait, Serve::Blocks), (2, "audio delayed", Serve::Blocks, wait)]
    {
        let served = Served {
            tracks: vec![
                (Arc::clone(&video), video_serve, Some(Arc::clone(&video_layout))),
                (Arc::clone(&audio), audio_serve, Some(Arc::clone(&audio_layout))),
            ],
        };
        let (addons, _dial, entry) = hosted(&temp, id, served, 60);
        let prepared = addons.streamer().open(&entry).unwrap();
        let (mut player, wakes) = player(Sound::Null);
        player.open_source(prepared.clip);
        wait_for(&mut player, &wakes, "the first frame", |player| player.shown().is_some());
        let run = play_for(&mut player, TimeSpan::from_secs(61));
        let dropped = run.due.saturating_sub(run.shown + 1);
        let ended = player.state();
        eprintln!("observed: {name} 150 ms a block, 60 s: {run:?}, dropped {dropped}, {ended:?}");
        drop(player);
        prepared.stream.close();
    }
}
