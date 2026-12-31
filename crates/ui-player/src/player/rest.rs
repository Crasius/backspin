//! A player without a graphics device, and one that failed.
//!
//! - **Rest** ([`rest`], [`come_back`]). Every decoded picture and the decoder go; the clip, its position
//!   and its sound stay, and the pictures are decoded anew. A clip that is still loading rests too: it
//!   opens without a picture.
//! - **Parked** ([`follow`]). Another player has the place for a decoder (`crate::share`): the clip stands, and
//!   the picture on the screen stays there. It finds that out itself, with the bell it hears then or when the
//!   interface looks, so one that has the place back by then goes on. It comes back when it has the place
//!   again, and never by itself.
//! - **A clip that rests has no work for a decoder**: it moves and plays on without pictures, and does not wait
//!   for one ([`super::transport`]).
//! - **A lost device is not a failed clip** ([`lose_card`]). The player rests and tries again after a
//!   pause that grows, or when the window has another device and shows it there, whichever is first.
//! - **A failure ends all of it** ([`fail`]): the picture, the sound, the clock, the decode thread, and its
//!   hold on the place.

use bsp_model::time::TimeSpan;

use super::core::Core;
use super::transport;
use crate::decode::Command;
use crate::rate::Rate;
use crate::state::{FailReason, PlayerState};

/// The first pause before a player whose device was lost tries again; each further one is twice as long. A
/// driver that is updated is gone for a few seconds. Our own number.
pub(super) const PAUSE: TimeSpan = TimeSpan::from_millis(250);
/// How often it tries: 16 s in all.
pub(super) const MOST_TRIES: u32 = 6;

/// Whether the decoder of a clip and its pictures are there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Rest {
    #[default]
    No,
    /// Only the picture on the screen is.
    Parked,
    Gone,
}

/// Lets go of the decoder and every picture (module doc): their device is gone or is given back.
pub(super) fn rest(core: &mut Core) {
    core.tries_at = None;
    if core.decode.is_none() || core.rest == Rest::Gone {
        return;
    }
    core.frames.clear();
    if let Some(held) = &mut core.held {
        held.first = None;
    }
    let_go(core, Rest::Gone);
}

/// Parks where another player has the place for a decoder (module doc).
pub(super) fn follow(core: &mut Core) {
    if core.decode.is_none() || core.share.is_on() {
        return;
    }
    core.tries_at = None;
    let was_playing = core.state == PlayerState::Playing;
    if core.is_resting() && !was_playing {
        return;
    }
    // Without a device not even the picture on the screen is there.
    let rest = if core.rest == Rest::Gone { Rest::Gone } else { Rest::Parked };
    transport::set_rate(core, Rate::Paused);
    if core.state == PlayerState::Ended {
        core.state = PlayerState::Ready;
    }
    core.scrub = None;
    core.frames.park();
    if was_playing {
        // It stands on the picture that is there, not on one that was due.
        core.cursor = core.frames.accepted().unwrap_or(core.cursor);
    }
    let_go(core, rest);
}

fn let_go(core: &mut Core, rest: Rest) {
    core.rest = rest;
    if core.state == PlayerState::Loading {
        // The poster its thread shows by itself is gone with the decoder.
        core.start_at.get_or_insert(TimeSpan::ZERO);
    }
    core.asked = None;
    core.generation += 1;
    core.send(Command::Rest);
}

/// The device of the pictures is gone, or fails (module doc).
pub(super) fn lose_card(core: &mut Core) {
    if core.is_resting() {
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
    if std::mem::take(&mut core.rest) == Rest::No {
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
        core.broke_off = true;
    }
    core.frames.unchoose();
    core.scrub = None;
    core.tries_at = None;
    core.decode = None;
    core.state = PlayerState::Failed(reason);
    core.share.gives_back();
}
