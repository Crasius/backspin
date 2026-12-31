//! The decode thread: one per open clip, the only place that touches the file (RS-DONT-06).
//!
//! Video decodes on the GPU's own decoder and nowhere else (`bsp_decode`): on the process's
//! adapter, or the [`bsp_decode::Gpu`] the caller names (tests). A clip the GPU does not take fails
//! its open with the refusal's sentence.
//!
//! It opens the clip from its [`ClipSource`] (a file, or a byte source the app built: `clip`),
//! describes it to the UI, decodes the poster frame and then follows the UI's
//! commands: show a frame (paused, or playing backwards), play from a frame, pause. Video and
//! sound decode here together: the video's decode runs on the GPU, AAC is cheap, and one thread
//! keeps one owner per decoder. Faster than normal play it decodes as fast as the UI's due queue takes frames and
//! leaves the sound alone (silent); playing backwards is a series of shows the UI asks for.
//!
//! - **Commands** (UI to thread) go through an unbounded channel; the UI sends one per action of
//!   the user, and the thread drains them all before it works, so a burst of seeks while scrubbing
//!   costs one decode: the last one wins. Every command carries the UI's generation; a frame of an
//!   older one is dropped on arrival.
//! - **Outputs** (thread to UI) go through a bounded channel of [`OUTPUTS`]. When it is full the
//!   thread holds one output back, stops decoding and wakes the UI, which drains the channel every
//!   frame it draws; nothing is dropped. While playing the thread decodes at most [`LEAD`] frames
//!   ahead of what the UI took off its due queue ([`Progress::pending`]), so the queue and the
//!   memory stay bounded however slow the UI is.
//! - **Waking.** The thread parks when it has nothing to do. The UI unparks it with every command
//!   and after it took outputs or frames, the output stream's error handler unparks it for a
//!   reopen, and the output unparks it when the sound has work for it: a segment taken on, rings to
//!   top up (`audio::mixer`, The decode thread's wake). It wakes the UI (`Wake`) only for a result
//!   the UI waits for: the clip opened or failed, the frame a seek asked for, the first frame of a
//!   play, a full output channel, a sound that ended or whose device failed: from then on the
//!   player's clock goes on without it. With the feature `test-support` it wakes for every output it
//!   sends: a test that drives the clock has no timer that draws a played frame when it is due, so
//!   a frame that comes after its time wakes the test instead (`worker::awaited`).
//! - **Closing.** Dropping the handle drops the command channel and unparks the thread; it notices
//!   between two samples and returns, dropping the file, the decoders, the device stream and the
//!   rings (UM-02). The handle does not join: an exact seek in a long GOP takes a few frames'
//!   decode time to notice, and the UI never waits for it.

mod clip;
pub use clip::{ClipSource, FileBytes};
pub(crate) mod reel;
mod sound;
mod track;
mod video;
mod worker;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::Thread;

use bsp_decode::Gpu;
use bsp_model::time::{Clock, TimeSpan};

use crate::audio::shared::Shared;
use crate::render::Picture;
use crate::share::Share;
use crate::state::{ClipInfo, FailReason};

/// Frames decoded ahead of the UI's due queue while playing. Our budget: four frames hide the
/// decoder's jitter and cost 22 MB at 1440p.
///
/// The thread wakes for each frame that leaves the queue. Four at a wake cost less of the processor, 15.5
/// in place of 21.5 ms a second at AV1 1440p144. But a card runs what one device asks for in order: the
/// frames' copies wait for their decoding, and behind them the picture that is due and the page. So 53 of
/// 3,371 pictures came late, and a page that draws without a pause got 200 frames a second in place of 233.
pub(crate) const LEAD: usize = 4;
/// Frames before a paused exact seek's target kept for stepping back. Our budget.
pub(crate) const BEHIND: usize = 6;
/// Frames after it decoded for stepping forward. Our budget.
pub(crate) const AHEAD: usize = 3;
/// The UI's step ring: the target and its neighbours.
pub(crate) const RING: usize = BEHIND + AHEAD + 1;
/// Outputs in flight to the UI. Each frame among them is a picture held beside those of the ring, and the
/// player takes them as soon as the channel is full, so a seek is as fast with 4 as with 16 \[measured\].
const OUTPUTS: usize = 4;
/// Frames of a clip's decoder held at once at most: a full output channel, the step ring, one frame
/// each on this thread, on its way to the film and there, and one to spare. A play holds fewer: its
/// lead, the ring's three later frames and those on their way. It bounds the textures the decoder makes
/// as they are needed (`bsp_gpu::PictureArray`), 100 MB at 1440p and 265 MB in 4:4:4; a play from the
/// start makes nine.
pub(crate) const POOL_FRAMES: usize = OUTPUTS + RING + 4;
// No clip opens with more.
const _: () = assert!(POOL_FRAMES <= bsp_gpu::MAX_SLOTS);

