//! The picture's wait for its sound (module doc), with an opening the tests hold back.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use bsp_audio::AudioSink;
use bsp_media::codec::FrameSample;
use bsp_media::{Mp4File, SourcedClip};
use bsp_model::time::{TimeSpan, Timestamp};

use super::*;
use crate::audio::tests::{CHUNK, encoding, play, running_on, time_of};
use crate::clips::disk::sourced;
use crate::clips::timeline::clip_samples;
use crate::clips::timeline::tests::video_spec;

/// Longer than any clock runs, so that only the event ends a wait.
const FOR_GOOD: Duration = Duration::MAX;

/// An opening that brings what `open` does, once the test sends the word.
fn held_back<S: Send + 'static>(
    open: impl FnOnce() -> S + Send + 'static,
) -> (Opening<S>, Sender<()>) {
    let (go, word) = mpsc::channel();
    let sound = Opening::begin(move || {
        word.recv().unwrap();
        open()
    });
    (sound, go)
}

/// A folder of the test's own, gone with it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // A file a failed test left open keeps the folder; the next run uses its own name.
        let _left_behind = std::fs::remove_dir_all(&self.0);
    }
}

/// Regression: a start opened its sound behind its picture, and its first clip began silent. The
/// sound opens only once the picture waits for it, so a picture that does not wait comes first.
#[test]
fn the_capture_begins_behind_the_sound_that_opens() {
    let (done, order) = mpsc::channel();
    let opened = done.clone();
    let (mut sound, go) = held_back(move || opened.send("sound").unwrap());
    sound.waits = Some(go);
    first(Some(&sound), FOR_GOOD, || done.send("picture").unwrap());
    // Nobody else gives the word to a sound the picture did not wait for.
    drop((done, sound.waits.take()));
    sound.end().unwrap();
    assert_eq!(order.iter().collect::<Vec<_>>(), ["sound", "picture"]);
}

/// A sound that does not answer costs no picture, and once it opens after all, a clip's file holds
/// it where it was played: behind the silence, on time to the sample.
#[test]
fn a_sound_that_does_not_answer_joins_the_running_picture_in_its_place() {
    const LATE: u32 = 20;
    const FRAMES: i64 = 60;
    let encoding = encoding();
    let (ring, specs) = (Arc::clone(&encoding.ring), Arc::clone(&encoding.specs));
    let (sound, go) = held_back(move || running_on(encoding));
    let frame = |n: i64| time_of(0) + TimeSpan::from_hns(n * 10_000_000 / 60);
    let show = |frames: std::ops::Range<i64>| {
        for n in frames {
            ring.push_video(frame(n), n == 0, FrameSample::Whole(&[1; 500]));
        }
    };
    specs.set_video(video_spec(60));
    first(Some(&sound), Duration::ZERO, || show(0..FRAMES / 2));
    assert_eq!(ring.newest_video(), Some(frame(FRAMES / 2 - 1)), "the picture runs without it");

    go.send(()).unwrap();
    let (tracks, mut producer, kept) = sound.end().unwrap();
    show(FRAMES / 2..FRAMES);
    play(&mut producer, LATE..LATE + 10);
    producer.finish();
    drop(producer);
    tracks.stop(&kept.counters);

    let end = frame(FRAMES - 1);
    let (tracks, snapshot) = ring.clip(&specs, time_of(0), end, end).unwrap();
    let samples = clip_samples(&snapshot, &tracks);
    let all = tracks.all();
    let (written, mut source) = sourced(&all, &samples, &snapshot);
    let name = format!("bsp-engine-late-sound-{}", std::process::id());
    let folder = Folder(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("clip.mp4");
    let clip = SourcedClip { tracks: &written, window: None, created: None };
    clip.write(&path, &mut source).unwrap();

    let file = Mp4File::open(&path).unwrap();
    let track = file.audio_tracks().next().unwrap();
    let spec = file.track(track).unwrap();
    let played: Vec<_> =
        file.samples(track).iter().map(|s| spec.presentation_time(s.pts)).collect();
    let expected: Vec<_> =
        (LATE..LATE + 10).map(|n| time_of(n * CHUNK).since(time_of(0))).collect();
    assert_eq!(played, expected);
}

/// A sound that fails, one track or the thread that opens it, ends the picture's wait and is told;
/// the picture runs.
#[test]
fn a_sound_that_fails_to_open_leaves_the_picture() {
    let none = || AudioTracks::start(AudioStart { sources: Vec::new(), encoding: encoding() }).0;
    let refused = move || (none(), vec![(AudioTrackKind::Microphone, "no device".to_owned())]);
    let panics = || -> Opened { panic!("the test's own") };
    let cases: [(Box<dyn FnOnce() -> Opened + Send>, _); 2] = [
        (Box::new(refused), (AudioTrackKind::Microphone, "no device")),
        (Box::new(panics), (AudioTrackKind::Game, "the thread that opens it panicked")),
    ];
    for (open, (kind, reason)) in cases {
        let encoding = encoding();
        let mut live = Live::without_threads(encoding.ring, encoding.specs);
        let (picture, failed) = beside(&mut live, open, |live, sound| {
            first(Some(sound), FOR_GOOD, || {
                live.ring.push_video(Timestamp::default(), true, FrameSample::Whole(&[1; 500]));
                "runs"
            })
        });
        assert_eq!(picture, "runs");
        assert_eq!(live.ring.newest_video(), Some(Timestamp::default()));
        assert_eq!(failed, [(kind, reason.to_owned())]);
        assert_eq!(live.audio.is_some(), kind == AudioTrackKind::Microphone, "{reason}");
    }
}
