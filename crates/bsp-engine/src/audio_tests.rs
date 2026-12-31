//! The encoder thread over queues the tests fill, without a capture: what wakes it, and what its
//! end leaves behind.

use bsp_audio::{AAC_FRAME, AudioBlock, AudioProducer, AudioSink, CHANNELS, SAMPLE_RATE};
use bsp_model::time::{ManualClock, WallTime};
use bsp_model::units::{ByteSize, TimeBase};

use super::*;
use crate::recording::feed::{Cut, FeedConsumer, feed};
use crate::ring::order::{self, Loss};

/// The frames of one chunk of the queue.
pub(crate) const CHUNK: u32 = AAC_FRAME;

/// What an encoder thread works with, on a clock that stands still.
pub(crate) fn encoding() -> AudioEncoding {
    AudioEncoding {
        bitrate: Bitrate::from_kbps(160),
        clock: SharedClock::new(Arc::new(ManualClock::new(
            Timestamp::default(),
            WallTime::default(),
        ))),
        ring: Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30))),
        specs: Arc::new(SessionSpecs::default()),
        counters: Arc::new(StageCounters::default()),
    }
}

/// The encoder thread on one game track, with the queue's other end and the counters.
fn running() -> (AudioTracks, AudioProducer, Arc<StageCounters>) {
    let (tracks, producer, encoding) = running_on(encoding());
    (tracks, producer, encoding.counters)
}

/// [`running`] on `encoding`, which comes back for the test's own look.
pub(crate) fn running_on(encoding: AudioEncoding) -> (AudioTracks, AudioProducer, AudioEncoding) {
    let (producer, consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let mut tracks =
        AudioTracks { captures: Vec::new(), counted: Vec::new(), commands: None, thread: None };
    let kept = AudioEncoding {
        bitrate: encoding.bitrate,
        clock: encoding.clock.clone(),
        ring: Arc::clone(&encoding.ring),
        specs: Arc::clone(&encoding.specs),
        counters: Arc::clone(&encoding.counters),
    };
    tracks.encode(vec![(AudioTrackKind::Game, consumer)], encoding).unwrap();
    (tracks, producer, kept)
}

/// The time of frame `frame` of the tests' sound.
pub(crate) fn time_of(frame: u32) -> Timestamp {
    let at = TimeBase::new(1, SAMPLE_RATE).span_of(i64::from(frame)).unwrap();
    Timestamp::from_hns(10_000_000) + at
}

/// The chunks `numbers` of a steady sound, as a capture hands them on.
pub(crate) fn play(producer: &mut AudioProducer, numbers: std::ops::Range<u32>) {
    for n in numbers {
        let samples = vec![0.25; usize::try_from(CHUNK).unwrap() * CHANNELS];
        let track = AudioTrackKind::Game;
        producer.push(AudioBlock { track, time: time_of(n * CHUNK), frames: &samples });
    }
}

/// Returns once the encoder thread is done with every command before this one: it drops the feed of
/// a track that does not run at once.
pub(crate) fn until_commands_are_done(tracks: &AudioTracks) {
    let (mut nobodys, out) = feed(64);
    nobodys.wakes(thread::current());
    assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Microphone, nobodys)])));
    until_released(&out);
}

/// The times of the packets a recording's feed holds.
fn recorded(feed: &mut FeedConsumer) -> Vec<Timestamp> {
    std::iter::from_fn(|| feed.next(&mut Vec::new(), |record| record.pts)).collect()
}

/// Blocks until the encoder thread let the feed's other end go.
fn until_released(feed: &FeedConsumer) {
    while !feed.is_finished() {
        thread::park();
    }
}

/// A device that delivers nothing leaves the encoder thread parked without a timeout, so a
/// command has to wake it: each feed goes only once the thread takes the command after it.
#[test]
fn a_command_reaches_the_encoder_thread_while_no_sound_comes() {
    let (tracks, producer, counters) = running();
    let mut before: Option<FeedConsumer> = None;
    for _ in 0..50 {
        let (mut next, out) = feed(64);
        next.wakes(thread::current());
        assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, next)])));
        if let Some(before) = before.replace(out) {
            until_released(&before);
        }
    }
    assert!(tracks.command(AudioCommand::StopFeed));
    until_released(&before.unwrap());
    drop(producer);
    tracks.stop(&counters);
}

/// The sound's last packets sit in the queue, in an unfinished chunk and in the AAC encoder when
/// the captures end; a recording gets all of them.
#[test]
fn the_end_of_the_captures_brings_every_packet_out() {
    for frames in [0, 1, AAC_FRAME, 3 * AAC_FRAME + 7, 2 * SAMPLE_RATE] {
        let (tracks, mut producer, counters) = running();
        let (recording, mut out) = feed(1 << 20);
        assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, recording)])));
        let samples = vec![0.25; usize::try_from(frames).unwrap() * CHANNELS];
        let time = Timestamp::from_hns(10_000_000);
        producer.push(AudioBlock { track: AudioTrackKind::Game, time, frames: &samples });
        producer.finish();
        drop(producer);
        tracks.stop(&counters);
        let mut packets = 0;
        while out.next(&mut Vec::new(), |_| ()).is_some() {
            packets += 1;
        }
        assert_eq!(packets, frames.div_ceil(AAC_FRAME), "{frames} frames");
        assert!(out.is_finished());
    }
}