/// How the clip's sound reaches the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// The default output device, opened at the first play.
    Device,
    /// No sound: the library's hover preview, tests, headless use. The clip plays on the wall
    /// clock of the injected `Clock`.
    Off,
    /// The sound decodes and leads the clock as with a device, but a thread takes the mix at the
    /// injected clock's pace and nobody hears it (`audio::device`, The null output): tests of
    /// the sound path.
    #[cfg(feature = "test-support")]
    Null,
}

/// Wakes the UI: `ctx.request_repaint()` in the app.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) enum Command {
    /// Paused, or playing backwards: show sample `target`; `exact` also decodes its stepping
    /// neighbours.
    Show { generation: u64, target: usize, exact: bool },
    /// Play the video from sample `from`, as fast as the UI takes it, or none for a player that rests; at
    /// normal play the sound too.
    Play { generation: u64, from: Option<usize>, sound: Option<SoundFrom> },
    /// Stop decoding ahead.
    Pause,
    /// Let go of the decoder and its graphics device until the next show or play.
    Rest,
}

/// Where the sound of a play starts: at `at`, as segment `epoch`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SoundFrom {
    pub at: TimeSpan,
    pub epoch: u64,
}

pub(crate) enum Output {
    Opened(Box<Opened>),
    Failed(FailReason),
    /// The decoder's graphics device is gone, or none can be had at the moment. The decoder is too; the
    /// clip is not, and the next show or play opens another one.
    CardGone,
    Frame(Delivered),
}

pub(crate) struct Opened {
    pub clip: ClipInfo,
    /// The sound's shared state; `None` without sound.
    pub audio: Option<Arc<Shared>>,
}

pub(crate) struct Delivered {
    pub generation: u64,
    pub index: usize,
    pub role: Role,
    pub picture: Picture,
}

/// What a delivered frame is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// The frame a paused seek asked for.
    Shown,
    /// A paused frame's neighbour, for stepping.
    Neighbour,
    /// A frame to play at its time.
    Play,
}

/// What the UI tells the running thread without a command.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    /// The playback position, for dropping late frames and catching up.
    position_hns: AtomicI64,
    /// Play frames sent and not yet off the UI's due queue.
    pending: AtomicUsize,
    /// No played frame waits for its time: the next one is waited for.
    is_hungry: AtomicBool,
    /// Frames of a play the decoder worked on, whether or not they went to the UI.
    decoded: AtomicU64,
}

impl Progress {
    pub(crate) fn set_position(&self, at: TimeSpan) {
        self.position_hns.store(at.as_hns(), Ordering::Relaxed);
    }

    pub(crate) fn position(&self) -> TimeSpan {
        TimeSpan::from_hns(self.position_hns.load(Ordering::Relaxed))
    }

    /// Says whether a played frame is waited for. It is before the last look into the channel and until
    /// one is queued, so none slips past a player that goes to sleep.
    pub(crate) fn set_hungry(&self, is_hungry: bool) {
        self.is_hungry.store(is_hungry, Ordering::SeqCst);
    }

    fn is_hungry(&self) -> bool {
        self.is_hungry.load(Ordering::SeqCst)
    }

    pub(crate) fn pending(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }

    fn restart(&self) {
        self.pending.store(0, Ordering::Release);
    }

