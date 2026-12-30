//! The effects on the control thread: a run's session effects on its pipeline ([`Live`]) and the
//! recordings ([`RecordingRun`]), the begin and end of runs, and the capture's hand-over from run
//! to run.
//!
//! - **Whose stages.** Only the holder's run runs its stages (`super::run::front`); every other
//!   run's replay buffer is parked (`super::live`, Park). A session effect that starts the
//!   pipeline of another run starts nothing: that run's buffer starts when it takes the capture.
//!   A recording is always the holder's: the toggles act on the holder, and a recording pins it.
//! - **Holder** ([`follow_front`]). After every change of the runs and on every wake while two or
//!   more run, the holder rule names the run that holds the capture. A run that loses it parks
//!   its stages ([`park`]): its ring, specs, session, policy, events and pending auto clips stay,
//!   and a pending clip is cut from the parked ring when it falls due. The run that takes it
//!   resumes its parked buffer ([`take_capture`]; `super::live`, Resume), or starts one when it
//!   has none and its session buffers or records. Park first, then resume: one set of stages
//!   runs at any moment. A failed resume keeps the buffer parked and is tried again on every
//!   wake by its schedule ([`follow_device`]; `super::live`, A failed resume).
//! - **Retarget** (`Effect::Retarget`: the game's window, process or monitor changed). The
//!   holder's stages park and resume on the new target, so its ring stays; a running recording
//!   splits around it (`super::session`); when the resume's first try fails, the new file starts
//!   anyway and its feeds wait for the resume (`super::live`, A recording waits). Another run
//!   only takes the new sighting, which its next resume captures.
//! - **Release** ([`release_parked`]). A run's buffer parked for its own buffer length holds
//!   nothing a later clip window can reach: its pending auto clips are cut with what it holds and
//!   its buffer is dropped (its blocks freed; in SSD mode its ring file closed and deleted). The
//!   run's next hold of the capture starts a buffer anew. A restart-class settings change on a
//!   parked run ends its buffer the same way (`super::settings`, A change: the restart's
//!   `StopPipeline`, its pending clips first); its start waits for the capture.
//! - **Begin and end of a run** ([`begin_run`], [`end_run`]). A run begins on its game's settings
//!   (`settings`, Effective settings) and its session sees the game: buffering with its own
//!   `buffer_with_game`, else idle. A run that begins beside [`MAX_RUNS`] runs first ends the
//!   run that held the capture least recently, never the holder, whose game then waits
//!   (`super::front`, Room; `Control::waiting`). A run ends when
//!   its game's last window went or the catalog no longer records it: its session sees the game
//!   gone, so a running recording finishes and the pipeline stops, and its facets end.
//! - **A failed pipeline start** is reported, stops what started and leaves the game idle
//!   (`Input::PipelineFailed`); the effects after it are dropped.
//! - **A failed recording start** is reported and ends the recording at once
//!   (`Input::RecordingEnded`).
//! - **A recording's end.** Its writer reports through the control channel with the recording's
//!   number. A report of the running recording means the writer ended on its own (a feed
//!   overflowed or a write failed): the holder's session leaves the recording and the threads
//!   drop what is left of the feeds. A report of a stopped one only joins its thread. Either way
//!   the file is announced (`ClipSaved`), and why it ended early, or why there is none, is
//!   reported. A stopped one ends at once, whatever its game's add-on has still to answer
//!   (`super::late`, A recording ends at its stop).
//! - **Pending auto clips first.** An input runs on a copy of the run's session. When the step
//!   ends what the run's pending clips wait for (`Session::ends_pending_clips`), they are cut
//!   (`clips::flush_policy`) while the session is still the one they were made in, then the step
//!   is taken and its effects run. So `clips` decides save or skip by the buffering state the
//!   clips were made in, the one rule it uses for every clip, and the pipeline still holds their
//!   ring. A clip cut there outlives the pipeline: its snapshot shares the ring's blocks
//!   (`bsp_ring::Snapshot`), and the disk thread finishes every queued job (`crate::clips::disk`).
//!   Why: the flush once ran inside `StopPipeline`, after the step had cleared the game, so every
//!   pending clip of a game that went away was skipped as if the buffer were off.
//! - **Facets.** A run's end ends what its game's sources state (`crate::clips::facets`,
//!   Stretches): a push tracker hears nothing of a game that closed, so it would state its last
//!   match for the game's next run. A recording starts with the facets that hold at its start and
//!   shares a slot the control thread writes each later stretch into
//!   (`RecordingRun::set_facets`).

