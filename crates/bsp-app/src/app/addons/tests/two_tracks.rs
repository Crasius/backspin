//! A clip of two tracks through the add-on's pipes (`Playback::TwoTracks`): the fixture's video and
//! audio renditions (`bsp_media::read::write_rendition`) served as two tracks, each on its own
//! pipes with its own stored layout. What they hold: the clip plays on one clock with the sound
//! leading (the player's null output) and either track late; an add-on killed while it plays
//! fails the player. `two_tracks_measure` holds the measurements on the real clock.
//!
//! # A driven play
//! What a play shows (every frame, in order, the position following the sound) is tested on a
//! clock the test moves ([`Driven`], [`play_driven`]), never on the real one: a play on the real
//! clock shows every frame only while the thread that updates the player runs once per frame,
//! and on a loaded host it does not (the test that counted frames on the real clock failed in
//! parallel runs and passed alone).
//!
//! The pipes, the decode thread and the null output still run on their own threads, so the
//! driven clock waits for each of them by its state before it moves on, blocking on
//! the player's wakes in between (the decode thread's results, the null output's takes):
//! - **The sound.** The null output takes the mix for the clock's time when its thread next
//!   wakes. The clock notes the time that thread read last (it knows the thread by its name,
//!   `ui_player`'s `player-null-output`), and a step waits until that is the clock's time. The
//!   output is then at most two steps behind when it takes the mix, so one take is one buffer
//!   and the position never jumps by more than six steps between two updates; a step is an
//!   eighth of a frame ([`STEP_DIVISOR`]), so no update finds two new frames due.
//! - **The picture.** A step also waits until the frame due at the position is on screen, so
//!   the decode thread, delayed by its blocks, is never outrun.
//! - **Late blocks.** A late track's pipes answer when the test lets them ([`Gate`]): one block
//!   per step, and one more each time a step still waits for something.
//! - **Silence.** While the sound's ring is empty the output hands out nothing and the position
//!   holds (`ui_player`, the mixer's underruns): the play takes more steps and shows the same
//!   frames. That happens at the start, while the first blocks are on their way (each track is
//!   one block here), so how many steps it takes is the scheduler's; the run
//!   counts the position against the clock from the moment the sound started, and [`SLACK`]
//!   bounds how far it may fall behind from then on.

use std::sync::atomic::{AtomicI64, Ordering as AtomicOrdering};
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_addon::block::BLOCK;
use bsp_media::Layout;
use bsp_media::read::{CountingSource, Half, write_rendition};
use bsp_media::test_support::frames;
use bsp_model::time::{Clock, ManualClock, Timestamp};

use ui_theme::test_support::wait::Wakes;

use super::*;

/// One track a fake add-on serves: its bytes, how its pipes answer, and its stored layout.
pub(super) type TrackServe = (Arc<[u8]>, Serve, Option<Arc<[u8]>>);
/// A rendition's bytes and its stored layout.
pub(super) type Rendered = (Arc<[u8]>, Arc<[u8]>);

/// What a fake add-on serves for a stream.
#[derive(Clone)]
pub(super) struct Served {
    pub(super) tracks: Vec<TrackServe>,
}

/// Holds the blocks of late tracks until the test lets them through (module doc, Late blocks).
pub(super) struct Gate(Receiver<Sender<()>>);

impl Gate {
    /// A gate and how a late track's pipes answer: each request goes to the gate, wakes the test
    /// and waits there.
    fn new(wake: Wake) -> (Self, Serve) {
        let (asked, waiting) = mpsc::channel();
        let late = move || {
            let (release, released) = mpsc::channel();
            if asked.send(release).is_ok() {
                wake();
                // Fails once the test dropped the gate; then nobody waits for the block.
                let _test_over = released.recv();
            }
        };
        (Self(waiting), Serve::After(Arc::new(late)))
    }

    /// The gate of tracks that are not late: nothing waits at it.
    pub(super) fn open() -> Self {
        Self(mpsc::channel().1)
    }

