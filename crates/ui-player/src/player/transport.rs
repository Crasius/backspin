//! Playing at a [`Rate`] (J, K, L): starting, changing and stopping it. The rates and what they do
//! are our budgets (crate doc, Rates).
//!
//! - **A change of rate** stops first (the due frame goes on screen, the queued frames become the
//!   step ring) and starts again from the position at the new rate, so every rate starts from one
//!   known state.
//! - **Normal play** runs on the sound when the clip has some, the device did not fail and the
//!   speed has sound, and starts a sound segment at the position at that speed; so does every
//!   return to it from another rate. Below half speed it runs on the injected clock, silent.
//! - **Faster forward** runs on the injected clock that many times as fast and the output plays
//!   nothing; each track keeps its volume and mute. The decode thread decodes as fast as the due
//!   queue takes frames (`decode::LEAD` ahead at most), sends a late frame only while the UI
//!   holds none, and jumps to the keyframe the clock passed when it has not reached it
//!   (`decode::video`, Catching up); the due queue drops what is late.
//! - **A change of speed** stops and starts again at the rate it plays at, like a change of
//!   rate: the sound starts a segment at the new speed, the wall clock runs at it.
//! - **Every play** tells the decode thread its start position before the command, so the
//!   thread never catches up with the position of the play before.
//! - **The first picture** ([`release`]). A forward play whose first frame the decode thread still
//!   has to bring holds the position and stays silent until that frame is on the screen; then the
//!   clock and the sound start together. When nobody sees the player, it is enough that the frame is
//!   there. Before, both started with the command: the sound of a seek
//!   played while the picture's GOP was still read and decoded, and the clock ran away from a
//!   picture that had to catch up. On a file the wait is a few milliseconds; on a clip read from
//!   far away it is the fetch, and the user hears nothing ahead of what shows. Its sound is asked
//!   for all the while (`audio::shared`, Hold), so the output runs when the clock turns to it. A play that goes on
//!   from frames at hand (the step ring after a pause) holds nothing, and neither does one past the
//!   last frame.
//! - **A starved source** ([`starve`]). Whoever knows how much of a clip read from far away is at
//!   hand says when too little of it lies ahead of the position. A forward play then stops its
//!   clock and its sound where they are and starts again from there once enough is at hand, through
//!   the same hold as the first picture: the picture stands still and waits, and never plays a few
//!   frames at a time as they arrive.
//! - **Backward** runs back on the injected clock, silent, and the picture follows the position
//!   (`reverse`).
//! - **The ends.** Forward stops at the end (ended, on the last frame); backward stops at the start
//!   (ready, on the first frame).

use bsp_model::time::TimeSpan;

use super::core::{Core, Held};
use crate::audio::shared::Device;
use crate::decode::{Command, SoundFrom};
use crate::rate::{Rate, Speed};
use crate::seek::VideoIndex;
use crate::state::PlayerState;

/// [`Core::set_rate`].
pub(super) fn set_rate(core: &mut Core, rate: Rate) {
    match core.state {
        PlayerState::Playing if rate == core.rate => return,
        PlayerState::Playing => stop(core),
        PlayerState::Ready | PlayerState::Ended => {}
        PlayerState::Empty | PlayerState::Loading | PlayerState::Failed(_) => return,
    }
    let Some(video) = core.video() else { return };
    match rate {
        Rate::Paused => {}
        Rate::Forward1 | Rate::Forward2 | Rate::Forward4 => start_forward(core, rate, &video),
        Rate::Back1 | Rate::Back2 | Rate::Back4 => start_backward(core, rate),
    }
}

/// [`Core::set_speed`].
pub(super) fn set_speed(core: &mut Core, speed: Speed) {
    if speed == core.speed {
        return;
    }
    if core.state != PlayerState::Playing {
        core.speed = speed;
        return;
    }
    let rate = core.rate;
    stop(core);
    core.speed = speed;
    set_rate(core, rate);
}

/// Stops playing: forward on the frame on screen, backward on the frame at the position.
pub(super) fn stop(core: &mut Core) {
    let position = core.position();
    if core.rate.is_backward() {
        halt(core, PlayerState::Ready);
        if let Some(video) = core.video() {
            core.cursor = video.sample_at(position);
            core.show_sample(core.cursor, true);
        }
        return;
    }
    // The frame due at this moment is the one to stop on.
    let due = core.due_by(position);
    if let Some(decode) = &core.decode {
        core.frames.advance(due, decode.progress());
    }
    halt(core, PlayerState::Ready);
}

/// Stops playing on the frame on screen, in `state`.
pub(super) fn halt(core: &mut Core, state: PlayerState) {
    let (now, reading) = (core.env.clock.now(), core.reading());
    let mut timeline = core.timeline.get();
    timeline.pause(now, reading.as_ref());
    core.timeline.set(timeline);
    if let Some(audio) = &core.audio {
        audio.pause();
    }
    core.held = None;
    core.frames.stop_playing();
    core.cursor = core.frames.chosen().unwrap_or(core.cursor);
    core.asked = None;
    core.generation += 1;
    core.send(Command::Pause);
    core.state = state;
}

/// A seek while playing: forward, the play starts again at `at` and holds for its first
/// picture; backward, the position jumps and the picture follows it.
pub(super) fn seek_playing(core: &mut Core, at: TimeSpan, video: &VideoIndex) {
    let at = at.clamp(TimeSpan::ZERO, core.duration());
    core.generation += 1;
    core.jumps += 1;
    core.cursor = video.sample_at(at);
    if core.rate.is_backward() {
        core.epoch += 1;
        let mut timeline = core.timeline.get();
        timeline.seek(at, core.env.clock.now(), core.epoch);
        core.timeline.set(timeline);
        // What is in flight belongs to the old position; the new generation drops it.
        core.asked = None;
        return;
    }
    core.frames.restart_playing();
    // Stops the clock and the sound of the old position at `at`.
    let mut timeline = core.timeline.get();
    timeline.pause(core.env.clock.now(), None);
    timeline.seek(at, core.env.clock.now(), core.epoch);
    core.timeline.set(timeline);
    if let Some(audio) = &core.audio {
        audio.pause();
    }
    let sound = start_clock(core, core.rate, core.cursor, video);
    send_play(core, core.cursor, at, sound);
}