use std::sync::{Arc, Mutex};

use bsp_capture::GameSighting;
use bsp_i18n::{Text, t};
use bsp_model::clip::{AudioTrackKind, ClipKind};
use bsp_model::game::GameId;
use bsp_model::settings::{BufferStorage, HotkeyAction};
use bsp_model::time::{Clock, Timestamp};
use bsp_model::units::ByteSize;

use crate::clips::sidecar::Draft;
use crate::config;
use crate::detect::Hud;
use crate::platform;
use crate::recording::RecordingRun;
use crate::recording::writer::{RecordingOutcome, WriterParts};

use super::live::{Live, LiveStart, detector, feeds, stages};
use super::run::Run;
use super::run::front::MAX_RUNS;
use super::session::{Effect, Input};
use super::{Control, ControlMessage, addons, clips, cuts, games, late, report, ticks};

const RECORDING: Text = HotkeyAction::ToggleRecording.text();
const BUFFER: Text = HotkeyAction::ToggleReplayBuffer.text();

/// Feeds `input` to the session of the run at `at` and carries out its effects, the pending auto
/// clips first (module doc); `what` names a failure.
pub(super) fn apply_input(
    control: &mut Control,
    at: usize,
    input: Input,
    what: &'static str,
) -> Result<(), String> {
    // Only a game that is seen reads it: its own setting (module doc, Begin and end of a run).
    let buffer_with_game = match (&input, control.sent.as_ref()) {
        (Input::GameSeen { game, .. }, Some(sent)) => sent.recording_for(game).buffer_with_game,
        _ => false,
    };
    let mut next = control.runs[at].session.clone();
    let now = control.clock.now();
    let effects = next.apply(input, buffer_with_game, now).map_err(str::to_owned)?;
    if control.runs[at].session.ends_pending_clips(&next, &effects) {
        clips::flush_policy(control, at);
    }
    let run = &mut control.runs[at];
    if let Some(gone) = run.session.game().filter(|game| next.game() != Some(*game)) {
        control.facets.end(gone, now);
        control.known.ended(now, gone);
    }
    run.session = next;
    carry_out(control, at, effects, what);
    addons::follow_lease(control);
    Ok(())
}

/// Begins the run of `sighting`, a game without a run, seen at `now` (module doc, Begin and end
/// of a run); its place among the runs, `None` before the first settings.
pub(super) fn begin_run(
    control: &mut Control,
    sighting: GameSighting,
    now: Timestamp,
) -> Option<usize> {
    control.sent.as_ref()?;
    control.waiting.retain(|waiting| waiting.game != sighting.game);
    if control.runs.len() >= MAX_RUNS {
        let games: Vec<&GameId> = control.runs.iter().map(Run::game).collect();
        let ended = control.front.evicted(&games).cloned();
        if let Some(at) = ended.and_then(|game| control.run_of(&game)) {
            tracing::info!(
                "{} starts beside {MAX_RUNS} running games: the run of {} ends, it held the \
                 capture least recently",
                sighting.game.as_str(),
                control.runs[at].game().as_str()
            );
            let still_running = control.runs[at].sighting.clone();
            end_run(control, at);
            control.waiting.push(still_running);
        }
    }
    games::remember(control, &sighting);
    let game = sighting.game.clone();
    let told = addons::began(control, &sighting, now);
    let run = Run::new(sighting, control.sent.as_ref()?, (told, now));
    control.runs.push(run);
    let at = control.runs.len() - 1;
    clips::name_game(control, at);
    if let Err(reason) =
        apply_input(control, at, Input::GameSeen { game, restart: false }, BUFFER.get())
    {
        control.fail(BUFFER.get(), reason);
    }
    Some(at)
}