/// One chunk waits in the queue without a wake (every second one brings it) when a clip is cut, and
/// the AAC encoder keeps the two newest: the cut waits until that chunk's packet is in the ring,
/// which each following chunk brings nearer, an odd one too.
#[test]
fn a_cut_holds_the_odd_chunk_that_waited_in_the_queue() {
    for chunks in [1, 2, 7] {
        let (tracks, mut producer, encoding) = running_on(encoding());
        play(&mut producer, 0..chunks);
        let (answer, answers) = order::awaited();
        assert!(tracks.command(AudioCommand::Cut(answer)));
        until_commands_are_done(&tracks);
        play(&mut producer, chunks..chunks + 2);
        assert_eq!(answers.wait(), []);
        let newest = encoding.ring.newest_sound(AudioTrackKind::Game);
        assert_eq!(newest, Some(time_of((chunks - 1) * CHUNK)), "{chunks} chunks");
        drop(producer);
        tracks.stop(&encoding.counters);
    }
}

/// A recording that stops while the sound goes on gets the packets of everything that waited then,
/// and none after; the next one goes on behind it.
#[test]
fn a_live_stop_ends_the_feed_behind_the_sound_of_before_it() {
    let (tracks, mut producer, counters) = running();
    let (first, mut first_out) = feed(1 << 16);
    let (second, mut second_out) = feed(1 << 16);
    assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, first)])));
    until_commands_are_done(&tracks);
    play(&mut producer, 0..5);
    assert!(tracks.command(AudioCommand::StopFeed));
    assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, second)])));
    until_commands_are_done(&tracks);
    assert!(!first_out.is_finished(), "two packets of before the stop are still to come");
    play(&mut producer, 5..9);
    producer.finish();
    drop(producer);
    tracks.stop(&counters);
    let at = |chunks: std::ops::Range<u32>| chunks.map(|n| time_of(n * CHUNK)).collect::<Vec<_>>();
    assert_eq!(recorded(&mut first_out), at(0..5));
    assert_eq!(recorded(&mut second_out), at(5..9));
    assert!(first_out.is_finished() && second_out.is_finished());
}

/// A recording whose pictures ended ends each track with the first chunk that begins after the last
/// picture (`recording::writer`, End), whether that one came already or not.
#[test]
fn a_track_ends_where_the_pictures_ended() {
    for played in [5, 9] {
        let (tracks, mut producer, counters) = running();
        let (recording, mut out) = feed(1 << 16);
        assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, recording)])));
        play(&mut producer, 0..played);
        until_commands_are_done(&tracks);
        assert!(tracks.command(AudioCommand::EndFeed(time_of(6 * CHUNK))));
        until_commands_are_done(&tracks);
        assert!(!out.is_finished(), "its last chunks are still to come");
        play(&mut producer, played..12);
        producer.finish();
        drop(producer);
        tracks.stop(&counters);
        let last = played.max(8);
        let held = (0..last).map(|n| time_of(n * CHUNK)).collect::<Vec<_>>();
        assert_eq!(recorded(&mut out), held, "{played} chunks played before the end");
        assert_eq!(out.cut(), None);
    }
}

/// Regression: a track whose capture ended before the others' lost the two chunks its encoder held
/// for the recording that ended with it.
#[test]
fn a_track_that_ends_before_the_others_brings_its_last_packets_out() {
    let (mut producer, consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let (goes_on, other) = audio_queue(AudioTrackKind::Microphone, QUEUE_CHUNKS);
    let mut tracks =
        AudioTracks { captures: Vec::new(), counted: Vec::new(), commands: None, thread: None };
    let both = vec![(AudioTrackKind::Game, consumer), (AudioTrackKind::Microphone, other)];
    tracks.encode(both, encoding()).unwrap();
    let (mut recording, mut out) = feed(1 << 16);
    recording.wakes(thread::current());
    assert!(tracks.command(AudioCommand::StartFeed(vec![(AudioTrackKind::Game, recording)])));
    play(&mut producer, 0..3);
    assert!(tracks.command(AudioCommand::StopFeed));
    producer.finish();
    drop(producer);
    let mut held = recorded(&mut out);
    while !out.is_finished() {
        thread::park();
        held.append(&mut recorded(&mut out));
    }
    assert_eq!(held, (0..3).map(|n| time_of(n * CHUNK)).collect::<Vec<_>>());
    assert_eq!(out.cut(), None, "nothing is missing");
    drop(goes_on);
    tracks.stop(&StageCounters::default());
}

/// A track whose device is gone brings no chunk that would push the last packets out: the cut
/// waits [`SOUND_WAIT`] on the clock, then goes on without them, and a recording whose pictures
/// ended ends with what is there.
#[test]
fn a_track_that_brings_nothing_more_ends_the_wait_for_it() {
    let (mut producer, consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let (_commands, receiver) = mpsc::sync_channel(COMMANDS);
    let thread = EncoderThread { encoding: encoding(), commands: receiver };
    let mut tracks = [thread.track(AudioTrackKind::Game, consumer).unwrap()];
    play(&mut producer, 0..1);
    let (answer, answers) = order::awaited();
    let (recording, out) = feed(1 << 16);
    tracks[0].route.attach(recording);
    assert!(encode_waiting(&mut tracks));
    tracks[0].route.cut(answer);
    tracks[0].route.end_at(time_of(5 * CHUNK));
    for (after, waits) in [(TimeSpan::ZERO, true), (SOUND_WAIT, false)] {
        // The wake that is already there ends the park at once.
        thread::current().unpark();
        wait_for_sound(&mut tracks, time_of(0) + after);
        assert_eq!(tracks[0].route.waits(), waits);
    }
    assert_eq!(answers.wait(), [Loss::Silent(1)]);
    assert!(out.is_finished());
    assert_eq!(out.cut(), Some(Cut::Silent));
}
