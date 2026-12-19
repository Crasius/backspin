//! What [`Player::update`] does with the decode thread's outputs and the clock: describes the
//! opened clip, files each frame by its role and, while playing, follows the clock to the due
//! frame (backwards: `reverse`) and to the end.
//!
//! The pace falls back to the wall clock when the sound cannot lead: the device failed to open,
//! or every audio track has played out before the video ends.

use bsp_model::time::TimeSpan;

use super::{Player, reverse, transport};
use crate::audio::shared::Device;
use crate::clock::{Pace, Timeline};
use crate::decode::{DecodeThread, Delivered, Opened, Output, Role};
use crate::rate::Rate;
use crate::state::{AudioTrack, PlayerState};

/// Drains the decode thread's outputs; whether any arrived.
pub(super) fn receive(player: &mut Player) -> bool {
    let mut any = false;
    while let Some(output) = player.decode.as_ref().and_then(DecodeThread::try_recv) {
        any = true;
        match output {
            Output::Opened(described) => opened(player, *described),
            Output::Failed(reason) => player.state = PlayerState::Failed(reason),
            Output::Frame(frame) => deliver(player, frame),
        }
    }
    any
}

pub(super) fn opened(player: &mut Player, opened: Opened) {
    let Opened { clip, audio } = opened;
    player.tracks =
        clip.tracks.iter().map(|&info| AudioTrack { info, volume: 1.0, muted: false }).collect();
    player.timeline.set(Timeline::new(clip.duration));
    player.cursor = *clip.index.presented().start();
    player.audio = audio;
    player.apply_listening();
    player.clip = Some(clip);
    player.state = PlayerState::Ready;
    if let Some(at) = player.start_at.take() {
        player.seek(at);
    }
}

pub(super) fn deliver(player: &mut Player, frame: Delivered) {
    let Delivered { generation, index, role, picture } = frame;
    let (Some(video), Some(decode)) = (player.video(), &player.decode) else { return };
    if generation != player.generation {
        return;
    }
    match role {
        Role::Shown => {
            // The newest request landed: playing backwards, the decoder is free again.
            player.asked = None;
            player.frames.show(index, picture.clone());
            player.frames.file(index, picture, player.cursor);
        }
        Role::Neighbour => player.frames.file(index, picture, player.cursor),
        Role::Play => {
            let at = video.time(index).unwrap_or(TimeSpan::ZERO);
            if player.state != PlayerState::Playing || !player.frames.queue(index, at, picture) {
                decode.progress().released();
            }
        }
    }
}

/// While playing: follows the clock and puts the due frame on screen; whether a frame left the
/// due queue.
pub(super) fn advance(player: &mut Player) -> bool {
    let (now, reading) = (player.env.clock.now(), player.reading());
    let mut timeline = player.timeline.get();
    if matches!(timeline.pace(), Pace::Audio { .. }) {
        let failed = player.audio.as_ref().is_none_or(|audio| audio.device() == Device::Failed);
        let drained = reading.is_some_and(|r| r.drained && r.epoch == player.epoch);
        if failed || drained {
            timeline.run_wall(now, reading.as_ref(), (Rate::Forward1, player.speed));
        }
    }
    let position = timeline.read(now, reading.as_ref());
    player.timeline.set(timeline);
    if player.rate.is_backward() {
        if position <= TimeSpan::ZERO {
            transport::stop(player);
        } else {
            reverse::follow(player, position);
        }
        return false;
    }
    let Some(decode) = &player.decode else { return false };
    decode.progress().set_position(position);
    let consumed = player.frames.advance(position, decode.progress());
    if position >= timeline.end() {
        transport::halt(player, PlayerState::Ended);
    }
    consumed
}