/// Ends the run at `at` (module doc, Begin and end of a run); the holder rule then names the
/// next holder ([`follow_front`]).
pub(super) fn end_run(control: &mut Control, at: usize) {
    if let Err(reason) = apply_input(control, at, Input::GameGone, BUFFER.get()) {
        tracing::error!("the session did not end: {reason}");
    }
    let run = control.runs.remove(at);
    control.front.forget(run.game());
    addons::closed(control, run.told);
}

/// Ends every run: the engine stops.
pub(super) fn end_runs(control: &mut Control) {
    while !control.runs.is_empty() {
        end_run(control, control.runs.len() - 1);
    }
}

/// Hands the capture to the run the holder rule names at `now` (module doc, Holder); `true` when
/// it moved.
pub(super) fn follow_front(control: &mut Control, now: Timestamp) -> bool {
    let seats: Vec<_> = control.runs.iter().map(Run::seat).collect();
    let next = control.front.choose(&seats, now);
    let previous = control.front.holder().cloned();
    if next == previous {
        return false;
    }
    let name = |game: Option<&GameId>| game.map_or("no game", GameId::as_str).to_owned();
    tracing::info!("the capture moves from {} to {}", name(previous.as_ref()), name(next.as_ref()));
    #[cfg(test)]
    let began = control.clock.now();
    if let Some(at) = previous.and_then(|game| control.run_of(&game)) {
        park(control, at, now);
    }
    control.front.hand_to(next);
    if let Some(at) = control.holder() {
        take_capture(control, at, now);
    }
    #[cfg(test)]
    super::live::probe::switched(began, control.clock.now().since(began));
    true
}

/// The run at `at` lost the capture at `now` (module doc, Holder): its stages park, its buffer
/// stays.
fn park(control: &mut Control, at: usize, now: Timestamp) {
    let run = &mut control.runs[at];
    let Some(live) = run.live.as_mut() else { return };
    live.park(&control.counters, now);
    // Its threads are through with everything a clip waited for.
    cuts::follow(control);
    let run = &control.runs[at];
    control.shared.devices.set_active(None);
    #[cfg(test)]
    if let (Some(stages), Some(live)) = (control.scope.stages(), run.live.as_ref()) {
        stages.parked(live.ring());
    }
    tracing::info!("the stages of {} are parked; its replay buffer stays", run.game().as_str());
}

/// The run at `at` took the capture at `now` (module doc, Holder): its parked buffer resumes, or
/// its buffer starts when its session buffers or records.
fn take_capture(control: &mut Control, at: usize, now: Timestamp) {
    make_way(control, at);
    if let Some(live) = control.runs[at].live.as_mut() {
        live.want_resume(now);
        follow_device(control);
    } else if control.runs[at].session.pipeline_runs() {
        carry_out(control, at, vec![Effect::StartPipeline], BUFFER.get());
    }
}

/// The parked rings leave room for the one of the run at `at` before it needs its first block, the
/// one parked longest first (`crate::ring::spill`, A drive that falls behind). One in memory needs
/// none of theirs.
fn make_way(control: &Control, at: usize) {
    let taker = &control.runs[at];
    let on_ssd = taker.settings.recording.buffer_storage == BufferStorage::Ssd;
    let owned = match &taker.live {
        Some(live) => live.ring().owned(),
        None => on_ssd.then_some(ByteSize::ZERO),
    };
    let Some(owned) = owned else { return };
    let parked = |(other, run): (usize, &Run)| {
        let live = run.live.as_ref().filter(|_| other != at)?;
        Some((live.parked_since()?, Arc::clone(live.ring())))
    };
    let mut parked: Vec<_> = control.runs.iter().enumerate().filter_map(parked).collect();
    parked.sort_unstable_by_key(|(since, _)| *since);
    for (_, ring) in parked {
        ring.make_way(owned);
    }
}

