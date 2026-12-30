//! The UI's frames: the one on screen, the due queue while playing and the step ring while paused.
//!
//! While playing, the frames that follow the paused one in the ring join the due queue first and
//! the decode thread goes on after them; a frame index at or below the last one queued is dropped,
//! so a frame that comes both from the ring and from the decoder plays once. Pausing turns the
//! queued frames back into the ring around the frame on screen.

use bsp_model::time::TimeSpan;

use crate::decode::{LEAD, Progress, RING};
use crate::due::{DueQueue, Timed};
use crate::render::Picture;
use crate::seek::VideoIndex;
use crate::step_ring::{Step, StepRing};

struct Queued {
    at: TimeSpan,
    index: usize,
    picture: Picture,
    /// Sent by the decode thread for this play: counted in `Progress::pending`.
    counted: bool,
}

impl Timed for Queued {
    fn at(&self) -> TimeSpan {
        self.at
    }
}

pub(super) struct Frames {
    due: DueQueue<Queued>,
    ring: StepRing<Picture>,
    shown: Option<usize>,
    /// The picture to upload at the next paint.
    upload: Option<Picture>,
    /// While playing, the highest index queued.
    queued: Option<usize>,
    /// Queued frames that were late: a newer one was due before they could show.
    late: u64,
}

impl Frames {
    pub(super) fn new() -> Self {
        Self {
            due: DueQueue::with_capacity(LEAD + RING),
            ring: StepRing::new(RING),
            shown: None,
            upload: None,
            queued: None,
            late: 0,
        }
    }

    pub(super) fn shown(&self) -> Option<usize> {
        self.shown
    }

    /// Puts `picture`, sample `index`, on screen.
    pub(super) fn show(&mut self, index: usize, picture: Picture) {
        self.shown = Some(index);
        self.upload = Some(picture);
    }

    pub(super) fn take_upload(&mut self) -> Option<Picture> {
        self.upload.take()
    }

    /// How many frames were late since the last call.
    pub(super) fn take_late(&mut self) -> u64 {
        std::mem::take(&mut self.late)
    }

    /// Keeps a paused frame's neighbour for stepping.
    pub(super) fn file(&mut self, index: usize, picture: Picture, around: usize) {
        self.ring.insert(index, picture, around);
    }

    pub(super) fn held(&self, index: usize) -> Option<&Picture> {
        self.ring.get(index)
    }

    pub(super) fn step(&self, from: usize, delta: i32, video: &VideoIndex) -> Step {
        self.ring.step(from, delta, video.presented())
    }

    /// Queues a play frame; `false` when it was queued before and is dropped.
    pub(super) fn queue(&mut self, index: usize, at: TimeSpan, picture: Picture) -> bool {
        if self.queued.is_some_and(|last| index <= last) {
            return false;
        }
        self.queued = Some(index);
        self.due.push(Queued { at, index, picture, counted: true });
        true
    }

    /// While playing: puts the newest frame due at `position` on screen. Whether a frame left the
    /// queue (the decode thread may go on).
    pub(super) fn advance(&mut self, position: TimeSpan, progress: &Progress) -> bool {
        let mut left = false;
        let mut release = |frame: &Queued| {
            left = true;
            if frame.counted {
                progress.released();
            }
        };
        let late = &mut self.late;
        let due = self.due.take_due(position, |frame| {
            release(&frame);
            *late += 1;
        });
        if let Some(frame) = due {
            release(&frame);
            self.show(frame.index, frame.picture);
        }
        left
    }

    /// When the next queued frame is due.
    pub(super) fn upcoming(&self) -> Option<TimeSpan> {
        self.due.upcoming()
    }

    /// Starts playing on from sample `cursor`: the ring frames that follow it without a gap join
    /// the due queue. Returns the first sample the decode thread must produce.
    pub(super) fn start_playing(&mut self, cursor: usize, video: &VideoIndex) -> usize {
        self.due.clear(drop);
        if self.shown != Some(cursor) {
            self.ring.clear();
            self.queued = None;
            return cursor;
        }
        let mut next = cursor + 1;
        let due = &mut self.due;
        self.ring.drain_after(cursor, |index, picture| {
            if index == next
                && let Some(at) = video.time(index)
            {
                due.push(Queued { at, index, picture, counted: false });
                next += 1;
            }
        });
        self.queued = Some(next - 1);
        next
    }

    /// Stops playing: the queued frames become neighbours of the frame on screen.
    pub(super) fn stop_playing(&mut self) {
        let around = self.shown.unwrap_or(0);
        let ring = &mut self.ring;
        self.due.clear(|frame| ring.insert(frame.index, frame.picture, around));
        self.queued = None;
    }

    /// A seek while playing: everything queued goes.
    pub(super) fn restart_playing(&mut self) {
        self.due.clear(drop);
        self.queued = None;
    }

    /// Forgets every frame (closing the clip).
    pub(super) fn clear(&mut self) {
        self.due.clear(drop);
        self.ring.clear();
        self.shown = None;
        self.upload = None;
        self.queued = None;
    }
}
