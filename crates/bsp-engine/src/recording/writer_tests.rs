use std::sync::{Arc, Mutex, mpsc};

use bsp_media::Mp4File;
use bsp_model::clip::{AudioTrackKind, ClipKind, FacetKind, MatchMark, RoundMark};
use bsp_model::event::Event;
use bsp_model::event::RoundState::{Over, Playing};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::Bitrate;
use bsp_store::AppPaths;

use super::*;
use crate::clips::platform::probes::thread_priorities;
use crate::clips::timeline::SessionSpecs;
use crate::clips::timeline::tests::{audio_spec, video_spec};
use crate::recording::feed::{Cut, feed};
use crate::recording::{Feeds, RecordingRun};

/// 60 fps frames and AAC packets at 48 kHz, in 100 ns.
const FRAME: i64 = 166_667;
const AAC: i64 = 213_333;

/// A recording of CS2 into `paths`, 60 fps video and the game's audio, read from `video` and
/// `audio`'s feeds.
fn parts(paths: &AppPaths, video: FeedConsumer, audio: Vec<FeedConsumer>) -> WriterParts {
    let specs = SessionSpecs::default();
    specs.set_video(video_spec(60));
    specs.publish_audio(audio_spec(AudioTrackKind::Game), |_, _| {});
    let clock =
        ManualClock::new(Timestamp::default(), WallTime::from_unix_millis(1_700_000_000_000));
    let draft = Draft {
        id: ClipId::new(&clock),
        game: GameId::new("cs2"),
        game_name: "Counter-Strike 2".to_owned(),
        kind: ClipKind::Recording,
        created: clock.wall_now(),
        moment: (clock.now(), clock.wall_now()),
        bitrate: None,
        title: None,
        facets: Vec::new(),
        known: Ext::new(),
        events: &[],
    };
    WriterParts {
        video,
        audio,
        specs: Arc::new(specs),
        draft,
        library: Catalogue::of(paths),
        utc_offset_minutes: 0,
        markers: Arc::default(),
        rate_changed: Arc::default(),
        facets: Arc::default(),
        known: Arc::default(),
        input: None,
        pictures_ended: Box::new(|_| {}),
    }
}

