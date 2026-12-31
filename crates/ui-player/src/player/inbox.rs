//! What a turn (`super::turn`) does with the decode thread's outputs and the clock: describes the
//! opened clip, files each frame by its role and, while playing, follows the clock to the due
//! frame (backwards: `reverse`) and to the end.
//!
//! The pace falls back to the wall clock when the sound cannot lead: the device failed to open,
//! or every audio track has played out before the video ends.

use std::sync::Arc;

use bsp_model::time::TimeSpan;

use super::core::Core;
use super::{rest, reverse, transport};
use crate::audio::shared::Device;
use crate::clock::{Pace, Timeline};
use crate::decode::{DecodeThread, Delivered, Opened, Output, Role};
use crate::rate::Rate;
use crate::state::{AudioTrack, PlayerState};

/// Drains the decode thread's outputs; whether any arrived.
pub(super) fn receive(core: &mut Core) -> bool {
    let mut any = false;
    while let Some(output) = core.decode.as_ref().and_then(DecodeThread::try_recv) {
        any = true;
        match output {
            Output::Opened(described) => opened(core, *described),
            Output::Failed(reason) => rest::fail(core, reason),
            Output::CardGone => rest::lose_card(core),
            Output::Frame(frame) => deliver(core, frame),
        }
    }
    any
}

pub(super) fn opened(core: &mut Core, opened: Opened) {
    let Opened { clip, audio } = opened;
    core.tracks =
        clip.tracks.iter().map(|&info| AudioTrack { info, volume: 1.0, muted: false }).collect();
    core.timeline.set(Timeline::new(clip.duration));
    core.cursor = *clip.index.presented().start();
    core.audio = audio;
    core.apply_listening();
    core.clip = Some(Arc::new(clip));
    core.state = PlayerState::Ready;
    if let Some(at) = core.start_at.take() {
        core.seek(at);
    }
}

pub(super) fn deliver(core: &mut Core, frame: Delivered) {
    let Delivered { generation, index, role, picture } = frame;
    let (Some(video), Some(decode)) = (core.video(), &core.decode) else { return };
    if generation != core.generation {
        return;
    }
    match role {
        Role::Shown => {
            // The newest request landed: playing backwards, the decoder is free again.
            core.asked = None;
            core.frames.show(index, picture.clone());
            core.frames.file(index, picture, core.cursor);
        }
        Role::Neighbour => core.frames.file(index, picture, core.cursor),
        Role::Play => {
            let at = video.time(index).unwrap_or(TimeSpan::ZERO);
            if core.state != PlayerState::Playing || !core.frames.queue(index, at, picture) {
                decode.progress().released();
            }
        }
    }
}

/// While playing: follows the clock, puts the due frame on screen while anybody sees it, and ends the
/// play where it ends; whether a frame left the due queue.
pub(super) fn advance(core: &mut Core) -> bool {
    let (now, reading) = (core.env.clock.now(), core.reading());
    let mut timeline = core.timeline.get();
    if matches!(timeline.pace(), Pace::Audio { .. }) {
        let failed = core.audio.as_ref().is_none_or(|audio| audio.device() == Device::Failed);
        let drained = reading.is_some_and(|r| r.drained && r.epoch == core.epoch);
        if failed || drained {
            timeline.run_wall(now, reading.as_ref(), (Rate::Forward1, core.speed));
        }
    }
    let position = timeline.read(now, reading.as_ref());
    core.timeline.set(timeline);
    if core.rate.is_backward() {
        if position <= TimeSpan::ZERO {
            transport::stop(core);
        } else if !core.is_unseen && !core.is_resting() {
            reverse::follow(core, position);
        }
        return false;
    }
    let Some(decode) = &core.decode else { return false };
    decode.progress().set_position(position);
    let due = core.due_by(position);
    let consumed = !core.is_unseen && core.frames.advance(due, decode.progress());
    let end = core.stop_at.map_or(timeline.end(), |stop| stop.min(timeline.end()));
    if position >= end {
        transport::halt(core, PlayerState::Ended);
    }
    consumed
}
