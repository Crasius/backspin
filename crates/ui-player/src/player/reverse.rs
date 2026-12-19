//! Playing backwards: the position runs back on the injected clock and the picture follows it the
//! way a backward scrub does (the keyframe at once, the exact frame when the decoder is free).
//!
//! AV1 decodes only forward from a keyframe. Holding a decoded GOP to play it back would cost a
//! second of frames (about 330 MB at 1440p60, our estimate from the step ring's 5.5 MB a frame),
//! so the player never does that. Instead, each UI frame looks at the sample at the position:
//!
//! - **The step ring first.** An exact show also sends the frames it decoded on its way (up to
//!   `decode::BEHIND` before the target): the next frames backwards show from the ring without a
//!   decode.
//! - **One request at a time.** When the ring misses and nothing is in flight, the UI asks for the
//!   exact frame at the position. While a request is in flight it asks for nothing more inside
//!   that request's GOP: the frames on their way may cover the position, and a request every UI
//!   frame would cancel each one before it lands.
//! - **The keyframe at once.** Once the position has left the GOP of the request in flight, that
//!   request is stale: the UI replaces it with the keyframe of the position's GOP (one frame to
//!   decode) and asks for the exact frame once the keyframe is on screen.
//!
//! So at most one request is in flight, and the memory is the step ring's.

use bsp_model::time::TimeSpan;

use super::Player;
use crate::decode::Command;
use crate::seek::VideoIndex;

/// What the picture needs for the sample at the position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// It is on screen, or the request in flight may bring it.
    Wait,
    /// The step ring holds it.
    Held,
    /// Ask the decode thread for sample `target`: exactly, or as the keyframe it is.
    Ask { target: usize, exact: bool },
}

/// The module doc's choice for `target`, with `asked` in flight.
fn want(
    target: usize,
    shown: Option<usize>,
    held: bool,
    asked: Option<usize>,
    video: &VideoIndex,
) -> Want {
    if shown == Some(target) {
        return Want::Wait;
    }
    if held {
        return Want::Held;
    }
    let gop = |index| video.keyframe_at_or_before(index);
    match asked {
        None => Want::Ask { target, exact: true },
        Some(asked) if gop(asked) == gop(target) => Want::Wait,
        Some(_) => {
            // The first presented frame when the keyframe lies in a trimmed clip's hidden lead-in.
            let keyframe = gop(target).unwrap_or(target).max(*video.presented().start());
            Want::Ask { target: keyframe, exact: keyframe == target }
        }
    }
}

/// Puts the frame at `position` on screen, or asks for it (module doc).
pub(super) fn follow(player: &mut Player, position: TimeSpan) {
    let Some(video) = player.video() else { return };
    let target = video.sample_at(position);
    player.cursor = target;
    let held = player.frames.held(target).cloned();
    match want(target, player.frames.shown(), held.is_some(), player.asked, &video) {
        Want::Wait => {}
        Want::Held => {
            if let Some(picture) = held {
                player.frames.show(target, picture);
            }
        }
        Want::Ask { target, exact } => {
            player.generation += 1;
            player.asked = Some(target);
            player.send(Command::Show { generation: player.generation, target, exact });
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::SampleInfo;

    use super::*;
    use crate::seek::Timing;

    /// 90 frames at 30 fps, a keyframe every 30.
    fn index() -> VideoIndex {
        let samples: Vec<SampleInfo> = (0..90_u32)
            .map(|i| SampleInfo {
                offset: 0,
                size: 1,
                pts: i64::from(i) * 3000,
                duration: 3000,
                keyframe: i % 30 == 0,
            })
            .collect();
        let timing =
            Timing { samples: &samples, timescale: 90_000, shift: 0, presented: (0, 270_000) };
        VideoIndex::new(&timing).unwrap()
    }

    #[test]
    fn backwards_the_ring_serves_first_one_request_flies_and_a_new_gop_shows_its_keyframe() {
        let video = index();
        let ask = |target, exact| Want::Ask { target, exact };
        let cases = [
            // (target, shown, held, asked) -> want
            ("on screen", (50, Some(50), false, None), Want::Wait),
            ("in the ring", (49, Some(50), true, None), Want::Held),
            ("decoder free", (42, Some(43), false, None), ask(42, true)),
            ("request in this GOP", (41, Some(43), false, Some(42)), Want::Wait),
            ("left the GOP", (29, Some(31), false, Some(31)), ask(0, false)),
            ("its keyframe flies", (28, Some(31), false, Some(0)), Want::Wait),
            ("keyframe on screen", (28, Some(0), false, None), ask(28, true)),
            ("stale on a keyframe", (30, Some(70), false, Some(65)), ask(30, true)),
        ];
        for (case, (target, shown, held, asked), expected) in cases {
            assert_eq!(want(target, shown, held, asked, &video), expected, "{case}");
        }
    }
}
