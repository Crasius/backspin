//! The end-to-end checks of what changes while the replay buffer runs, a child of the engine's e2e
//! module for its helpers and its scope (`super`, module doc, Only the test's own processes):
//!
//! - **A settings change** (`control::live::changes`): the game's own bitrate changes, and one clip
//!   over the change holds the frames before and after it, from an encoder that was opened once and
//!   took the rate control in its session.
//! - **New rules of the game** (`control::games`, New rules): another detector reads the screen, and
//!   a clip and a recording over that moment hold every frame, from the one encoder.
//!
//! They need a display, a GPU and NVENC, so the default test run skips them; run them when no game
//! runs, each alone in its process (the seam's counts are process-wide):
//! `cargo test -p bsp-engine --lib e2e_a_new_bitrate -- --ignored --nocapture --test-threads 1`,
//! and the same with `e2e_new_rules`.
//!
//! The bytes do not show the change here: the pattern is a simple picture that takes about
//! 0.5 Mbit/s at 20 Mbit/s and at 5 Mbit/s alike, and 5 Mbit/s is the
//! lowest bitrate the settings take. That the bytes follow a rate control NVENC took is
//! `bsp-encode`'s check on a picture that needs them
//! (`a_new_rate_control_goes_into_the_running_session`); this one prints both rates.

use bsp_model::settings::GameField;

use super::*;

/// The seconds of packets before the change, and after it before the clip.
const EACH_SIDE: u32 = 5;
/// Left out on either side of the change when the clip's bytes are measured: the frames in flight
/// when the settings arrived and the rate control settling on its new target.
const MARGIN: TimeSpan = TimeSpan::from_secs(1);

/// The video bits per second `path` holds between `from` and `to` of its presentation.
#[expect(clippy::cast_precision_loss, reason = "a byte count printed as a rate")]
fn video_bps(path: &Path, from: TimeSpan, to: TimeSpan) -> f64 {
    let file = Mp4File::open(path).unwrap();
    let video = file.video_track().unwrap();
    let track = file.track(video).unwrap();
    let samples = file.samples(video).iter().filter(|sample| {
        let at = track.presentation_time(sample.pts);
        at >= from && at < to
    });
    let bytes: u64 = samples.map(|sample| u64::from(sample.size)).sum();
    bytes as f64 * 8.0 / (to - from).as_secs_f64()
}

/// A new bitrate of the game goes into the running session (rule `pipeline`; `frame::encode`, A
/// new rate control): the replay buffer stays on, the encoder is not opened again and takes the
/// rate control in its session, and a clip over the change decodes with every frame of both
/// sides, its sidecar naming the bitrate it measured.
#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_a_new_bitrate_goes_into_the_running_session_and_a_clip_spans_the_change() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-live");
    let paths = root.paths();
    let Children { window, load, gpu, placement } = start_children_and_place();
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let scope = own_scope(&window);
    let clock = Arc::new(SharedClock::default());
    let mut engine = Engine::start_scoped(paths.clone(), clock, sink, scope).unwrap();
    let mut settings = settings();
    engine.apply_settings(&settings);
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    let changed = seam::await_packets(frames(EACH_SIDE));
    let (opens, rates) = (seam::encoder_opens(), seam::rates_taken());

    // The game's own bitrate, as the settings page stores it: the lowest the settings take.
    let low = Bitrate::from_mbps(5);
    let mut own = settings.clone();
    own.recording.rate_control = RateControl::Bitrate(low);
    settings.per_game.set(&GameId::new(GAME), GameField::RateControl, &own);
    let encoded = engine.status().stats.frames_encoded;
    engine.apply_settings(&settings);
    seam::await_until(|| seam::rates_taken() > rates);
    let mut buffering = true;
    await_status(&engine, &events, &mut seen, |status| {
        buffering &= matches!(status.state, RecorderState::Buffering { .. });
        status.stats.frames_encoded >= encoded + frames(EACH_SIDE)
    });

    // One clip from 4 s before the change to now.
    let at = seam::await_packets(frames(1));
    let after_change = at.since(changed);
    let length = after_change + TimeSpan::from_secs(i64::from(EACH_SIDE)) - MARGIN;
    engine.command(PipelineCommand::SaveClip { length: Some(length), at });
    let status = await_status(&engine, &events, &mut seen, |s| s.stats.clips_saved >= 1);
    let (opens_after, rates_after) = (seam::encoder_opens(), seam::rates_taken());
    print_placement_at_the_end(placement.as_ref());
    Box::new(engine).shutdown();
    let load_exit = load.map(ChildProcess::close);
    let gpu_exit = close_gpu_load(gpu);
    assert!(window.close().success(), "the pattern window process");
    assert!(load_exit.is_none_or(|exit| exit.success()), "the CPU load process: {load_exit:?}");
    assert!(gpu_exit.is_none_or(|exit| exit.success()), "the GPU load process: {gpu_exit:?}");
    println!("status {status:#?}");

    let failures: Vec<&PipelineEvent> =
        seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
    assert!(failures.is_empty(), "{failures:?}");
    assert!(buffering, "the replay buffer stayed on over the change");
    assert!(opens >= 1, "an encoder ran before the change");
    assert_eq!(opens_after, opens, "the encoder was not opened again");
    assert_eq!(rates_after, rates + 1, "the running encoder took the rate control");

    let clip = saved(&seen, ClipKind::Manual);
    let back = read_back(&clip);
    describe("clip over the change", &back);
    check_frames("clip over the change", &back);
    // The window of the clip: `length`, from the keyframe at or before its start (GOPs of 1 s),
    // up to the last packet the ring held when the command was sent.
    let window_ok = back.video >= length - frame().mul(3)
        && back.video <= length + TimeSpan::from_secs(1) + frame();
    assert!(window_ok, "the clip window: {} for {length}", back.video);

    // The change lies as far before the clip's end as the clip was saved after it.
    let change = back.video - after_change;
    let before = video_bps(&clip, TimeSpan::ZERO, change - MARGIN);
    let after = video_bps(&clip, change + MARGIN, back.video);
    println!(
        "video before the change {:.0} kbit/s, after it {:.0} kbit/s (set: {low})",
        before / 1e3,
        after / 1e3
    );

    let sidecar = sidecar_of(&paths, &clip);
    assert_eq!(sidecar.game, GameId::new(GAME));
    assert_eq!(sidecar.video.codec, super::codec());
    // The clip starts before the change, so its sidecar names what the file measures.
    let named = sidecar.video.bitrate;
    assert!(named != low && named != Bitrate::from_mbps(20), "a measured bitrate: {named}");
}