/// Sends a play of sample `from` on, the position `at` first: until the UI's next frame the
/// decode thread would read the position of the last play, and chase a clock that is gone
/// (`decode::video`, Catching up).
fn send_play(core: &Core, from: usize, at: TimeSpan, sound: Option<SoundFrom>) {
    if let Some(decode) = &core.decode {
        decode.progress().set_position(at);
    }
    let from = (!core.is_resting()).then_some(from);
    core.send(Command::Play { generation: core.generation, from, sound });
}

/// Has the pictures of a play decoded from its position on, while its clock and its sound go on.
pub(super) fn show_again(core: &mut Core, video: &VideoIndex) {
    core.generation += 1;
    core.asked = None;
    if core.rate.is_backward() {
        return;
    }
    let at = core.position();
    core.frames.restart_playing();
    send_play(core, video.sample_at(at), at, None);
}

fn start_forward(core: &mut Core, rate: Rate, video: &VideoIndex) {
    core.scrub = None;
    if core.state == PlayerState::Ended || core.position() >= core.duration() {
        core.cursor = *video.presented().start();
        core.set_position(TimeSpan::ZERO);
    }
    if core.frames.chosen() != Some(core.cursor)
        && let Some(picture) = core.frames.held(core.cursor).cloned()
    {
        core.frames.show(core.cursor, picture);
    }
    let from = core.frames.start_playing(core.cursor, video);
    core.generation += 1;
    let sound = start_clock(core, rate, from, video);
    send_play(core, from, core.position(), sound);
    core.rate = rate;
    core.state = PlayerState::Playing;
}

fn start_backward(core: &mut Core, rate: Rate) {
    if core.position() <= TimeSpan::ZERO {
        return;
    }
    core.scrub = None;
    core.epoch += 1;
    run_clock(core, rate);
    core.rate = rate;
    core.state = PlayerState::Playing;
}

/// Starts segment `epoch + 1` of a forward play whose decode thread brings sample `from`
/// first: the clock runs at once when a frame is at hand or none will come, and waits for
/// [`release`] otherwise (module doc, The first picture). Where the sound starts, with sound.
fn start_clock(core: &mut Core, rate: Rate, from: usize, video: &VideoIndex) -> Option<SoundFrom> {
    let at = core.position();
    core.epoch += 1;
    // Before the play command: the callback reads the speed when it adopts the segment
    // (`audio::shared`, Speed).
    if let Some(audio) = &core.audio {
        audio.set_speed(core.speed);
    }
    let comes = core.decode.is_some() && !core.is_resting() && from <= *video.presented().end();
    if comes && (core.starved || core.frames.upcoming().is_none()) {
        core.held = Some(Held { rate, first: None });
        if let Some(audio) = core.audio.as_ref().filter(|_| rate.sounds(core.speed)) {
            audio.hold();
        }
    } else {
        run_clock(core, rate);
    }
    rate.sounds(core.speed).then_some(SoundFrom { at, epoch: core.epoch })
}

/// [`Core::set_starved`] (module doc, A starved source).
pub(super) fn starve(core: &mut Core, starved: bool) {
    if std::mem::replace(&mut core.starved, starved) == starved || !starved {
        return;
    }
    let runs = core.state == PlayerState::Playing && !core.rate.is_backward();
    if runs
        && core.held.is_none()
        && let Some(video) = core.video()
    {
        let at = core.position();
        seek_playing(core, at, &video);
    }
}

/// Sends the first picture of a held play to the screen, and starts the clock and the sound once it is
/// there (module doc). Whether a frame left the queue.
pub(super) fn release(core: &mut Core) -> bool {
    let Some(held) = core.held.filter(|_| !core.starved) else { return false };
    let at = core.position();
    let next = core.frames.upcoming();
    let mut has_left = false;
    if held.first.is_none()
        && !core.is_unseen
        && next.is_some_and(|next| next <= at)
        && let Some(decode) = &core.decode
    {
        has_left = core.frames.advance(at, decode.progress());
        core.held = Some(Held { first: core.frames.chosen(), ..held });
    }
    let is_there = match core.held.and_then(|held| held.first) {
        Some(first) => core.is_unseen || core.frames.accepted() == Some(first),
        // The one of the position is on the screen already, or nobody looks.
        None => next.is_some(),
    };
    if is_there {
        core.held = None;
        run_clock(core, held.rate);
    }
    has_left
}

/// Runs the timeline at `rate` and the player's speed from the position of now, as segment
/// `epoch`: with sound on the sound unless the device failed, on the injected clock otherwise;
/// a failed device is tried again with the sound.
fn run_clock(core: &mut Core, rate: Rate) {
    let (now, reading) = (core.env.clock.now(), core.reading());
    let mut timeline = core.timeline.get();
    let speed = core.speed;
    let audio = core.audio.as_ref().filter(|audio| audio.device() != Device::Failed);
    match audio.filter(|_| rate.sounds(speed)) {
        Some(audio) => {
            audio.play(core.epoch);
            timeline.run_audio(now, reading.as_ref(), core.epoch);
        }
        None => timeline.run_wall(now, reading.as_ref(), (rate, speed)),
    }
    core.timeline.set(timeline);
}
