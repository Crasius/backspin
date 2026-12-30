//! Measurements of a clip of two tracks from the add-on's files (`two_tracks` holds the tests):
//! the first frame and a seek against one track, four seconds on the real clock with either track
//! delayed, and a minute of play with each. They print what they see and hold nothing: what a play
//! on the real clock shows is the scheduler's.

use std::sync::mpsc;
use std::time::Duration;

use bsp_media::test_support::frames;
use bsp_model::time::{QpcClock, Timestamp};
use ui_theme::test_support::wait::Wakes;

use super::two_tracks::{Gate, Served, hosted, layout_of, player_on, renditions, wait_for};
use super::*;

fn player() -> (Player, Wakes) {
    player_on(Arc::new(QpcClock), Sound::Null)
}

/// What brings the parts of delayed tracks: `wait` late, as from far away, one after another.
struct Far {
    asked: mpsc::Receiver<FromStorage>,
    wait: Duration,
}

impl Far {
    fn new(wait: Duration) -> (Self, Serve) {
        let (asks, asked) = mpsc::channel();
        let far = move |told| {
            // The measurement is over once nobody hears it.
            let _over = asks.send(told);
        };
        (Self { asked, wait }, Serve::Late(Arc::new(far)))
    }

    /// Brings the parts on a thread of its own, to the clip `dial` serves.
    fn begin(self, dial: Arc<FakeDial>) {
        std::thread::spawn(move || {
            while let Ok(told) = self.asked.recv() {
                #[expect(clippy::disallowed_methods, reason = "a test server's wait for a part")]
                std::thread::sleep(self.wait);
                dial.push(told);
            }
        });
    }
}

/// The fixture's renditions, six seconds, as two tracks whose parts each come 40 ms late.
fn delayed_tracks(temp: &Temp) -> (Far, Served) {
    let [(video, video_layout), (audio, audio_layout)] = renditions(temp, 2);
    let (far, late) = Far::new(Duration::from_millis(40));
    let tracks = vec![(video, late.clone(), Some(video_layout)), (audio, late, Some(audio_layout))];
    (far, Served { tracks })
}

/// One play on the real clock, the UI updating at 60 Hz ([`play_for`]). Everything but `start`
/// counts from the first new frame on: the start waits for the first parts once.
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

/// First frame and seek of the same clip from the fake add-on, as one track (the muxed clip) and as
/// two (its renditions), each with its stored layout.
#[test]
#[ignore = "measure: the first frame and a seek of one track and of two; needs an idle PC"]
fn measure_first_frame_and_seek_of_one_track_and_of_two() {
    let temp = Temp::new("two-tracks-perf");
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 1);
    let local = Temp::new("two-tracks-perf-muxed");
    let clip = Clip::new(1).real().write(&local.paths());
    let muxed: Arc<[u8]> = std::fs::read(&clip.video_path).unwrap().into();
    let muxed_layout = layout_of(&muxed);
    let one = Served { tracks: vec![(muxed, Serve::Held, Some(muxed_layout))] };
    let two = Served {
        tracks: vec![
            (video, Serve::Held, Some(video_layout)),
            (audio, Serve::Held, Some(audio_layout)),
        ],
    };
    for (id, name, served) in [(1, "one track", one), (2, "two tracks", two)] {
        let (addons, _dial, entry) = hosted(&temp, id, served, 3);
        let streamer = addons.streamer();
        let (mut firsts, mut seeks) = (Vec::new(), Vec::new());
        for _ in 0..30 {
            let started = QpcClock.now();
            let prepared = streamer.open(&entry).unwrap();
            let (mut player, wakes) = player();
            player.open_source(prepared.clip);
            wait_for(&mut player, &wakes, &mut Gate::open(), |player| player.shown().is_some());
            firsts.push(QpcClock.now().since(started));
            player.seek(frames(75));
            let sought = QpcClock.now();
            wait_for(&mut player, &wakes, &mut Gate::open(), |player| {
                player.shown().is_some_and(|shown| shown.index == 75)
            });
            seeks.push(QpcClock.now().since(sought));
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

/// Four seconds of the two tracks, each part of both delayed, on the real clock with a 60 Hz
/// update: the start, the longest still picture, the lag and the drift, printed. A play paced by
/// the real clock measures and asserts no count (RS-TEST-06)
#[test]
#[ignore = "measure: four seconds of play on the real clock; needs an idle PC"]
fn measure_four_seconds_of_two_tracks_delayed_on_the_real_clock() {
    let temp = Temp::new("two-tracks-real-clock");
    let (far, served) = delayed_tracks(&temp);
    let (addons, dial, entry) = hosted(&temp, 1, served, 6);
    far.begin(dial);
    let prepared = addons.streamer().open(&entry).unwrap();
    let (mut player, wakes) = player();
    player.open_source(prepared.clip);
    wait_for(&mut player, &wakes, &mut Gate::open(), |player| player.shown().is_some());
    let run = play_for(&mut player, TimeSpan::from_secs(4));
    let dropped = run.due.saturating_sub(run.shown + 1);
    eprintln!("observed: two tracks delayed 40 ms a part, 4 s: {run:?}, dropped {dropped}");
    drop(player);
    prepared.stream.close();
}

/// A minute of play of the two tracks, once with the picture's parts delayed and once with the
/// sound's: frame times on a 60 Hz update and the frames that did not reach the screen, printed
/// (a measurement, RS-TEST-06).
#[test]
#[ignore = "measure: two minutes of play on the real clock; needs an idle PC"]
fn measure_a_minute_of_two_tracks_with_either_delayed() {
    let temp = Temp::new("two-tracks-minute");
    let [(video, video_layout), (audio, audio_layout)] = renditions(&temp, 20);
    for (id, name) in [(1, "video delayed"), (2, "audio delayed")] {
        let (far, late) = Far::new(Duration::from_millis(150));
        let (video_serve, audio_serve) =
            if id == 1 { (late, Serve::Held) } else { (Serve::Held, late) };
        let served = Served {
            tracks: vec![
                (Arc::clone(&video), video_serve, Some(Arc::clone(&video_layout))),
                (Arc::clone(&audio), audio_serve, Some(Arc::clone(&audio_layout))),
            ],
        };
        let (addons, dial, entry) = hosted(&temp, id, served, 60);
        far.begin(dial);
        let prepared = addons.streamer().open(&entry).unwrap();
        let (mut player, wakes) = player();
        player.open_source(prepared.clip);
        wait_for(&mut player, &wakes, &mut Gate::open(), |player| player.shown().is_some());
        let run = play_for(&mut player, TimeSpan::from_secs(61));
        let dropped = run.due.saturating_sub(run.shown + 1);
        let ended = player.state();
        eprintln!("observed: {name} 150 ms a part, 60 s: {run:?}, dropped {dropped}, {ended:?}");
        drop(player);
        prepared.stream.close();
    }
}