/// A test's own data folders under the temp folder.
fn scratch(name: &str) -> (std::path::PathBuf, AppPaths) {
    let root =
        std::env::temp_dir().join(format!("bsp-engine-writer-{name}-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    (root, paths)
}

#[test]
fn a_cut_video_ends_the_recording_with_its_reason_and_the_audio_up_to_the_last_frame() {
    let (root, paths) = scratch("cut");
    let (mut video, video_out) = feed(1 << 16);
    let (mut audio, audio_out) = feed(1 << 16);
    let at = |hns: i64| Timestamp::from_hns(10_000_000 + hns);
    // One second of video, the audio running 0.5 s past its last frame.
    for n in 0..60 {
        assert!(video.push(Stream::Video, at(n * FRAME), n == 0, &[7; 64]));
    }
    for n in 0..70 {
        assert!(audio.push(Stream::Audio(AudioTrackKind::Game), at(n * AAC), false, &[9; 32]));
    }
    let last_video = at(59 * FRAME);
    let kept = (0..70).filter(|n| at(n * AAC) <= last_video).count();
    video.cut(Cut::DeviceLost);
    // The audio producer stays: only the cut ends the recording.
    let outcome = run(parts(&paths, video_out, vec![audio_out]));
    drop(audio);

    assert_eq!(outcome.cut_short.as_deref(), Some(Cut::DeviceLost.reason()));
    let entry = outcome.entry.unwrap();
    let file = Mp4File::open(&entry.video_path).unwrap();
    let video_track = file.video_track().unwrap();
    let audio_track = file.audio_tracks().next().unwrap();
    assert_eq!(file.samples(video_track).len(), 60);
    assert_eq!(file.samples(audio_track).len(), kept, "the audio up to the last frame");
    let video_end = file.track(video_track).unwrap().presented_duration();
    let audio_end = file.track(audio_track).unwrap().presented_duration();
    assert!(audio_end <= video_end + TimeSpan::from_hns(AAC), "{audio_end} past {video_end}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_finished_recording_leaves_its_writer_in_background_mode() {
    let (root, paths) = scratch("priority");
    let (mut video, video_out) = feed(1 << 16);
    let (audio, audio_out) = feed(1 << 16);
    for n in 0..60 {
        let at = Timestamp::from_hns(10_000_000 + n * FRAME);
        assert!(video.push(Stream::Video, at, n == 0, &[7; 64]));
    }
    drop((video, audio));
    let (outcome, memory) = std::thread::spawn(move || {
        let outcome = run(parts(&paths, video_out, vec![audio_out]));
        (outcome, thread_priorities().1)
    })
    .join()
    .unwrap();
    assert!(outcome.entry.is_ok(), "{outcome:?}");
    // The sidecar follows in background mode (module doc, Priority), which
    // lowers the memory priority to very low.
    assert_eq!(memory, 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// A recording over a live rate change (`control::live`, Live changes): its sidecar names the
/// file's own average, not the bitrate of its start.
#[test]
fn a_recording_whose_rate_control_changed_names_its_measured_bitrate() {
    let configured = Bitrate::from_mbps(80);
    for changed in [false, true] {
        let (root, paths) = scratch(if changed { "rate-changed" } else { "rate-kept" });
        let (mut video, video_out) = feed(1 << 16);
        let (audio, audio_out) = feed(1 << 16);
        for n in 0..60 {
            let at = Timestamp::from_hns(10_000_000 + n * FRAME);
            assert!(video.push(Stream::Video, at, n == 0, &[7; 64]));
        }
        drop((video, audio));
        let mut parts = parts(&paths, video_out, vec![audio_out]);
        parts.draft.bitrate = Some(configured);
        parts.rate_changed.store(changed, Ordering::Relaxed);
        let bitrate = run(parts).entry.unwrap().sidecar.video.bitrate;
        if changed {
            // 60 frames of 64 bytes in a second, and the file's boxes.
            assert!((1..1_000_000).contains(&bitrate.as_bps()), "{bitrate:?}");
        } else {
            assert_eq!(bitrate, configured);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A recording is filed under the facets that held last while it ran (`crate::clips::facets`, A
/// recording's facets): the ones at its start, or the stretch the control thread told it last.
#[test]
fn a_recording_carries_the_facets_of_its_start_or_the_ones_it_was_told_last() {
    let facet = |kind, value: &str| Facet { kind, value: value.to_owned() };
    let at_start = vec![facet(FacetKind::Mode, "Casual"), facet(FacetKind::Map, "de_dust2")];
    let later = vec![facet(FacetKind::Mode, "Wingman"), facet(FacetKind::Map, "de_vertigo")];
    for (name, told, filed) in [("start", None, &at_start), ("told", Some(&later), &later)] {
        let (root, paths) = scratch(&format!("facets-{name}"));
        let (sender, outcome) = std::sync::mpsc::channel();
        let build = |video, audio, markers| {
            let mut parts = parts(&paths, video, audio);
            parts.draft.facets.clone_from(&at_start);
            parts.facets = Arc::new(Mutex::new(at_start.clone()));
            parts.markers = markers;
            parts
        };
        let report = move |outcome| {
            // The test waits on the receiver; a send after it gave up has nobody to tell.
            let _gone = sender.send(outcome);
        };
        let (recording, feeds) = RecordingRun::start(1 << 16, 1 << 16, build, report).unwrap();
        let Feeds { mut video, audio } = feeds;
        for n in 0..60 {
            let at = Timestamp::from_hns(10_000_000 + n * FRAME);
            assert!(video.push(Stream::Video, at, n == 0, &[7; 64]));
        }
        if let Some(told) = told {
            recording.set_facets(told);
        }
        drop((video, audio));
        let outcome = outcome.recv().unwrap();
        recording.join();
        assert_eq!(&outcome.entry.unwrap().sidecar.facets, filed, "{name}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The writer parks without a timeout, so whatever ends a recording wakes it: a cut of the video feed
/// and then the end of the sound that was still to come, an overflow while the audio's producer
/// stays, and the last producer's end.
#[test]
fn a_parked_writer_is_woken_by_a_cut_an_overflow_and_the_last_producers_end() {
    for (name, reason) in [
        ("wake-cut", Some(Cut::CaptureLost.reason())),
        ("wake-overflow", Some(DISK_BEHIND.get())),
        ("wake-end", None),
    ] {
        let (root, paths) = scratch(name);
        let (sender, outcome) = std::sync::mpsc::channel();
        let (told, pictures_ended) = mpsc::channel();
        let build = |video, audio, markers| WriterParts {
            markers,
            pictures_ended: Box::new(move |at| told.send(at).unwrap()),
            ..parts(&paths, video, audio)
        };
        let report = move |outcome| {
            // The test waits on the receiver; a send after it gave up has nobody to tell.
            let _gone = sender.send(outcome);
        };
        let (recording, feeds) = RecordingRun::start(1 << 12, 1 << 12, build, report).unwrap();
        let Feeds { mut video, audio } = feeds;
        assert!(video.push(Stream::Video, Timestamp::from_hns(10_000_000), true, &[7; 64]));
        let audio = match name {
            "wake-cut" => {
                video.cut(Cut::CaptureLost);
                pictures_ended.recv().unwrap();
                drop(audio);
                None
            }
            "wake-overflow" => {
                let at = Timestamp::from_hns(10_000_000 + FRAME);
                assert!(!video.push(Stream::Video, at, false, &[7; 1 << 13]), "too large");
                Some(audio)
            }
            _ => {
                drop(audio);
                drop(video);
                None
            }
        };
        let outcome = outcome.recv().unwrap();
        recording.join();
        drop(audio);
        assert_eq!(outcome.cut_short.as_deref(), reason, "{name}");
        assert!(outcome.entry.is_ok(), "{name}: {outcome:?}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The events the control thread marked while the recording ran (a game's kill instead
/// of its auto clip, a bookmark) are the sidecar's markers, each at its offset from the file's
/// first frame and of its kind; one after the file's end marks nothing.
#[test]
fn a_recordings_sidecar_carries_the_events_marked_while_it_ran() {
    let (root, paths) = scratch("markers");
    let (sender, outcome) = std::sync::mpsc::channel();
    let build = |video, audio, markers| WriterParts { markers, ..parts(&paths, video, audio) };
    let report = move |outcome| {
        // The test waits on the receiver; a send after it gave up has nobody to tell.
        let _gone = sender.send(outcome);
    };
    let (recording, feeds) = RecordingRun::start(1 << 16, 1 << 16, build, report).unwrap();
    let Feeds { mut video, audio } = feeds;
    let first = Timestamp::from_hns(10_000_000);
    for n in 0..60 {
        assert!(video.push(Stream::Video, first + TimeSpan::from_hns(n * FRAME), n == 0, &[7; 64]));
    }
    let event = |kind, millis| {
        let at = first + TimeSpan::from_millis(millis);
        Event::new(kind, at, bsp_model::event::EventSource::GameApi)
    };
    recording.mark(event(crate::test_kinds::declared("cs2", "kill"), 500));
    recording.mark(event(&bsp_model::event::BOOKMARK, 750));
    recording.label(first + TimeSpan::from_millis(750), "Ward down".to_owned());
    recording.mark(event(crate::test_kinds::declared("cs2", "kill"), 5_000));
    drop((video, audio));
    let outcome = outcome.recv().unwrap();
    recording.join();
    let sidecar = outcome.entry.unwrap().sidecar;
    let marked: Vec<_> =
        sidecar.markers.iter().map(|m| (m.kind.as_str(), m.at.as_millis())).collect();
    assert_eq!(marked, [("kill", 500), ("bookmark", 750)]);
    assert_eq!(sidecar.markers[1].label.as_deref(), Some("Ward down"));
    // Asked for at 0 s of the engine's clock; the first picture came a second later.
    assert_eq!(sidecar.began, Some(sidecar.created + TimeSpan::from_secs(1)));
    std::fs::remove_dir_all(root).unwrap();
}

/// The course the control thread logged while the recording ran is the sidecar's, each
/// mark at its offset from the file's first frame; what stood before the first frame stands at
/// its start, and a change after the file's end is left out.
#[test]
fn a_recordings_sidecar_carries_the_rounds_and_matches_logged_while_it_ran() {
    let (root, paths) = scratch("course");
    let (sender, outcome) = std::sync::mpsc::channel();
    let build = |video, audio, markers| WriterParts { markers, ..parts(&paths, video, audio) };
    let report = move |outcome| {
        // The test waits on the receiver; a send after it gave up has nobody to tell.
        let _gone = sender.send(outcome);
    };
    let (recording, feeds) = RecordingRun::start(1 << 16, 1 << 16, build, report).unwrap();
    let Feeds { mut video, audio } = feeds;
    let first = Timestamp::from_hns(10_000_000);
    for n in 0..60 {
        assert!(video.push(Stream::Video, first + TimeSpan::from_hns(n * FRAME), n == 0, &[7; 64]));
    }
    let map = vec![Facet { kind: FacetKind::Map, value: "de_mirage".to_owned() }];
    recording.mark_match(&map, first - TimeSpan::from_secs(1));
    recording.mark_round(Playing, first - TimeSpan::from_millis(500));
    recording.mark_round(Over, first + TimeSpan::from_millis(600));
    recording.mark_round(Playing, first + TimeSpan::from_millis(5_000));
    drop((video, audio));
    let outcome = outcome.recv().unwrap();
    recording.join();
    let sidecar = outcome.entry.unwrap().sidecar;
    let round = |millis, state| RoundMark { at: TimeSpan::from_millis(millis), state };
    assert_eq!(sidecar.rounds, [round(0, Playing), round(600, Over)]);
    assert_eq!(sidecar.matches, [MatchMark { at: TimeSpan::ZERO, facets: map }]);
    std::fs::remove_dir_all(root).unwrap();
}

/// A recording whose clips folder cannot be made fails at its
/// start with the folder and the reason, and writes nothing into the fallback folder that clips
/// use, nor a state file.
#[test]
fn a_recording_whose_clips_folder_cannot_be_made_fails_at_its_start_and_names_the_folder() {
    let (root, base) = scratch("no-folder");
    // A file where the clips folder's drive would be: no folder can be made under it.
    let unplugged = root.join("unplugged");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&unplugged, b"not a folder").unwrap();
    let folder = unplugged.join("Clips");
    let paths = AppPaths::new(base.config_dir().to_owned(), base.local_dir().to_owned(), folder);
    let (mut video, video_out) = feed(1 << 16);
    let (audio, audio_out) = feed(1 << 16);
    assert!(video.push(Stream::Video, Timestamp::from_hns(10_000_000), true, &[7; 64]));

    let outcome = run(parts(&paths, video_out, vec![audio_out]));
    drop((video, audio));

    let error = outcome.entry.unwrap_err();
    assert!(error.starts_with("The recording did not start: the clips folder "), "{error}");
    assert!(error.contains(&paths.clips_dir().display().to_string()), "{error}");
    // A refactor once folded the literal's line continuation into its spaces.
    assert!(error.ends_with("Connect its drive or choose another folder."), "{error}");
    assert_eq!(outcome.cut_short, None, "it never ran, so it was not cut short");
    assert!(!paths.fallback_clips_dir().exists(), "a recording never goes to the fallback folder");
    assert_eq!(state::on_record(paths.local_dir()).unwrap(), [] as [std::path::PathBuf; 0]);
    std::fs::remove_dir_all(root).unwrap();
}

/// A recording of a session that records input writes its input track beside the file,
/// from the lead before its first frame to the video's end, appended fragment by fragment.
#[test]
fn a_recordings_input_track_covers_its_lead_and_its_video_and_nothing_else() {
    use bsp_input::file::LEAD_MS;
    use bsp_input::synthetic;

    use crate::clips::input::tests::{log, logged, read_beside};

    let (root, paths) = scratch("input");
    let (mut writer, reader) = log();
    synthetic::feed(&mut writer, 0, 16_000, 5);
    let (mut video, video_out) = feed(1 << 18);
    let (audio, audio_out) = feed(1 << 16);
    // Six seconds of video from 8 s after the log began, a keyframe every second.
    let first = synthetic::at(8_000);
    for n in 0..360 {
        let at = first + TimeSpan::from_hns(n * FRAME);
        assert!(video.push(Stream::Video, at, n % 60 == 0, &[7; 64]));
    }
    drop((video, audio));
    let mut parts = parts(&paths, video_out, vec![audio_out]);
    parts.input = Some(reader.clone());
    let entry = run(parts).entry.unwrap();

    let (header, track) = read_beside(&entry.video_path);
    assert_eq!((header.lead_ms, header.keys_recorded), (LEAD_MS, true));
    let zero = synthetic::at(3_000);
    let whole = logged(&reader, zero, zero, first + entry.sidecar.duration);
    assert!(whole.mouse.len() > 8_000 && whole.keys.len() > 20, "the feed moved and pressed");
    assert_eq!((&track.mouse, &track.keys), (&whole.mouse, &whole.keys));
    assert_eq!((track.buttons, &track.held), (whole.buttons, &whole.held));
    assert_eq!(track.mouse_state(u32::MAX), whole.mouse_state(u32::MAX), "the sums at the end");
    let after = logged(&reader, zero, synthetic::at(14_100), synthetic::at(15_000));
    assert!(!after.mouse.is_empty(), "the log went on after the recording's end");
    std::fs::remove_dir_all(root).unwrap();
}

/// A recording whose session records no input, or whose input log began after its first frame,
/// has no input track.
#[test]
fn a_recording_without_input_has_no_input_track() {
    use bsp_store::library::input::input_path;

    use crate::clips::input::tests::log;

    for late_log in [false, true] {
        let (root, paths) = scratch(if late_log { "input-late" } else { "input-none" });
        let (mut video, video_out) = feed(1 << 16);
        let (audio, audio_out) = feed(1 << 16);
        for n in 0..60 {
            // A second before the log of `log` began.
            let at = bsp_input::synthetic::ORIGIN - TimeSpan::from_secs(1);
            assert!(video.push(
                Stream::Video,
                at + TimeSpan::from_hns(n * FRAME),
                n == 0,
                &[7; 64]
            ));
        }
        drop((video, audio));
        let mut parts = parts(&paths, video_out, vec![audio_out]);
        parts.input = late_log.then(|| log().1);
        let entry = run(parts).entry.unwrap();
        assert!(!input_path(&entry.video_path).exists(), "late log: {late_log}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The writer is woken once a fragment, so a second of video and its sound wait when it comes:
/// it takes them by time, and the fragment the keyframe closes holds its sound and hides the
/// priming. What a crash then leaves on the drive is that fragment, whole.
#[test]
fn a_fragment_holds_its_sound_and_is_whole_on_the_drive_once_the_next_keyframe_came() {
    let (root, paths) = scratch("fragment");
    let (mut video, video_out) = feed(1 << 16);
    let (mut audio, audio_out) = feed(1 << 16);
    let at = |hns: i64| Timestamp::from_hns(10_000_000 + hns);
    let game = Stream::Audio(AudioTrackKind::Game);
    // A second of video and the keyframe of the next one; the sound is two packets behind.
    for n in 0..=60 {
        assert!(video.push(Stream::Video, at(n * FRAME), n % 60 == 0, &[7; 64]));
    }
    for n in 0..45 {
        assert!(audio.push(game, at(n * AAC), false, &[9; 32]));
    }
    let mut parts = parts(&paths, video_out, vec![audio_out]);
    let mut bytes = Vec::new();
    let mut open = wait_for_keyframe(&mut parts, &mut bytes).unwrap().unwrap();
    assert_eq!(
        round(&mut open, &mut parts, &mut bytes),
        ControlFlow::Continue(()),
        "the recording goes on"
    );

    // The process dies here: the file as it lies there, read by somebody else.
    let crashed = root.join("crashed.mp4");
    std::fs::copy(&open.path, &crashed).unwrap();
    let file = Mp4File::open(&crashed).unwrap();
    let samples = |file: &Mp4File, track| file.samples(track).len();
    let (pictures, sound) = (file.video_track().unwrap(), file.audio_tracks().next().unwrap());
    assert_eq!((samples(&file, pictures), samples(&file, sound)), (60, 45));
    let priming = audio_spec(AudioTrackKind::Game).as_audio().unwrap().priming;
    let hidden = file.track(sound).unwrap().presented_range().0;
    assert_eq!(hidden, i64::from(priming), "the sound begins after its priming");

    // It goes on instead, and stops far from the next wake: the rest is in the file too.
    for n in 61..70 {
        assert!(video.push(Stream::Video, at(n * FRAME), false, &[7; 64]));
    }
    for n in 45..52 {
        assert!(audio.push(game, at(n * AAC), false, &[9; 32]));
    }
    drop(video);
    drop(audio);
    assert_eq!(
        round(&mut open, &mut parts, &mut bytes),
        ControlFlow::Break(None),
        "it ends, and not early"
    );
    let entry = finish(open, &parts).unwrap();
    let file = Mp4File::open(&entry.video_path).unwrap();
    assert_eq!((samples(&file, pictures), samples(&file, sound)), (70, 52));
    std::fs::remove_dir_all(root).unwrap();
}

/// The audio thread hands on one track after the other, so a track's later packets come before
/// another's earlier ones: the game's sound is past the keyframe at 1 s when the microphone's of
/// before it comes. The fragment that keyframe closes holds both, and so does a file whose pictures
/// end while a track still owes sound of before the last one (regression: a new format cut the sound
/// that was in its encoder, up to 43 ms).
#[test]
fn a_fragment_and_a_cut_hold_every_tracks_sound_whatever_order_it_came_in() {
    let (root, paths) = scratch("two-tracks");
    let (mut video, video_out) = feed(1 << 16);
    let (mut game, game_out) = feed(1 << 16);
    let (mut mic, mic_out) = feed(1 << 16);
    let at = |hns: i64| Timestamp::from_hns(10_000_000 + hns);
    for n in 0..=60 {
        assert!(video.push(Stream::Video, at(n * FRAME), n % 60 == 0, &[7; 64]));
    }
    for n in 0..60 {
        assert!(game.push(Stream::Audio(AudioTrackKind::Game), at(n * AAC), false, &[9; 32]));
    }
    // Behind the keyframe at 60 * FRAME comes the packet at 47 * AAC.
    for n in 0..47 {
        assert!(mic.push(Stream::Audio(AudioTrackKind::Microphone), at(n * AAC), false, &[5; 32]));
    }
    let mut parts = parts(&paths, video_out, vec![game_out, mic_out]);
    parts.specs.publish_audio(audio_spec(AudioTrackKind::Microphone), |_, _| {});
    let mut bytes = Vec::new();
    let mut open = wait_for_keyframe(&mut parts, &mut bytes).unwrap().unwrap();
    assert_eq!(round(&mut open, &mut parts, &mut bytes), ControlFlow::Continue(()));

    let crashed = root.join("crashed.mp4");
    std::fs::copy(&open.path, &crashed).unwrap();
    let samples = |path: &std::path::Path| {
        let file = Mp4File::open(path).unwrap();
        let priming = |kind| i64::from(audio_spec(kind).as_audio().unwrap().priming);
        let tracks: Vec<_> = file.audio_tracks().collect();
        for (track, kind) in tracks.iter().zip([AudioTrackKind::Game, AudioTrackKind::Microphone]) {
            let hidden = file.track(*track).unwrap().presented_range().0;
            assert_eq!(hidden, priming(kind), "{kind:?} begins after its priming");
        }
        let sound: Vec<_> = tracks.iter().map(|track| file.samples(*track).len()).collect();
        (file.samples(file.video_track().unwrap()).len(), sound)
    };
    assert_eq!(samples(&crashed), (60, vec![47, 47]), "the first fragment");

    // Eleven more frames, then the video is cut; the game's sound runs past them again, and what
    // of it was written before the cut stays.
    for n in 61..72 {
        assert!(video.push(Stream::Video, at(n * FRAME), false, &[7; 64]));
    }
    for n in 60..70 {
        assert!(game.push(Stream::Audio(AudioTrackKind::Game), at(n * AAC), false, &[9; 32]));
    }
    for n in 47..54 {
        assert!(mic.push(Stream::Audio(AudioTrackKind::Microphone), at(n * AAC), false, &[5; 32]));
    }
    video.cut(Cut::FormatChanged);
    // The microphone's encoder still holds sound of before the last frame: the file waits for it,
    // and says once where the pictures ended.
    let (told, ended_at) = mpsc::channel();
    parts.pictures_ended = Box::new(move |at| told.send(at).unwrap());
    for _ in 0..2 {
        assert_eq!(round(&mut open, &mut parts, &mut bytes), ControlFlow::Continue(()));
    }
    assert_eq!(ended_at.try_iter().collect::<Vec<_>>(), [at(71 * FRAME)]);
    for n in 54..57 {
        assert!(mic.push(Stream::Audio(AudioTrackKind::Microphone), at(n * AAC), false, &[5; 32]));
    }
    let ended = round(&mut open, &mut parts, &mut bytes);
    assert_eq!(ended, ControlFlow::Break(Some(Cut::FormatChanged.reason().to_owned())));
    let entry = finish(open, &parts).unwrap();
    // The last frame is at 71 * FRAME, behind the packet at 55 * AAC.
    assert_eq!(samples(&entry.video_path), (72, vec![60, 56]));
    std::fs::remove_dir_all(root).unwrap();
}
