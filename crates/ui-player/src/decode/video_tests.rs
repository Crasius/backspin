//! The decode thread's video side, run one step at a time by the test in place of the thread.
//!
//! - Playing with a decoder slower than the clip (module doc, Catching up): the clock moves on by
//!   three frames for each sample (a decoder at a third of the clip's rate), and the test paints
//!   like the UI: what arrived joins the due queue, the newest due frame shows and every frame that
//!   leaves the queue is released.
//! - A job that waits for a frame of a damaged group fails the clip, and no other does (module doc,
//!   Errors).
//! - An exact seek late in a GOP decodes it from the keyframe and takes out of the decoder only the
//!   frames it sends (`Routes`).
//!
//! They run on bsp-decode's pattern backend: it decodes nothing, fails the frames its plan names
//! and a send that breaks the decode contract.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};

use bsp_decode::DecodeError;
use bsp_media::Mp4File;
use bsp_media::test_support::{FPS, FRAMES, TempDir, frames, write_clip};
use bsp_model::time::TimeSpan;

use super::{Sink, VideoPart};
use crate::decode::worker::Outbox;
use crate::decode::{AHEAD, BEHIND, LEAD, OUTPUTS, Output, Progress, Role};
use crate::due::{DueQueue, Timed};
use crate::share::{OneDecoder, Share};
use crate::state::FailReason;

/// Clock frames per decoded frame.
const SLOWER: i64 = 3;

struct Queued(usize);

impl Timed for Queued {
    fn at(&self) -> TimeSpan {
        at(self.0)
    }
}

/// The share of a player that has a decoder for itself.
fn alone() -> Share {
    let share = OneDecoder::default().share();
    share.takes(|| Arc::new(|| {}));
    share
}

/// When the fixture's sample `index` is presented.
fn at(index: usize) -> TimeSpan {
    frames(i64::try_from(index).unwrap())
}

#[test]
fn a_decoder_slower_than_the_clip_shows_a_new_frame_for_each_one_and_stays_within_a_gop() {
    let dir = TempDir::new("slow-decoder");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let file = Mp4File::open(&path).unwrap();
    // Each frame right after its sample: a step is one frame.
    let mut video =
        VideoPart::open(&file, Some(bsp_decode::test_support::pattern()), alone()).unwrap();
    let (sender, outputs) = mpsc::sync_channel(OUTPUTS);
    let mut outbox = Outbox::new(sender, Arc::new(|| {}));
    let progress = Progress::default();
    video.play(1, 0);
    let mut due = DueQueue::with_capacity(LEAD);
    let (mut position, mut shown) = (TimeSpan::ZERO, Vec::new());
    let gop = frames(i64::from(FPS));
    let end = at(FRAMES - 1);
    while position < end {
        // The UI's last paint told the thread where the clock stood; the sample takes three
        // frames of it.
        progress.set_position(position);
        assert!(video.step(&file, &mut Sink { outbox: &mut outbox, progress: &progress }));
        position = position + frames(SLOWER);
        for output in outputs.try_iter() {
            let Output::Frame(frame) = output else { panic!("only frames while playing") };
            assert_eq!(frame.role, Role::Play);
            due.push(Queued(frame.index));
        }
        let mut release = |_: Queued| progress.released();
        let newest = due.take_due(position, &mut release);
        let on_screen = newest.as_ref().map(|frame| frame.0).or(shown.last().copied());
        if let Some(frame) = newest {
            release(frame);
        }
        let on_screen = on_screen.expect("a frame on screen after the first sample");
        assert_ne!(shown.last(), Some(&on_screen), "a frozen picture at {position:?}: {shown:?}");
        assert!(position - at(on_screen) < gop, "frame {on_screen} trails {position:?}");
        shown.push(on_screen);
    }
    // Each keyframe the clock passed came on screen as the decoder caught up with it.
    assert!(shown.is_sorted(), "{shown:?}");
    assert!(shown.contains(&30) && shown.contains(&60), "{shown:?}");
    assert_eq!(progress.take_decoded(), u64::try_from(shown.len()).unwrap());
}

