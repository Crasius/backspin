//! The video thread (crate doc, Threads): each frame of the capture through the pacer and the
//! conversion (`frame::convert`) into the hardware encoder (`frame::encode`), and what the
//! encoder finished into the ring and a running recording's feed.
//!
//! One thread, because each stage only hands work to the GPU and the next one needs its result
//! at once: a second thread would wake for every frame and share the device's one immediate
//! context with the first.
//!
//! - **A frame's packet is taken when the next frame comes.** The encoder works beside the
//!   thread, so with frames coming nothing waits for it, and a frame costs one wake. Its packet
//!   reaches the ring up to a frame period after the encoder finished it.
//! - **Without a frame** (a still picture, a minimised game, a stall) the thread wakes when the
//!   pacer closes its next slot (`FramePacer::next_close`), submits the repeat and waits for its
//!   packet, so no packet stays in the encoder for want of a next frame. A wait ends up to a
//!   millisecond late (at 60 fps, waits of 8.3 ms took 9.0 to 9.5 ms), which delays a repeat by as
//!   much and moves no stamp, so nothing here raises the system timer's resolution.
//! - **A cut and a recording's end** first take every frame the encoder was handed
//!   (`EncoderCommand::Drain`, `EncoderCommand::StopFeed`), so neither loses its last ones.
//! - **Commands** wake the thread ([`VideoStage::send`]).
//! - **Device loss** (`frame::encode`, Device loss). The thread abandons the encoder, drops what
//!   arrives, counted, and waits for its stop.
//! - **Stop.** The pacer's last slot is closed, the encoder drained into the route, and the
//!   recording's feed handed back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};

use crate::clock::SharedClock;
use crate::frame::convert::Conversion;
use crate::frame::encode::{DeviceLoss, EncodeParts, EncoderCommand, Encoding};
use crate::recording::feed::FeedProducer;

const PUBLISH_EVERY: TimeSpan = TimeSpan::from_secs(1);
/// Commands the thread may have waiting: a recording's start and stop, twice, and as many rate
/// controls; every wake empties the channel.
const COMMANDS: usize = 8;
/// The longest a cut waits for the encoder's last frames, our own number: a GPU a game keeps
/// busy finishes a frame within a few periods, and past that the clip ends that much earlier
/// instead of holding up the control thread.
const CUT_WAIT: Duration = Duration::from_millis(100);

/// The running video thread.
pub(crate) struct VideoStage {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Option<FeedProducer>>,
    commands: SyncSender<EncoderCommand>,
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
        Ok(Self { stop, thread, commands })
    }

    /// Hands `command` to the thread and wakes it; false when it takes none any more.
    pub(crate) fn send(&self, command: EncoderCommand) -> bool {
        let sent = self.commands.try_send(command).is_ok();
        self.thread.thread().unpark();
        sent
    }

    /// Waits until the frames the encoder was handed so far are in the ring, at most
    /// [`CUT_WAIT`].
    pub(crate) fn drain(&self) {
        let (done, drained) = mpsc::sync_channel(1);
        if self.send(EncoderCommand::Drain(done)) && drained.recv_timeout(CUT_WAIT).is_err() {
            tracing::warn!("the encoder's last frames were not done in time for a cut");
        }
    }

    /// Ends the thread (module doc, Stop); the recording's feed it held comes back.
    pub(crate) fn end(self) -> Option<FeedProducer> {
        self.stop.store(true, Ordering::Release);
        self.thread.thread().unpark();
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
            self.encoding.commands();
            if self.loss.removal().is_some() {
                self.encoding.device_lost(false);
                self.conversion.drop_arrivals();
                if self.stop.load(Ordering::Acquire) {
                    break;
                }
                // The next arrival, a command or the stop wakes it.
                thread::park();
                continue;
            }
            self.encoding.follow_size();
            while let Some(arrival) = self.conversion.next_arrival() {
                self.encoding.take_done();
                self.conversion.arrive(arrival, &mut |item| self.encoding.encode(item));
            }
            let mut now = self.clock.now();
            if self.conversion.next_close().is_some_and(|close| close <= now) {
                self.conversion.tick(now, &mut |item| self.encoding.encode(item));
                self.encoding.take_all();
                now = self.clock.now();
            }
            if now.since(published) >= PUBLISH_EVERY {
                published = now;
                self.conversion.publish();
                self.encoding.publish();
            }
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            let statistics = published + PUBLISH_EVERY;
            let due =
                self.conversion.next_close().map_or(statistics, |close| close.min(statistics));
            thread::park_timeout(until(due, now));
        }
        if self.loss.removal().is_none() {
            self.conversion.finish(&mut |item| self.encoding.encode(item));
        }
        self.conversion.publish();
        self.encoding.finish()
    }
}

/// The wait from `now` until `due`; none once it has passed.
fn until(due: Timestamp, now: Timestamp) -> Duration {
    let hns = u64::try_from(due.since(now).as_hns()).unwrap_or(0);
    Duration::from_nanos(hns.saturating_mul(100))
}
