//! A clip of two tracks from the add-on's files (`Playback::TwoTracks`): the fixture's video and
//! audio renditions (`bsp_media::read::write_rendition`) served as two tracks, each in files of its
//! own with its own stored layout. What they hold: the clip plays on one clock with the sound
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
//! The decode thread and the null output still run on their own threads, so the driven clock
//! waits for each of them by its state before it moves on, blocking on the player's wakes in
//! between (the decode thread's results, the null output's takes):
//! - **The sound.** The null output takes the mix for the clock's time when its thread next
//!   wakes. The clock notes the time that thread read last (it knows the thread by its name,
//!   `ui_player`'s `player-null-output`), and a step waits until that is the clock's time. The
//!   output is then at most two steps behind when it takes the mix, so one take is one buffer
//!   and the position never jumps by more than six steps between two updates; a step is an
//!   eighth of a frame ([`STEP_DIVISOR`]), so no update finds two new frames due.
//! - **The picture.** A step also waits until the frame due at the position is on screen, so
//!   the decode thread, delayed by its parts, is never outrun.
//! - **Late parts.** What a read of a late track waits for comes when the test lets it ([`Gate`]):
//!   one read's part per step, and one more each time a step still waits for something.
//! - **Silence.** While the sound's ring is empty the output hands out nothing and the position
//!   holds (`ui_player`, the mixer's underruns): the play takes more steps and shows the same
//!   frames. That happens at the start, while the first parts are on their way (each track is
//!   a few pieces here), so how many steps it takes is the scheduler's; the run
//!   counts the position against the clock from the moment the sound started, and [`SLACK`]
//!   bounds how far it may fall behind from then on.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering as AtomicOrdering};
use std::sync::mpsc::{self, Receiver};

use bsp_media::Layout;
use bsp_media::held::PIECE;
use bsp_media::read::{CountingSource, Half, write_rendition};
use bsp_media::test_support::frames;
use bsp_model::time::{Clock, ManualClock, Timestamp};

use ui_theme::test_support::wait::Wakes;

use super::*;

/// One track a fake add-on serves: its bytes, how they come, and its stored layout.
pub(super) type TrackServe = (Arc<[u8]>, Serve, Option<Arc<[u8]>>);
/// A rendition's bytes and its stored layout.
pub(super) type Rendered = (Arc<[u8]>, Arc<[u8]>);

/// What a fake add-on serves for a stream.
#[derive(Clone)]
pub(super) struct Served {
    pub(super) tracks: Vec<TrackServe>,
}

/// Holds the parts of late tracks until the test lets them through (module doc, Late parts).
pub(super) struct Gate {
    waiting: Receiver<FromStorage>,
    dial: OnceLock<Arc<FakeDial>>,
}

impl Gate {
    /// A gate and how a late track is served: what a read waits for goes to the gate, which wakes
    /// the test and holds it there.
    fn new(wake: Wake) -> (Self, Serve) {
        let (asked, waiting) = mpsc::channel();
        let far = move |told| {
            if asked.send(told).is_ok() {
                wake();
            }
        };
        (Self { waiting, dial: OnceLock::new() }, Serve::Late(Arc::new(far)))
    }

    /// The gate of tracks that are not late: nothing waits at it.
    pub(super) fn open() -> Self {
        Self { waiting: mpsc::channel().1, dial: OnceLock::new() }
    }

    /// Lets the part through that was asked for first; whether one waited.
    fn pass(&mut self) -> bool {
        let Ok(first) = self.waiting.try_recv() else { return false };
        self.dial.get().unwrap().push(first);
        true
    }
}

/// The in-memory add-on that serves `served`'s tracks, in files of `folder`, for every stream it
/// opens.
fn serving(folder: &Path, served: Served) -> Arc<FakeDial> {
    let tracks = served.tracks.into_iter().enumerate();
    let shelves: Vec<Shelf> = tracks
        .map(|(at, (bytes, serve, layout))| {
            Shelf::new(&folder.join(at.to_string()), &bytes, layout.as_deref(), serve)
        })
        .collect();
    FakeDial::new(Arc::new(move |message| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::OpenStream { stream, .. } => {
            let tracks = shelves.iter().map(Shelf::track).collect();
            vec![FromStorage::Opened { stream: *stream, tracks }]
        }
        ToStorage::ReadStream { stream, track, want } => {
            let shelf = &shelves[usize::try_from(*track).unwrap()];
            shelf.told((*stream, *track), *want).into_iter().collect()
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
    let dial = serving(&temp.0.join(format!("held-{id}")), served);
    let mut addons = host(Arc::clone(&dial));
    addons.follow(vec![cloud()]);
    (addons, dial, entry)
}

/// A player on `clock` and the wakes of its threads.
pub(super) fn player_on(clock: Arc<dyn Clock>, sound: Sound) -> (Player, Wakes) {
    let wakes = Wakes::new();
    let env = Env { clock, sound, wake: wakes.wake(), redraw: wakes.wake() };
    (Player::with_surface(env, Box::new(Nowhere)), wakes)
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
/// waiting for the sound and the picture on `wakes` and letting late parts through `gate`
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

/// Updates `player` until `done` holds, letting a late part through `gate` or blocking on the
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

/// The clip of two tracks, both with late parts, plays on one clock with its sound leading:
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
    let (addons, dial, entry) = hosted(&temp, 1, served, 6);
    assert!(gate.dial.set(dial).is_ok());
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
    assert_eq!(prepared.stream.state(), HeldState::Ready);
    drop(player);
    prepared.stream.close();
}

/// The add-on ends while the clip plays: both tracks are lost, and the player fails as soon as
/// it needs a part that is not here; it never hangs and never runs on to the end. Of two minutes of
/// video only the parts a read waited for came.
#[test]
fn an_addon_killed_while_two_tracks_play_fails_the_player() {
    let temp = Temp::new("two-tracks-killed");
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 40);
    assert!(u64::try_from(video.len()).unwrap() > 3 * PIECE);
    // Opened by their layouts: without one the open reads through the whole of them.
    let tracks =
        vec![(video, Serve::Asked, Some(video_layout)), (audio, Serve::Asked, Some(audio_layout))];
    let served = Served { tracks };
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
    assert_eq!(prepared.stream.state(), HeldState::Lost);
    for track in prepared.stream.tracks() {
        assert_eq!(track.state(), HeldState::Lost);
    }
    player.seek(frames(3_500));
    wait_for(&mut player, &wakes, &mut gate, |player| {
        matches!(player.state(), PlayerState::Failed(_))
    });
}