/// The frames one step sent: generation, sample and role.
fn sent(outputs: &Receiver<Output>) -> Vec<(u64, usize, Role)> {
    outputs
        .try_iter()
        .filter_map(|output| match output {
            Output::Frame(frame) => Some((frame.generation, frame.index, frame.role)),
            Output::Opened(_) | Output::CardGone | Output::Failed(_) => None,
        })
        .collect()
}

/// Runs the job `start` gives a player whose decoder fails the frames from `damaged.0` to before
/// `damaged.1`, on a UI that takes every frame at once: the frames it brought and why the clip failed.
fn outcome(
    damaged: (usize, usize),
    start: impl FnOnce(&mut VideoPart),
) -> (Vec<usize>, Option<FailReason>) {
    let dir = TempDir::new(&format!("damaged-{}-{}", damaged.0, damaged.1));
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let file = Mp4File::open(&path).unwrap();
    let gpu = bsp_decode::test_support::failing(damaged, DecodeError::Damaged);
    let mut video = VideoPart::open(&file, Some(gpu), alone()).unwrap();
    let (sender, outputs) = mpsc::sync_channel(OUTPUTS);
    let mut outbox = Outbox::new(sender, Arc::new(|| {}));
    let progress = Progress::default();
    start(&mut video);
    let mut brought = Vec::new();
    while video.step(&file, &mut Sink { outbox: &mut outbox, progress: &progress }) {
        for (_, index, role) in sent(&outputs) {
            brought.push(index);
            if role == Role::Play {
                progress.released();
            }
        }
    }
    (brought, video.lost())
}

/// The clip's groups start at 0, 30 and 60.
#[test]
fn a_job_that_waits_for_a_frame_of_a_damaged_group_fails_the_clip_and_no_other_does() {
    let end = (60, FRAMES);
    let lost = (Vec::new(), Some(FailReason::Damaged));
    assert_eq!(outcome(end, |video| video.show(1, 75, true)), lost);
    assert_eq!(outcome(end, |video| video.play(1, 75)), lost);
    let (brought, why) = outcome(end, |video| video.play(1, 40));
    assert_eq!((brought, why), ((40..60).collect(), None), "it plays up to the damage");
    let one = (30, 31);
    assert_eq!(outcome(one, |video| video.show(1, 45, true)), lost, "a group between others");
    let (brought, why) = outcome(one, |video| video.play(1, 45));
    assert_eq!((brought, why), ((60..FRAMES).collect(), None), "it goes on at the next group");
    let (brought, why) = outcome((56, 57), |video| video.show(1, 55, true));
    assert_eq!((brought.last(), why), (Some(&55), None), "its own frame came before the damage");
}

#[test]
fn an_exact_seek_late_in_a_gop_takes_out_only_the_frames_it_sends() {
    static DRAWN: AtomicUsize = AtomicUsize::new(0);
    let dir = TempDir::new("exact-seek-drawn");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let file = Mp4File::open(&path).unwrap();
    let gpu = bsp_decode::test_support::counting(&DRAWN);
    let mut video = VideoPart::open(&file, Some(gpu), alone()).unwrap();
    let (sender, outputs) = mpsc::sync_channel(OUTPUTS);
    let mut outbox = Outbox::new(sender, Arc::new(|| {}));
    let progress = Progress::default();
    // 24 frames behind the keyframe at 30.
    video.show(1, 54, true);
    let mut shown = Vec::new();
    while video.step(&file, &mut Sink { outbox: &mut outbox, progress: &progress }) {
        shown.extend(sent(&outputs).into_iter().map(|(_, index, _)| index));
    }
    let wanted: Vec<usize> = (54 - BEHIND..=54 + AHEAD).collect();
    assert_eq!(shown, wanted);
    assert_eq!(DRAWN.load(Ordering::Relaxed), wanted.len());
}