    fn has_decoded(&self) {
        self.decoded.fetch_add(1, Ordering::Relaxed);
    }

    /// How many frames of a play were decoded since the last call.
    pub(crate) fn take_decoded(&self) -> u64 {
        self.decoded.swap(0, Ordering::Relaxed)
    }

    fn sent(&self) {
        self.pending.fetch_add(1, Ordering::AcqRel);
    }

    /// The UI took a play frame off its due queue.
    pub(crate) fn released(&self) {
        let release = |pending: usize| Some(pending.saturating_sub(1));
        let _always_some = self.pending.try_update(Ordering::AcqRel, Ordering::Acquire, release);
    }
}

/// Decode threads alive in this process: a test that measures what a closed player gives back
/// waits for none to run (`test_support::decoders_ended`).
#[cfg(feature = "test-support")]
pub(crate) mod alive {
    use std::sync::{Condvar, Mutex, PoisonError};

    static COUNT: Mutex<usize> = Mutex::new(0);
    static ENDED: Condvar = Condvar::new();

    /// One decode thread, counted from its spawn until its last own value is dropped.
    pub(crate) struct Counted;

    impl Counted {
        pub(crate) fn start() -> Self {
            *COUNT.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            Self
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            let mut count = COUNT.lock().unwrap_or_else(PoisonError::into_inner);
            *count = count.saturating_sub(1);
            ENDED.notify_all();
        }
    }

    /// Blocks until no decode thread runs.
    pub(crate) fn wait_none() {
        let count = COUNT.lock().unwrap_or_else(PoisonError::into_inner);
        drop(ENDED.wait_while(count, |count| *count > 0));
    }
}

/// The UI's handle on one decode thread.
pub(crate) struct DecodeThread {
    /// `None` only inside `drop`.
    commands: Option<Sender<Command>>,
    outputs: Receiver<Output>,
    thread: Thread,
    progress: Arc<Progress>,
}

impl DecodeThread {
    pub(crate) fn spawn(
        clip: ClipSource,
        sound: Sound,
        (gpu, share): (Option<Gpu>, Share),
        clock: Arc<dyn Clock>,
        wake: Wake,
    ) -> io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let (outbox, outputs) = mpsc::sync_channel(OUTPUTS);
        let progress = Arc::new(Progress::default());
        let shared = Arc::clone(&progress);
        #[cfg(feature = "test-support")]
        let counted = alive::Counted::start();
        let handle =
            std::thread::Builder::new().name("player-decode".to_owned()).spawn(move || {
                // Declared first, so it counts out after the thread's own values are dropped.
                #[cfg(feature = "test-support")]
                let _counted_out_last = counted;
                let start = worker::Start { clip, sound, gpu, share, clock, wake };
                worker::run(start, inbox, outbox, &shared);
            })?;
        Ok(Self { commands: Some(commands), outputs, thread: handle.thread().clone(), progress })
    }

    /// A handle without a thread whose commands go to the returned receiver (player tests).
    #[cfg(test)]
    pub(crate) fn detached() -> (Self, Receiver<Command>) {
        let (commands, inbox) = mpsc::channel();
        let (_no_outputs, outputs) = mpsc::sync_channel(OUTPUTS);
        let thread = std::thread::current();
        let handle = Self { commands: Some(commands), outputs, thread, progress: Arc::default() };
        (handle, inbox)
    }

    pub(crate) fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            // The thread ends only on a disconnect or a failed open; then nothing waits for it.
            let _thread_gone = commands.send(command).is_err();
        }
        self.thread.unpark();
    }

    /// The next output, if one arrived.
    pub(crate) fn try_recv(&self) -> Option<Output> {
        self.outputs.try_recv().ok()
    }

    pub(crate) fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Lets the thread go on after the UI made room (it took outputs or frames).
    pub(crate) fn unpark(&self) {
        self.thread.unpark();
    }
}

impl Drop for DecodeThread {
    fn drop(&mut self) {
        // Disconnect first, so the woken thread sees the channel closed.
        drop(self.commands.take());
        self.thread.unpark();
    }
}