/// Drops the buffer of every run other than the holder that has been parked for its buffer
/// length at `now`, its pending auto clips cut first (module doc, Release).
pub(super) fn release_parked(control: &mut Control, now: Timestamp) {
    for at in 0..control.runs.len() {
        let run = &control.runs[at];
        // A ring that holds a match is released after that span (`live::changes`, The hold).
        let held = run.live.as_ref().and_then(Live::held);
        let span = held.unwrap_or(run.settings.recording.replay_buffer);
        let parked = run.live.as_ref().and_then(Live::parked_since);
        if control.holder() == Some(at) || parked.is_none_or(|since| now.since(since) < span) {
            continue;
        }
        tracing::info!(
            "the replay buffer of {} is released: parked for its length of {span}",
            run.game().as_str()
        );
        clips::flush_policy(control, at);
        stop_pipeline(control, at);
    }
}

fn carry_out(control: &mut Control, at: usize, effects: Vec<Effect>, what: &'static str) {
    let holds = control.holder() == Some(at);
    for effect in effects {
        match effect {
            // Another run's next resume captures its new sighting (module doc, Retarget).
            Effect::Retarget => {
                if holds {
                    let now = control.clock.now();
                    park(control, at, now);
                    take_capture(control, at, now);
                }
            }
            // Another run's pipeline starts when it takes the capture (module doc).
            Effect::StartPipeline if !holds => {}
            Effect::StartPipeline => {
                if let Err(reason) = start_pipeline(control, at) {
                    control.fail(what, reason);
                    let _ran = end_with_stages(control);
                    stop_pipeline(control, at);
                    // A failed start always lands in idle and asks for nothing more.
                    let now = control.clock.now();
                    let _no_effects =
                        control.runs[at].session.apply(Input::PipelineFailed, false, now);
                    return;
                }
            }
            Effect::StopPipeline => stop_pipeline(control, at),
            Effect::StartRecording => {
                if let Err(reason) = start_recording(control, at) {
                    control.fail(RECORDING.get(), reason);
                    // The recording never ran: leave it as if it had ended on its own.
                    if let Err(reason) =
                        apply_input(control, at, Input::RecordingEnded, RECORDING.get())
                    {
                        tracing::error!("the recording state did not reset: {reason}");
                    }
                    return;
                }
            }
            Effect::StopRecording if holds => stop_recording(control),
            Effect::EndRecording if holds => {
                let _ran = end_with_stages(control);
            }
            Effect::StopRecording | Effect::EndRecording => {}
        }
    }
}

/// The start of the run at `at`'s pipeline, from its settings and sighting.
fn live_start<'a>(control: &'a Control, run: &'a Run) -> LiveStart<'a> {
    let settings = &run.settings;
    let sighting = &run.sighting;
    LiveStart {
        settings,
        sighting,
        game: control.catalog.by_id(&sighting.game),
        hud: control
            .scope
            .integration(&sighting.game)
            .map(|hud| Hud::chosen(hud, &settings.integrations)),
        clock: &control.clock,
        counters: &control.counters,
        devices: &control.shared.devices,
        events: &control.sender,
        paths: &control.paths,
        ssd_block: control.scope.ssd_block(),
    }
}

fn start_pipeline(control: &mut Control, at: usize) -> Result<(), String> {
    let began = control.clock.now();
    let (live, failed) = open_live(control, at)?;
    let took = control.clock.now().since(began);
    #[cfg(test)]
    super::live::probe::begun(control.runs[at].game(), live.ring(), live.specs(), took);
    let game = control.runs[at].game().as_str();
    tracing::info!("the pipeline runs for {game} ({took})");
    for (track, reason) in failed {
        control.fail(BUFFER.get(), t!("session.audio", track = track.label(), reason));
    }
    control.shared.devices.set_active(Some(Arc::clone(live.encoder_health())));
    control.runs[at].live = Some(live);
    Ok(())
}

