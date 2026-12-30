//! The video thread (crate doc, Threads): each frame of the capture through the pacer and the
//! conversion (`frame::convert`) into the hardware encoder (`frame::encode`), and what the
//! encoder finished into the ring and a running recording's feed.
//!
//! One thread, because each stage only hands work to the GPU and the next one needs its result
//! at once: a second thread would wake for every frame and share the device's one immediate
//! context with the first.
//!
//! - **A frame's packet is taken when the encoder gets the next frame.** The encoder works beside
//!   the thread, so with frames coming nothing waits for it, and a frame costs one wake. Its packet
//!   reaches the ring up to a frame period after the encoder finished it.
//! - **Without a frame** (a still picture, a minimised game, a stall) the thread wakes when a
//!   packet is overdue (`Encoding::overdue`, a period and a half after its frame) and takes it, and
//!   when the pacer closes its next slot (`FramePacer::next_close`), 62.5 ms after its frame at
//!   60 fps, for the repeat. So no packet stays in the encoder for want of a next frame. A wait
//!   ends up to a millisecond late (at 60 fps, waits of 8.3 ms took 9.0 to 9.5 ms), which delays a
//!   repeat by as much and moves no stamp, so nothing here raises the system timer's resolution.
//! - **The captured surfaces** the card still reads go back at every wake. Before the thread sleeps
//!   the card has the work they wait for, whether or not an encoder took a frame, and while some are
//!   out the thread wakes after a period and a half for them too (`Conversion::look_again`): the
//!   capture may wait for the last one before it hands on another frame (`bsp_capture`, `pool`).
//! - **One round** takes the frames that wait, at most as many as the hand-over holds, then closes
//!   the slot that is due, then takes the commands: frames that come faster than they are encoded
//!   hold up neither a cut nor a repeat, and a frame captured before a command comes before it.
//! - **Boundaries.** A recording's start and end and a cut take effect behind the last frame the
//!   encoder took (`frame::encode`, Boundaries), so none loses its last frames or gets another's.
//!   While one waits for the encoder, or a packet is overdue, the thread goes round without
//!   parking and waits for the encoder, up to a period at a time.
//! - **Commands** wake the thread ([`VideoStage::send`]). None is lost, and the control thread
//!   never waits for a place (`crate::frame::outbox`); the thread takes what came before its stop.
//! - **Device loss** (`frame::encode`, Device loss). The thread abandons the encoder, drops what
//!   arrives, counted, and waits for its stop.
//! - **Stop** ([`VideoStage::stop`], then [`VideoStage::end`]). The capture hands on nothing more by
//!   then (`control::live`, An end). What it brought before goes its whole way with the recording's
//!   feed still attached: every frame that waits through the pacer, whose last slot is closed, and
//!   the encoder, which is drained into the route. Then every surface goes back once the card has
//!   read it, and the feed is handed back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};

use crate::clock::SharedClock;
use crate::frame::capture::CAPTURE_DEPTH;
use crate::frame::convert::Conversion;
use crate::frame::encode::{DeviceLoss, EncodeParts, EncoderCommand, Encoding};
use crate::frame::outbox::Outbox;
use crate::recording::feed::FeedProducer;

const PUBLISH_EVERY: TimeSpan = TimeSpan::from_secs(1);
/// Commands the thread may have waiting: a recording's start and stop, twice, and as many rate
/// controls; every wake empties the channel.
const COMMANDS: usize = 8;

/// The running video thread.
pub(crate) struct VideoStage {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Option<FeedProducer>>,
    commands: Outbox<EncoderCommand>,
}

impl VideoStage {
    /// Starts the thread on `conversion` and the encoder `encoder` builds the parts of from the
    /// commands' receiver.
    pub(crate) fn spawn(
        conversion: Conversion,
        encoder: impl FnOnce(mpsc::Receiver<EncoderCommand>) -> EncodeParts,
    ) -> Result<Self, String> {
        let (commands, receiver) = mpsc::sync_channel(COMMANDS);
        let stop = Arc::new(AtomicBool::new(false));
        let parts = encoder(receiver);
        let (clock, loss) = (parts.clock.clone(), Arc::clone(&parts.loss));
        let stopped = Arc::clone(&stop);
        // The encoder is not `Send`, so it opens on the thread (`Encoding::encode`).
        let thread = thread::Builder::new()
            .name("bsp-engine video".to_owned())
            .spawn(move || {
                let encoding = Encoding::new(parts);
                VideoThread { conversion, encoding, clock, loss, stop: stopped }.run()
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, thread, commands: Outbox::new(commands) })
    }

