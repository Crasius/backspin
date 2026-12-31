//! The UI's frames: the one on screen, the due queue while playing and the step ring while paused.
//!
//! **Chosen and accepted are two things.** A frame is chosen when its time comes and waits for the
//! desktop then. It is on screen when the desktop took it ([`Frames::accept`]), and the interface hears
//! of that one only ([`Frames::accepted`]). Another choice, or a jump of the position
//! ([`Frames::unchoose`]), ends the wait: each choice has a number, and whoever shows one asks whether it
//! still is the last ([`Frames::wants`]).
//!
//! **Passed over** is every frame of a play that lies between two the desktop took one after the other,
//! whoever left it out: the decode thread that fell behind, the queue, or the wait for the desktop.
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
    /// The frame chosen last: on its way to the screen, or there.
    chosen: Option<usize>,
    /// The frame the desktop took last.
    accepted: Option<usize>,
    /// Counts the choices.
    choice: u64,
    /// The chosen picture until somebody takes it to the screen.
    upload: Option<Picture>,
    /// While playing, the highest index queued.
    queued: Option<usize>,
    /// The frame of this play the desktop took last, or the one it began at; none after a jump.
    run: Option<usize>,
    /// Frames passed over (module doc).
    passed: u64,
}

/// A frame on its way to the screen.
pub(super) struct Chosen {
    pub(super) picture: Picture,
    /// Its number among the choices.
    pub(super) number: u64,
}

impl Frames {
    pub(super) fn new() -> Self {
        Self {
            due: DueQueue::with_capacity(LEAD + RING),
            ring: StepRing::new(RING),
            chosen: None,
            accepted: None,
            choice: 0,
            upload: None,
            queued: None,
            run: None,
            passed: 0,
        }
    }

    pub(super) fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// The frame on screen.
    pub(super) fn accepted(&self) -> Option<usize> {
        self.accepted
    }

    /// Sends `picture`, sample `index`, to the screen.
    pub(super) fn show(&mut self, index: usize, picture: Picture) {
        self.chosen = Some(index);
        self.choice += 1;
        self.upload = Some(picture);
    }

    /// The position jumps: what waits for the screen belongs to the old one and stays away from it.
    pub(super) fn unchoose(&mut self) {
        self.chosen = self.accepted;
        self.choice += 1;
        self.upload = None;
        self.run = None;
    }

    pub(super) fn take_upload(&mut self) -> Option<Chosen> {
        self.upload.take().map(|picture| Chosen { picture, number: self.choice })
    }

    /// Whether the choice with this number is still the one to show.
    pub(super) fn wants(&self, number: u64) -> bool {
        self.choice == number
    }

    /// The desktop took frame `index`.
    pub(super) fn accept(&mut self, index: usize) {
        self.accepted = Some(index);
        let is_playing = self.queued.is_some();
        if is_playing && let Some(last) = self.run.replace(index) {
            self.passed += u64::try_from(index.saturating_sub(last + 1)).unwrap_or(0);
        }
    }

    /// How many frames were passed over since the last call.
    pub(super) fn take_passed(&mut self) -> u64 {
        std::mem::take(&mut self.passed)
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
        let due = self.due.take_due(position, |frame| release(&frame));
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
        if self.chosen != Some(cursor) {
            self.ring.clear();
            (self.queued, self.run) = (None, None);
            return cursor;
        }
        self.run = Some(cursor);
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
        let around = self.chosen.unwrap_or(0);
        let ring = &mut self.ring;
        self.due.clear(|frame| ring.insert(frame.index, frame.picture, around));
        (self.queued, self.run) = (None, None);
    }

    /// A seek while playing: everything queued goes, and what waits for the screen.
    pub(super) fn restart_playing(&mut self) {
        self.due.clear(drop);
        self.queued = None;
        self.unchoose();
    }

    /// Only the one on the screen stays there.
    pub(super) fn park(&mut self) {
        self.due.clear(drop);
        self.ring.clear();
        self.unchoose();
        self.queued = None;
    }

    /// Forgets every frame (closing the clip).
    pub(super) fn clear(&mut self) {
        self.due.clear(drop);
        self.ring.clear();
        self.accepted = None;
        self.unchoose();
        self.queued = None;
    }
}
