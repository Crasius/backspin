//! A player without a graphics device, and one that failed.
//!
//! - **Rest** ([`rest`], [`come_back`]). Every decoded picture and the decoder go; the clip, its position
//!   and its sound stay, and the pictures are decoded anew. A clip that is still loading rests too: it
//!   opens without a picture.
//! - **A lost device is not a failed clip** ([`lose_card`]). The player rests and tries again after a
//!   pause that grows, or when the window has another device and shows it there, whichever is first.
//! - **A failure ends all of it** ([`fail`]): the picture, the sound, the clock and the decode thread.

use bsp_model::time::TimeSpan;

use super::core::Core;
use super::transport;
use crate::decode::Command;
use crate::state::{FailReason, PlayerState};

/// The first pause before a player whose device was lost tries again; each further one is twice as long. A
/// driver that is updated is gone for a few seconds. Our own number.
pub(super) const PAUSE: TimeSpan = TimeSpan::from_millis(250);
/// How often it tries: 16 s in all.
pub(super) const MOST_TRIES: u32 = 6;

/// Lets go of the decoder and every picture (module doc): their device is gone or is given back.
pub(super) fn rest(core: &mut Core) {
    core.tries_at = None;
    if core.decode.is_none() || std::mem::replace(&mut core.is_resting, true) {
        return;
    }
    if core.state == PlayerState::Loading {
        // The poster its thread shows by itself is gone with the decoder.
        core.start_at.get_or_insert(TimeSpan::ZERO);
    }
    core.frames.clear();
    core.asked = None;
    if let Some(held) = &mut core.held {
        held.first = None;
    }
    core.generation += 1;
    core.send(Command::Rest);
}

/// The device of the pictures is gone, or fails (module doc).
pub(super) fn lose_card(core: &mut Core) {
    if core.is_resting {
        return;
    }
    rest(core);
    core.losses += 1;
    if core.losses > MOST_TRIES {
        fail(core, FailReason::Decoder);
        return;
    }
    let pause = TimeSpan::from_hns(PAUSE.as_hns() << (core.losses - 1));
    core.tries_at = Some(core.env.clock.now() + pause);
}

/// The window shows the player: one that rests and waits for nothing else comes back.
pub(super) fn show_up(core: &mut Core) {
    if core.tries_at.is_none() {
        come_back(core);
    }
}

/// Decodes the pictures anew after a [`rest`]. A play goes on meanwhile, with its sound.
pub(super) fn come_back(core: &mut Core) {
    core.tries_at = None;
    if !std::mem::take(&mut core.is_resting) {
        return;
    }
    let (at, Some(video)) = (core.position(), core.video()) else { return };
    match core.state {
        PlayerState::Playing => transport::show_again(core, &video),
        PlayerState::Ready | PlayerState::Ended => {
            core.request(video.time(core.cursor).unwrap_or(at), true, &video);
        }
        PlayerState::Empty | PlayerState::Loading | PlayerState::Failed(_) => {}
    }
}

/// The clip does not play any more, and why (module doc).
pub(super) fn fail(core: &mut Core, reason: FailReason) {
    if core.state == PlayerState::Playing {
        transport::halt(core, PlayerState::Ready);
    }
    core.frames.unchoose();
    core.scrub = None;
    core.tries_at = None;
    core.decode = None;
    core.state = PlayerState::Failed(reason);
}