    /// Hands `command` to the thread and wakes it (module doc, Commands); false when the thread
    /// is gone.
    pub(crate) fn send(&self, command: EncoderCommand) -> bool {
        let sent = self.commands.send(command);
        self.thread.thread().unpark();
        sent
    }

    /// Hands on the commands that found no place before (module doc, Commands).
    pub(crate) fn flush(&self) {
        if !self.commands.flush() {
            tracing::error!("the video thread is gone with the commands that waited for it");
        }
    }

    /// The thread ends once it is through with what came (module doc, Stop); waits for nothing but
    /// a place for its commands.
    pub(crate) fn stop(&self) {
        self.commands.finish();
        self.stop.store(true, Ordering::Release);
        self.thread.thread().unpark();
    }

    /// Whether the thread was told to end, for a test that holds it until then.
    #[cfg(test)]
    pub(crate) fn told(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// Waits for the thread's end (module doc, Stop); the recording's feed it held comes back.
    pub(crate) fn end(self) -> Option<FeedProducer> {
        self.stop();
        let ended = self.thread.join();
        if ended.is_err() {
            tracing::error!("the video thread panicked");
        }
        ended.ok().flatten()
    }
}

struct VideoThread {
    conversion: Conversion,
    encoding: Encoding,
    clock: SharedClock,
    loss: Arc<DeviceLoss>,
    stop: Arc<AtomicBool>,
}

impl VideoThread {
    fn run(mut self) -> Option<FeedProducer> {
        self.conversion.register();
        let mut published = self.clock.now();
        loop {
            let lost = self.loss.removal().is_some();
            if lost {
                self.encoding.device_lost(false);
                self.conversion.drop_arrivals();
            } else {
                let _more_may_wait = self.frames();
            }
            self.encoding.commands();
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            if lost {
                // The next arrival, a command or the stop wakes it.
                thread::park();
                continue;
            }
            self.encoding.follow_size();
            let now = self.clock.now();
            if now.since(published) >= PUBLISH_EVERY {
                published = now;
                self.conversion.publish();
                self.encoding.publish();
            }
            if self.encoding.owes(now) {
                self.encoding.take_owed();
                continue;
            }
            let look = self.conversion.look_again(now);
            let dues = [self.conversion.next_close(), self.encoding.overdue(), look];
            let statistics = published + PUBLISH_EVERY;
            let due = dues.into_iter().flatten().fold(statistics, Timestamp::min);
            thread::park_timeout(until(due, now));
        }
        // What came and what was sent before the stop; the loop may have looked just before both.
        while self.loss.removal().is_none() && self.frames() {}
        self.encoding.commands();
        if self.loss.removal().is_none() {
            self.conversion.finish(&mut |item| self.encoding.encode(item));
        }
        self.conversion.publish();
        let feed = self.encoding.finish();
        self.conversion.end();
        feed
    }

    /// The frames of one round (module doc): the ones that wait, then the slot that is due; whether
    /// more may wait.
    fn frames(&mut self) -> bool {
        self.conversion.give_back();
        let mut taken = 0;
        while taken < CAPTURE_DEPTH
            && let Some(arrival) = self.conversion.next_arrival()
        {
            self.conversion.arrive(arrival, &mut |item| self.encoding.encode(item));
            taken += 1;
        }
        let now = self.clock.now();
        if self.conversion.next_close().is_some_and(|close| close <= now) {
            self.conversion.tick(now, &mut |item| self.encoding.encode(item));
        }
        taken == CAPTURE_DEPTH
    }
}

/// The wait from `now` until `due`; none once it has passed.
fn until(due: Timestamp, now: Timestamp) -> Duration {
    let hns = u64::try_from(due.since(now).as_hns()).unwrap_or(0);
    Duration::from_nanos(hns.saturating_mul(100))
}
