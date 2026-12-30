//! The end of a recording with its stages (`control::live::stages`, An end), a child of the frame
//! path's module for its helpers: the real video and audio threads and the real writer, fed at the
//! captures' places.

use bsp_audio::{AudioBlock, AudioSink, CHANNELS};
use bsp_model::clip::AudioTrackKind;

use super::*;
use crate::audio::tests::{CHUNK, encoding, play, running_on, time_of, until_commands_are_done};
use crate::audio::{AudioCommand, AudioEncoding};
use crate::control::{Live, stages};
use crate::frame::capture::CAPTURE_DEPTH;

/// The end comes while the video thread works on the last frame of a round (`frame::video`), the
/// fourth, with a fifth behind it, and in the middle of a chunk of sound: the last frame that came and
/// the last tone are the recording's last ones. Regression: a stop was a cut, whose recording ended
/// before the frames that waited, before the one the pacer still held and at the last full chunk of
/// sound.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_a_recording_that_ends_with_its_stages_holds_the_last_frame_and_the_last_tone() {
    let root = RunRoot::new("e2e-end");
    // The sound begins at a second (`time_of`), the recording a frame before it.
    let (mut path, clock) = path_with_frames(FPS);
    let (ring, specs) = (Arc::clone(&path.ring), Arc::clone(&path.specs));
    let (tracks, mut producer, _) = running_on(AudioEncoding { ring, specs, ..encoding() });
    // The track's spec is there, so the file has the track.
    until_commands_are_done(&tracks);
    let ((run, outcome), feeds) = path.open_recording(&root.paths(), ClipKind::Recording);
    assert!(path.video().send(EncoderCommand::StartFeed(feeds.video)));
    assert!(tracks.command(AudioCommand::StartFeed(feeds.audio)));
    capture_frames(&mut path, &clock, FPS..FPS + 20);
    play(&mut producer, 0..10);
    // The round is over: the next frame begins one.
    assert_eq!(path.cut(), []);

    let size = FrameSize::new(1280, 720);
    let surfaces: Vec<_> =
        (FPS + 21..FPS + 25).map(|n| (n, pattern_surface(&path.device, size, n))).collect();
    let mut coming = surfaces.into_iter();
    let mut sink = CaptureSink::new(
        Arc::clone(&path.device),
        Arc::clone(&path.input),
        Arc::default(),
        Arc::clone(&path.counters),
    );
    let mut hand_on = move |frames: usize| {
        for (n, surface) in coming.by_ref().take(frames) {
            let time = Timestamp::from_hns(i64::from(n) * 10_000_000 / i64::from(FPS));
            clock.set(time);
            let buffer = CaptureBuffer::of(surface);
            sink.on_frame(CapturedFrame { buffer, size, format: CaptureFormat::Bgra8, time });
        }
    };
    let told = path.video().told();
    let (busy, is_busy) = mpsc::channel();
    let (mut handled, mut sound) = (0, Some(producer));
    let ends = move || {
        handled += 1;
        if handled == 1 {
            hand_on(CAPTURE_DEPTH - 1);
        }
        let Some(mut producer) = sound.take_if(|_| handled == CAPTURE_DEPTH) else { return };
        hand_on(1);
        play(&mut producer, 10..13);
        let tone = vec![0.25; usize::try_from(CHUNK / 2).unwrap() * CHANNELS];
        let time = time_of(13 * CHUNK);
        producer.push(AudioBlock { track: AudioTrackKind::Game, time, frames: &tone });
        busy.send(()).unwrap();
        // The stop wakes this thread.
        while !told.load(Ordering::Acquire) {
            std::thread::park();
        }
        // As a capture ends its queue.
        producer.finish();
    };
    seam::after_each_item(Some(Box::new(ends)));
    let first = pattern_surface(&path.device, size, FPS + 20);
    path.hand_on(
        CaptureBuffer::of(first),
        size,
        Timestamp::from_hns(i64::from(FPS + 20) * 10_000_000 / 60),
    );
    is_busy.recv().unwrap();
    let Some(Stage::Whole(video)) = path.stage.take() else { unreachable!("the whole path") };
    let shared = (Arc::clone(&path.ring), Arc::clone(&path.specs));
    stages::end(&mut Live::of_stages(shared, video, tracks), &path.counters);
    seam::after_each_item(None);

    let outcome = outcome.recv().unwrap();
    run.join();
    assert_eq!(outcome.cut_short, None);
    let video = outcome.entry.unwrap().video_path;
    let (_, back) = size_and_counters(&video);
    assert_eq!(back.counters, (FPS - 1..FPS + 25).collect::<Vec<_>>());
    let file = Mp4File::open(&video).unwrap();
    let sound = file.audio_tracks().next().unwrap();
    assert_eq!(file.samples(sound).len(), 14, "thirteen chunks and the half one");
}