/// The run at `at`'s pipeline: the real stages, or a test's (`super::scope`, Test stages).
fn open_live(
    control: &Control,
    at: usize,
) -> Result<(Live, Vec<(AudioTrackKind, String)>), String> {
    let run = &control.runs[at];
    #[cfg(test)]
    if let Some(stages) = control.scope.stages() {
        let span = run.settings.recording.replay_buffer;
        let live = stages.start(run.game(), span, control.clock.now());
        live.set_detector(clips::detector_runs(control, at));
        return Ok((live, Vec::new()));
    }
    Live::start(live_start(control, run), report::hold_for(control, at))
}

/// Follows a device loss of the holder's stages (`control::live`, Device loss), or the resume
/// its parked buffer waits for (`control::live`, Resume), on every wake.
pub(super) fn follow_device(control: &mut Control) {
    let Some(at) = control.holder() else { return };
    let Some(mut live) = control.runs[at].live.take() else { return };
    let parked = live.parked_since().is_some();
    let began = control.clock.now();
    if live.follow_device(live_start(control, &control.runs[at])) {
        control.shared.devices.set_active(Some(Arc::clone(live.encoder_health())));
        if parked {
            let took = control.clock.now().since(began);
            let game = control.runs[at].game().as_str();
            tracing::info!("the stages of {game} run again on its replay buffer ({took})");
            #[cfg(test)]
            {
                if let Some(stages) = control.scope.stages() {
                    stages.resumed(live.ring(), live.began());
                }
                super::live::probe::begun(control.runs[at].game(), live.ring(), live.specs(), took);
            }
        }
    }
    control.runs[at].live = Some(live);
}

/// The game of the run at `at` has other rules now: what reads its screen follows
/// (`super::live::detector`), and nothing else of its pipeline.
pub(super) fn follow_rules(control: &mut Control, at: usize) {
    let Some(mut live) = control.runs[at].live.take() else { return };
    detector::follow(&mut live, live_start(control, &control.runs[at]));
    control.runs[at].live = Some(live);
}

/// Ends the run at `at`'s buffer: its stages, its ring and in SSD mode its file.
fn stop_pipeline(control: &mut Control, at: usize) {
    report::buffer_ended(control, at);
    if let Some(mut live) = control.runs[at].live.take() {
        stages::end(&mut live, &control.counters);
        cuts::follow(control);
        live.stop(&control.counters);
        if control.holder() == Some(at) {
            control.shared.devices.set_active(None);
        }
        tracing::info!("the pipeline of {} stopped", control.runs[at].game().as_str());
    }
}

fn start_recording(control: &mut Control, at: usize) -> Result<(), String> {
    let run = &control.runs[at];
    // A retarget's resume may still be tried: the feeds wait for it (`super::live`, A
    // recording waits).
    let running = run.live.as_ref().filter(|live| feeds::takes_recording(live));
    let (Some(live), Some(game)) = (running, run.session.game()) else {
        return Err(t!("session.not_running").to_owned());
    };
    let settings = &run.settings;
    let now = control.clock.now();
    let facets = control.facets.within(game, now, now);
    let known = control.known.now(game);
    let draft = Draft {
        facets: facets.clone(),
        title: control.addons.title(),
        ..control.draft(game, settings, ClipKind::Recording)
    };
    // The match the recording starts in opens its course.
    let opened = (!facets.is_empty()).then(|| facets.clone());
    let (facets, known) = (Arc::new(Mutex::new(facets)), Arc::new(Mutex::new(known)));
    let number = control.writes.next_recording();
    let specs = Arc::clone(live.specs());
    let library = Arc::clone(&control.library);
    let (writes, ended) = (control.writes.clone(), control.sender.clone());
    let input = control.input_for(&settings.recording).cloned();
    let build = |video, audio, markers| WriterParts {
        video,
        audio,
        specs,
        draft,
        library,
        utc_offset_minutes: platform::utc_offset_minutes(),
        markers,
        rate_changed: Arc::default(),
        facets,
        known,
        input,
        pictures_ended: Box::new(move |at| {
            // A closed channel is the engine's end, which ends the sound too.
            let _closed = ended.send(ControlMessage::PicturesEnded { run: number, at });
        }),
    };
    let report = move |outcome| writes.recorded(number, outcome);
    let video_bytes = config::video_feed_bytes(&settings.recording);
    let (recording, recording_feeds) =
        RecordingRun::start(video_bytes, config::AUDIO_FEED_BYTES, build, report)?;
    if let Some(live) = control.runs[at].live.as_mut() {
        feeds::start(live, recording_feeds);
    }
    tracing::info!("recording {number} started");
    if let Some(facets) = opened {
        recording.mark_match(&facets, now);
    }
    control.recording = Some((number, recording));
    control.late.recording_began = now;
    Ok(())
}