    /// Lets the block through that was asked for first; whether one waited.
    fn pass(&mut self) -> bool {
        let first = self.0.try_recv();
        first.is_ok_and(|release| release.send(()).is_ok())
    }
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
                        fake::serve_track(pipe, Arc::clone(bytes), serve.clone());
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
pub(super) fn layout_of(bytes: &[u8]) -> Arc<[u8]> {
    let walked = Layout::walk(&CountingSource::new(bytes.to_vec(), "local")).unwrap();
    let identity = bsp_media::SourceIdentity::new(b"\"etag\"").unwrap();
    walked.bound_to(identity).encode().unwrap().into()
}

/// The fixture's renditions, `cycles` times three seconds, and their layouts.
pub(super) fn renditions(temp: &Temp, cycles: usize) -> [Rendered; 2] {
    [Half::Video, Half::Audio].map(|half| {
        let path = temp.0.join(format!("{half:?}.mp4"));
        write_rendition(&path, half, cycles).unwrap();
        let bytes: Arc<[u8]> = std::fs::read(&path).unwrap().into();
        let layout = layout_of(&bytes);
        (bytes, layout)
    })
}

/// A host with the add-on of `served` switched on, and the clip `id` it plays, `seconds` long.
pub(super) fn hosted(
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

/// A player on `clock` and the wakes of its threads.
pub(super) fn player_on(clock: Arc<dyn Clock>, sound: Sound) -> (Player, Wakes) {
    let wakes = Wakes::new();
    let env = Env { clock, sound, wake: wakes.wake() };
    (Player::with_surface(env, Box::<NoSurface>::default()), wakes)
}

/// The name `ui_player` gives the thread of its null output (`Sound::Null`).
const NULL_OUTPUT: &str = "player-null-output";

/// Steps of the driven clock per frame of the clip (module doc, A driven play).
const STEP_DIVISOR: i64 = 8;

/// How far the position of a driven play may fall behind its clock, once its sound started,
/// before the play counts as not following it (module doc, Silence). Our own: 200 ms of a 3.5 s
/// play, far above the output's own lag of a step or two.
const SLACK: TimeSpan = TimeSpan::from_millis(200);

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
/// waiting for the sound and the picture on `wakes` and letting late blocks through `gate`
/// (module doc, A driven play). It fails when a frame is skipped or when the position falls
/// [`SLACK`] behind the clock after the sound started.
fn play_driven(
    player: &mut Player,
    (wakes, gate): (&Wakes, &mut Gate),
    clock: &Driven,
    span: TimeSpan,
) -> DrivenRun {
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
        gate.pass();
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
            if clock.output_is_here() && player.position() < next_frame {
                break;
            }
            if !gate.pass() {
                wakes.next();
            }
        }
        if sounding.is_none() && player.position() > begin {
            sounding = Some((clock.now(), player.position()));
        }
    }
    let due = usize::try_from((player.position() - begin).as_hns() / frames(1).as_hns()).unwrap();
    DrivenRun { shown, due, behind: behind(sounding, player.position()) }
}

/// Updates `player` until `done` holds, letting a late block through `gate` or blocking on the
/// player's `wakes` in between.
pub(super) fn wait_for(
    player: &mut Player,
    wakes: &Wakes,
    gate: &mut Gate,
    done: impl Fn(&Player) -> bool,
) {
    loop {
        wakes.drain();
        player.update();
        if done(player) {
            return;
        }
        if !gate.pass() {
            wakes.next();
        }
    }
}

/// The clip of two tracks, both with late blocks, plays on one clock with its sound leading:
/// the position follows the sound of the second track, and every frame of the first reaches
/// the screen, each the next of the one before. Regression: the test played on the real clock
/// and counted the frames a 60 Hz loop saw, which a loaded host cut short (module doc, A driven
/// play).
#[test]
fn a_clip_of_two_tracks_plays_on_one_clock_with_each_track_delayed() {
    let temp = Temp::new("two-tracks-play");
    let clock = Arc::new(Driven::new());
    let (mut player, wakes) = player_on(Arc::clone(&clock) as Arc<dyn Clock>, Sound::Null);
    let (mut gate, late) = Gate::new(wakes.wake());
    // The fixture's renditions, six seconds.
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 2);
    let served = Served {
        tracks: vec![(video, late.clone(), Some(video_layout)), (audio, late, Some(audio_layout))],
    };
    let (addons, _dial, entry) = hosted(&temp, 1, served, 6);
    let prepared = addons.streamer().open(&entry).unwrap();
    assert!(matches!(prepared.clip, ClipSource::TwoFiles(_)));
    player.open_source(prepared.clip);
    wait_for(&mut player, &wakes, &mut gate, |player| player.shown().is_some());
    assert_eq!(player.tracks().len(), 1, "the sound of the second track");
    // Past the fixture's first three seconds, into its second run.
    let waits = (&wakes, &mut gate);
    let run = play_driven(&mut player, waits, &clock, TimeSpan::from_millis(3_500));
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
    let mut gate = Gate::open();
    wait_for(&mut player, &wakes, &mut gate, |player| player.shown().is_some());
    // Half a second of play on the test's clock.
    play_driven(&mut player, (&wakes, &mut gate), &clock, TimeSpan::from_millis(500));
    dial.kill();
    assert_eq!(prepared.stream.state(), PipeState::Lost);
    for track in prepared.stream.tracks() {
        assert_eq!(track.state(), PipeState::Lost);
    }
    player.seek(frames(3_500));
    wait_for(&mut player, &wakes, &mut gate, |player| {
        matches!(player.state(), PlayerState::Failed(_))
    });
}