/// Another version of the game whose HUD the pattern game reads, as a package that was replaced
/// brings it.
fn bring_new_rules() {
    let game = bsp_games::crates::whole(&GameId::new(HUD_GAME)).expect("a shipped game");
    let json = game.to_json().unwrap().replace(game.name, "Its newer version");
    let folder = bsp_games::crates::folder(HUD_GAME);
    let addon = HUD_GAME;
    let newer =
        bsp_games::Package { json: &json, addon, folder: &folder, is_ours: true, is_on: true };
    let problems = bsp_games::load(&[newer], Some(&crate::reads_its_screen));
    assert!(problems.is_empty(), "{problems:?}");
}

/// The game's package brings new rules while its replay buffer and a recording run
/// (`detect::renew`): a detector with them takes the place of the one before, the encoder is not
/// opened again, and the clip and the recording over that moment decode with every frame.
#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_new_rules_take_over_while_the_buffer_and_a_recording_go_on() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-rules");
    let window = start_children_and_place().window;
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let (clock, scope) = (Arc::new(SharedClock::default()), own_scope(&window));
    let mut engine = Engine::start_scoped(root.paths(), clock, sink, scope).unwrap();
    engine.apply_settings(&settings());
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    let at = seam::await_packets(frames(EACH_SIDE));
    engine.command(PipelineCommand::ToggleRecording { at });
    seam::await_recorded(frames(EACH_SIDE));
    let (opens, rules) = (seam::encoder_opens(), seam::rules_taken());

    bring_new_rules();
    let changed = seam::last_pts();
    engine.apply_settings(&settings());
    seam::await_until(|| seam::rules_taken() > rules);
    let at = seam::await_recorded(frames(EACH_SIDE));
    let length = at.since(changed) + TimeSpan::from_secs(3);
    engine.command(PipelineCommand::SaveClip { length: Some(length), at });
    engine.command(PipelineCommand::ToggleRecording { at });
    let status = await_status(&engine, &events, &mut seen, |s| s.stats.clips_saved >= 2);
    let after = (seam::encoder_opens(), seam::rules_taken());
    Box::new(engine).shutdown();
    assert!(window.close().success(), "the pattern window process");
    println!("status {status:#?}");

    let is_failure = |event: &&PipelineEvent| matches!(event, PipelineEvent::CommandFailed { .. });
    assert_eq!(seen.iter().find(is_failure), None);
    assert_eq!(after, (opens, rules + 1), "one encoder, and the new rules once");
    for (name, kind, least) in [
        ("clip over the change", ClipKind::Manual, length),
        ("recording over the change", ClipKind::Recording, at.since(changed)),
    ] {
        let back = read_back(&saved(&seen, kind));
        describe(name, &back);
        check_frames(name, &back);
        assert!(back.video >= least - frame().mul(3), "{name}: {} for {least}", back.video);
    }
    let (dropped, doubled) = (status.stats.frames_dropped, status.stats.frames_duplicated);
    println!("over the change: {dropped} frames dropped, {doubled} duplicated");
}
