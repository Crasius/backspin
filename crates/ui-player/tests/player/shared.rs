//! Two players that share one decoder: the clip viewer and a clip that plays in a view of an add-on.

use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use bsp_media::read::CountingSource;
use bsp_media::test_support::{TempDir, frames, write_clip};
use bsp_media::{ByteSource, SourceIdentity};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::CornerRadius;
use egui_kittest::Harness;
use ui_player::{ClipSource, Env, Nowhere, OneDecoder, Player, PlayerState, Sound};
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

/// A gate a clip's bytes go through: while it is shut each read waits in front of it.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<At>, Condvar)>);

#[derive(Default)]
struct At {
    is_shut: bool,
    waits: bool,
}

impl Gate {
    fn shuts(&self, is_shut: bool) {
        self.0.0.lock().unwrap().is_shut = is_shut;
        self.0.1.notify_all();
    }

    fn until_a_read_waits(&self) {
        drop(self.0.1.wait_while(self.0.0.lock().unwrap(), |at| !at.waits).unwrap());
    }
}

struct Gated(CountingSource, Gate);

impl ByteSource for Gated {
    fn len(&self) -> u64 {
        self.0.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let (at, turned) = &*self.1.0;
        let is_shut = |at: &mut At| {
            at.waits = at.is_shut;
            turned.notify_all();
            at.is_shut
        };
        let at = at.lock().map_err(|_| io::ErrorKind::Other)?;
        drop(turned.wait_while(at, is_shut).map_err(|_| io::ErrorKind::Other)?);
        self.0.read_at(offset, buf)
    }

    fn identity(&self) -> &SourceIdentity {
        self.0.identity()
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

/// Regression: the next clip of a player had its decoder beside that of the clip before, whose thread was
/// still reading.
#[test]
fn the_next_clip_of_a_player_has_its_decoder_after_the_one_before() {
    let dir = TempDir::new("shared-next");
    let clip = dir.join("clip.mp4");
    write_clip(&clip, &[], None);
    let (mut pair, gate) = (Pair::new(), Gate::default());
    let source = CountingSource::new(std::fs::read(&clip).unwrap(), "one");
    let source = Box::new(Gated(source, gate.clone()));
    pair.players()[0].open_source(ClipSource::Bytes { source, layout: None });
    pair.settle("the first clip", |[left, _]| left.is_at_rest());

    gate.shuts(true);
    pair.players()[0].seek(frames(75));
    gate.until_a_read_waits();
    pair.players()[0].open(&clip);
    pair.decoder.until_one_waits();
    gate.shuts(false);
    pair.settle("the next clip", |[left, _]| left.shown().is_some_and(|shown| shown.index == 0));
    assert_eq!(pair.decoder.most_at_once(), 1);
}

/// Regression: while a read of one clip did not come back, from a disk that sleeps or a share that does not
/// answer, no other clip opened: not in the same player and in no other.
#[test]
fn a_clip_whose_read_hangs_holds_up_no_other_clip() {
    let dir = TempDir::new("shared-hangs");
    let clip = dir.join("clip.mp4");
    write_clip(&clip, &[], None);
    let bytes = std::fs::read(&clip).unwrap();
    for next in [0, 1] {
        let (mut pair, gate) = (Pair::new(), Gate::default());
        let source = Box::new(Gated(CountingSource::new(bytes.clone(), "one"), gate.clone()));
        pair.players()[0].open_source(ClipSource::Bytes { source, layout: None });
        pair.settle("the first clip", |[left, _]| left.is_at_rest());
        gate.shuts(true);
        pair.players()[0].seek(frames(75));
        gate.until_a_read_waits();

        let player = &mut pair.players()[next];
        player.open(&clip);
        player.seek(frames(9));
        pair.settle("the clip the user wants", |players| {
            players[next].shown().is_some_and(|shown| shown.index == 9)
        });
        assert_eq!(pair.decoder.most_at_once(), 1, "the stuck one aside");
        gate.shuts(false);
    }
}

/// Regression: what the user began in one player went on after they had turned to the other one.
#[test]
fn what_was_begun_is_over_once_the_user_turns_to_another_player() {
    let mut pair = Pair::new();
    let begun = pair.players()[1].take_over();
    pair.players()[1].seek(frames(5));
    assert!(pair.players()[1].holds(begun), "that belongs to it");
    pair.players()[0].scrub(frames(3));
    assert!(!pair.players()[1].holds(begun));
    pair.players()[0].close();
    pair.players()[1].open(Path::new("no such clip.mp4"));
    assert!(!pair.players()[1].holds(begun), "that nobody has the place gives it to no old wish");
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