/// Stops the holder's recording; its pipeline's threads drop the feeds.
fn stop_recording(control: &mut Control) {
    if end_with_stages(control)
        && let Some(live) = control.holder().and_then(|at| control.runs[at].live.as_mut())
    {
        feeds::stop(live);
    }
}

/// The holder's recording, if one runs, ends once its feeds go, which the end of its stages does
/// when everything they took in is through (`super::live`, An end); whether one ran.
fn end_with_stages(control: &mut Control) -> bool {
    let Some((number, recording)) = control.recording.take() else { return false };
    late::ends(control, number, &recording);
    tracing::info!("recording {number} stopping");
    control.finishing.push((number, recording));
    true
}

/// Ends the recording of `game` at `now`, if one runs: the game is gone, and its run ends later
/// (`super::late`, The end of a game).
pub(super) fn end_recording(control: &mut Control, game: &GameId, now: Timestamp) {
    let Some(at) = control.run_of(game).filter(|at| control.runs[*at].session.recording()) else {
        return;
    };
    let input = Input::ToggleRecording { at: now };
    if let Err(reason) = apply_input(control, at, input, RECORDING.get()) {
        tracing::error!("the recording did not end: {reason}");
    }
    ticks::publish_status(control, now, false);
}

/// The pictures of recording `number` ended at `at`, before it did: so does its sound
/// (`crate::recording::writer`, End). A recording that was stopped since has told its tracks already.
pub(super) fn pictures_ended(control: &Control, number: u64, at: Timestamp) {
    let current = control.recording.as_ref().is_some_and(|(id, _)| *id == number);
    if let Some(live) = control.holder().and_then(|run| control.runs[run].live.as_ref())
        && current
    {
        feeds::end_sound(live, at);
    }
}

/// The writer of recording `number` reported (module doc).
pub(super) fn recording_ended(control: &mut Control, number: u64, outcome: RecordingOutcome) {
    let current = control.recording.as_ref().is_some_and(|(id, _)| *id == number);
    let recording = if current {
        control.recording.take()
    } else {
        let at = control.finishing.iter().position(|(id, _)| *id == number);
        at.map(|at| control.finishing.swap_remove(at))
    };
    if let Some((_, recording)) = recording {
        recording.join();
    }
    let RecordingOutcome { entry, cut_short } = outcome;
    match (entry, cut_short) {
        (Ok(entry), cut_short) => {
            clips::saved(control, &entry, ClipKind::Recording);
            if let Some(reason) = cut_short {
                control.fail(RECORDING.get(), t!("recording.stopped_early", reason));
            }
        }
        (Err(_), Some(reason)) => {
            control.fail(RECORDING.get(), t!("recording.stopped", reason));
        }
        (Err(reason), None) => control.fail(RECORDING.get(), reason),
    }
    if current && let Some(at) = control.holder() {
        if let Some(live) = control.runs[at].live.as_mut() {
            feeds::stop(live);
        }
        if let Err(reason) = apply_input(control, at, Input::RecordingEnded, RECORDING.get()) {
            tracing::error!("the recording state did not reset: {reason}");
        }
    }
    let now = control.clock.now();
    ticks::publish_status(control, now, false);
}
