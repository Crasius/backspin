//! Two players that share one decoder: the clip viewer and a clip that plays in a view of an add-on.

use std::sync::Arc;

use bsp_media::test_support::{TempDir, frames, write_clip};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::CornerRadius;
use egui_kittest::Harness;
use ui_player::{Env, Nowhere, OneDecoder, Player, PlayerState, Sound};
use ui_theme::test_support::wait::{self, Wakes};

/// Both side by side on a clock that stands.
struct Pair {
    harness: Harness<'static, [Player; 2]>,
    clock: Arc<ManualClock>,
    decoder: OneDecoder,
    wakes: Wakes,
}

impl Pair {
    fn new() -> Self {
        let start = WallTime::from_unix_millis(0);
        let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), start));
        let (wakes, decoder) = (Wakes::new(), OneDecoder::default());
        let player = || {
            let env = Env {
                clock: Arc::clone(&clock) as _,
                sound: Sound::Off,
                wake: wakes.wake(),
                redraw: wakes.wake(),
                decoder: decoder.clone(),
            };
            Player::with_surface(env, Box::new(Nowhere))
        };
        let (players, repaint) = ([player(), player()], wakes.wake());
        let harness = Harness::builder()
            .with_context_setup(move |ctx| {
                ui_theme::test_support::install(ctx);
                wait::tap(ctx, Arc::clone(&repaint), None);
            })
            .build_ui_state(
                |ui, players: &mut [Player; 2]| {
                    for player in players {
                        player.update();
                        player.show(ui, ui.max_rect(), CornerRadius::ZERO);
                    }
                },
                players,
            );
        Self { harness, clock, decoder, wakes }
    }

    /// Runs frames until `done` holds for both.
    fn settle(&mut self, what: &str, done: impl Fn(&[Player; 2]) -> bool) {
        eprintln!("settling: {what}");
        loop {
            self.wakes.drain();
            self.harness.step();
            if done(self.harness.state()) {
                return;
            }
            self.wakes.next();
        }
    }

    fn players(&mut self) -> &mut [Player; 2] {
        self.harness.state_mut()
    }

    fn states(&self) -> [PlayerState; 2] {
        self.harness.state().each_ref().map(Player::state)
    }

    fn shown(&self) -> [Option<usize>; 2] {
        self.harness.state().each_ref().map(|own| own.shown().map(|shown| shown.index))
    }
}

/// Regression: a clip in the viewer and one beside it kept a decoder each, however long one of them stood.
#[test]
fn the_decoder_goes_from_one_player_to_the_other_and_a_picture_stays() {
    let dir = TempDir::new("shared-decoder");
    let clips = ["left.mp4", "right.mp4"].map(|name| dir.join(name));
    for clip in &clips {
        write_clip(clip, &[], None);
    }
    let mut pair = Pair::new();
    pair.players()[0].open(&clips[0]);
    pair.settle("the left one", |[left, _]| left.shown().is_some());
    pair.players()[0].play();
    pair.settle("its clock", |[left, _]| !left.waits_for_picture());

    // What opens by itself stands without a picture, and moves without one.
    pair.players()[1].open(&clips[1]);
    pair.players()[1].bring(frames(20));
    pair.settle("the right one", |[_, right]| right.clip().is_some());
    assert_eq!(pair.states(), [PlayerState::Playing, PlayerState::Ready]);
    assert_eq!(pair.shown(), [Some(0), None]);

    // The user plays it: the other one stands at its last picture.
    pair.players()[1].play();
    pair.settle("its clock", |[_, right]| !right.waits_for_picture());
    assert_eq!(pair.states(), [PlayerState::Ready, PlayerState::Playing]);
    assert_eq!(pair.shown(), [Some(0), Some(20)]);
    pair.clock.advance(frames(3));
    pair.settle("three on", |[_, right]| right.shown().is_some_and(|shown| shown.index == 23));
    assert_eq!(pair.shown()[0], Some(0));

    // And back.
    pair.players()[0].step(1);
    pair.settle("the next picture", |[left, _]| {
        left.is_at_rest() && left.position() > TimeSpan::ZERO
    });
    assert_eq!((pair.shown(), pair.states()[1]), ([Some(1), Some(23)], PlayerState::Ready));
    assert_eq!(pair.decoder.most_at_once(), 1);

    // One that is closed leaves its turn to the one that is shown.
    pair.players()[1].seek(frames(40));
    pair.settle("the right one", |[_, right]| right.is_at_rest());
    pair.players()[0].bring(frames(5));
    pair.players()[1].close();
    pair.settle("the left one", |[left, _]| left.shown().is_some_and(|shown| shown.index == 5));
    assert_eq!(pair.decoder.most_at_once(), 1);
}
