//! The decode thread's video side, run one step at a time by the test in place of the thread.
//!
//! - Playing with a decoder slower than the clip (module doc, Catching up): the clock moves on by
//!   three frames for each sample (a decoder at a third of the clip's rate), and the test paints
//!   like the UI: what arrived joins the due queue, the newest due frame shows and every frame that
//!   leaves the queue is released.
//! - A job that takes over a drain under way (module doc, Taking over a drain) gets the frames in
//!   flight, then the rest, without decoding again from the keyframe.
//! - An exact seek late in a GOP decodes it from the keyframe and takes out of the decoder only the
//!   frames it sends (`Routes`).
//!
//! They run on bsp-decode's pattern backend: it decodes nothing, hands out frames as the plan says,
//! and fails a send that breaks the decode contract.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};

use bsp_media::Mp4File;
use bsp_media::test_support::{FPS, FRAMES, TempDir, frames, write_clip};
use bsp_model::time::TimeSpan;

use super::{Sink, VideoPart};
use crate::decode::worker::Outbox;
use crate::decode::{AHEAD, BEHIND, LEAD, OUTPUTS, Output, Progress, Role};
use crate::due::{DueQueue, Timed};

/// Clock frames per decoded frame.
const SLOWER: i64 = 3;

struct Queued(usize);

impl Timed for Queued {
    fn at(&self) -> TimeSpan {
        at(self.0)
    }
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
    // Each frame right after its sample, as NVDEC hands them out: a step is one frame.
    let mut video = VideoPart::open(&file, Some(bsp_decode::test_support::pattern())).unwrap();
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

#[test]
fn a_step_that_takes_over_a_drain_under_way_gets_the_frames_in_flight_without_decoding_again() {
    let dir = TempDir::new("drain-taken-over");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let file = Mp4File::open(&path).unwrap();
    // Four frames in flight, as where it hung (a decoder that holds frames, as AMF and oneVPL
    // may).
    let mut video = VideoPart::open(&file, Some(bsp_decode::test_support::delayed(4))).unwrap();
    let (sender, outputs) = mpsc::sync_channel(OUTPUTS);
    let mut outbox = Outbox::new(sender, Arc::new(|| {}));
    let progress = Progress::default();
    let mut step = |video: &mut VideoPart| {
        let worked = video.step(&file, &mut Sink { outbox: &mut outbox, progress: &progress });
        (worked, sent(&outputs))
    };
    // The editor's steps: an exact seek to 45, then back to 38, which decodes again from the
    // keyframe at 30 and drains its neighbours up to 41.
    video.show(1, 45, true);
    while step(&mut video).0 {}
    video.show(2, 38, true);
    // The step forward from 43 to 44 lands while the drain is under way: 40 is out, 41 in flight.
    loop {
        let (worked, frames) = step(&mut video);
        if frames.contains(&(2, 40, Role::Neighbour)) {
            break;
        }
        assert!(worked, "the job for 38 ended before frame 40 came out");
    }
    video.show(3, 44, true);
    let mut taken = Vec::new();
    loop {
        let (worked, frames) = step(&mut video);
        taken.extend(frames);
        if !worked {
            break;
        }
    }
    // The decoder went on from where it stood: the frame in flight, then the rest up to three
    // after the target, each once; a new decode from the keyframe at 30 would send 38 to 40 again.
    let expected: Vec<_> = (41..=47)
        .map(|index| (3, index, if index == 44 { Role::Shown } else { Role::Neighbour }))
        .collect();
    assert_eq!(taken, expected);
}

#[test]
fn an_exact_seek_late_in_a_gop_takes_out_only_the_frames_it_sends() {
    static DRAWN: AtomicUsize = AtomicUsize::new(0);
    let dir = TempDir::new("exact-seek-drawn");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let file = Mp4File::open(&path).unwrap();
    for delay in [0, 4] {
        DRAWN.store(0, Ordering::Relaxed);
        let gpu = bsp_decode::test_support::counting(delay, &DRAWN);
        let mut video = VideoPart::open(&file, Some(gpu)).unwrap();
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
        assert_eq!(shown, wanted, "{delay} frames in flight");
        assert_eq!(DRAWN.load(Ordering::Relaxed), wanted.len(), "{delay} frames in flight");
    }
}
