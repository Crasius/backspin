//! The press depth of a keyboard with analog keys, read on a thread of its own, `bsp-analog`
//! (rule `anticheat`, AC-03).
//!
//! - **What is read.** The keyboard's own vendor-defined HID collection, the one its maker's
//!   configurator reads, opened for reading only. Nothing is ever sent to a keyboard: [`HidApi`]
//!   has no call that writes, the Win32 side asks for `GENERIC_READ` alone
//!   (`crate::platform`, hid), and repo-lint RL016 denies the HID write calls. The key
//!   collection stays Windows' own, and no handle is to the game. A board that gives its depth
//!   only when asked is named in the settings and never opened.
//! - **When.** A handle is open exactly while a session records the press depth
//!   (`bsp_input::Capture::wants_depth`: "Record input" and "Record press depth" on, a capture
//!   set that is not empty) and a supported keyboard is there. The control thread says so
//!   through [`Analog::record`], with what it tells the window thread. Outside such a session
//!   the thread sleeps in its wait and holds no keyboard handle.
//! - **What is kept.** Every input report gets a stamp of the recording clock (PL-04; a HID
//!   report carries no time): the moment the thread woke for it, or, for the reports one drain
//!   brought, a stamp spread over the time since the drain before (The drain, below). It is
//!   handed to the input log's depth writer
//!   (`bsp_input::DepthWriter`), which decodes it and keeps the keys of the capture set, only
//!   while the game is in front and the typing guard does not hold: the log's gate, which the
//!   window thread sets (`bsp_input::log`, module `depth`). A key pressed a little tells the window
//!   thread nothing, so this thread asks itself, after each wait that brought reports, whether the
//!   game has been in front since the driver last held none (`crate::input::Front`,
//!   [`Reports::is_all`]). The log is made once at the
//!   recorder's start with its depth ring, so a keyboard plugged in later is read from the
//!   next arrival on; a recorder without such a keyboard pays the ring's 276 KB for a
//!   two-minute buffer and nothing else.
//! - **One keyboard.** The first supported one of the enumeration, Wooting's interface 2
//!   before its interface 1 (submodule `board`). A second one is named and not read.
//! - **Arrival and loss.** The thread looks for keyboards when it starts, when a session
//!   starts, when the app asks ([`Analog::find`]) and when Windows says the devices changed
//!   (`WM_DEVICECHANGE` on the recorder's window, passed on by the control thread). A read
//!   error is the loss: every key goes to rest in the track, the handle closes, and the next
//!   arrival opens it again; the thread never tries again by itself, so a device that keeps
//!   failing costs no loop.
//! - **The drain (`crate::input`, submodule `drain`).** A keyboard at rest costs
//!   nothing: the thread sleeps until a report comes, and that report is stamped as it comes.
//!   From then on the thread wakes once per [`DRAIN_PERIOD`](crate::input::DRAIN_PERIOD) and
//!   takes every report the HID driver holds for its handle ([`Reports`]), until a period
//!   brings none and it sleeps again. So the wake-ups are bounded by the period, not by the
//!   keyboard's report rate, and a stamp is late or early by less than one period.
//! - **Cost (PL-01, PL-03).** No wake-up without a report, and at most one per period with
//!   them. A report is one decode and one push under the depth ring's
//!   mutex; nothing allocates after the handle is open (`tests/steady_state.rs`). The thread
//!   is no pipeline thread and runs below normal priority: in the recorder's below-normal
//!   priority class (`bsp_process`), at the window thread's level, so a depth and the key
//!   press it belongs to are stamped by threads that are scheduled alike.
//! - **The states** the app shows under "Record press depth" ([`bsp_model::control::AnalogState`])
//!   go to the control thread whenever the list changes (submodule `reader`, States).
//! - **The session's numbers.** When a session's depth recording ends, the thread writes one
//!   line to the log file ([`DepthSummary`]): the keyboard's reports and the gaps between them,
//!   the depth samples the log took and the thread's own CPU time. Counts and times only.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_input::analog::HidId;
use bsp_input::{DepthWriter, LogReader};
use bsp_model::control::AnalogKeyboard;
use bsp_model::time::Clock;
use tracing::{info, warn};

use crate::input::Front;
use crate::platform;
use crate::queue::{ControlMsg, ControlQueue};

mod board;
mod reader;
mod session;

pub use reader::Reader;
pub use session::DepthSummary;

/// One HID collection of the enumeration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    /// The device interface path Windows names the collection by.
    pub path: String,
    pub id: HidId,
    /// The device's own product string; empty when it has none.
    pub name: String,
    /// The ids of the input reports the collection declares; 0 for reports without an id.
    pub input_reports: Vec<u8>,
    /// The bytes of its longest input report, the report id's byte included.
    pub report_len: usize,
}

/// Why a collection was not opened.
#[derive(Debug)]
pub enum OpenError {
    /// Another program holds it without sharing it.
    Held,
    Failed(io::Error),
}

/// The most reports one wait brings (ours): what the HID driver holds for a handle at most.
pub const READ_REPORTS: usize = 512;

/// The input reports one wait brought, oldest first; made once when the keyboard is opened
/// (RS-ENG-03: a wait takes at most [`READ_REPORTS`] and leaves the rest to the driver for the
/// next one).
#[derive(Debug)]
pub struct Reports {
    /// The bytes of one slot: the collection's longest input report.
    stride: usize,
    bytes: Box<[u8]>,
    /// The bytes each held report has.
    lens: Box<[usize]>,
    count: usize,
    is_all: bool,
}

impl Reports {
    /// Room for `capacity` reports of at most `report_len` bytes.
    pub fn new(report_len: usize, capacity: usize) -> Self {
        let stride = report_len.max(1);
        Self {
            stride,
            bytes: vec![0; stride * capacity].into_boxed_slice(),
            lens: vec![0; capacity].into_boxed_slice(),
            count: 0,
            is_all: false,
        }
    }

    pub const fn clear(&mut self) {
        self.count = 0;
        self.is_all = false;
    }

    /// The driver held no report beyond these.
    pub const fn complete(&mut self) {
        self.is_all = true;
    }

    /// Whether every report that had come is here: one that a later wait brings came after them.
    pub const fn is_all(&self) -> bool {
        self.is_all
    }

    /// Adds a copy of `report`, cut to the slot's length; false when there is no room and the
    /// report was not taken.
    pub fn push(&mut self, report: &[u8]) -> bool {
        let from = self.count * self.stride;
        let (Some(slot), Some(len)) =
            (self.bytes.get_mut(from..from + self.stride), self.lens.get_mut(self.count))
        else {
            return false;
        };
        *len = slot.iter_mut().zip(report).map(|(to, byte)| *to = *byte).count();
        self.count += 1;
        true
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub const fn is_full(&self) -> bool {
        self.count == self.lens.len()
    }

    /// The reports, oldest first, each with its id (0 for a device without ids) first.
    pub fn iter(&self) -> impl Iterator<Item = &[u8]> {
        let slots = self.bytes.chunks_exact(self.stride).zip(&self.lens).take(self.count);
        slots.map(|(slot, len)| slot.get(..*len).unwrap_or(slot))
    }
}

/// What ended a wait.
#[derive(Debug)]
pub enum Wait {
    /// One or more input reports are in the wait's [`Reports`].
    Reports,
    /// Somebody asked for the thread ([`Asked`]).
    Woken,
    /// The read failed: the keyboard is gone.
    Lost(io::Error),
}

/// The HID calls the thread makes: Windows in the recorder (`crate::platform`, hid), a fake in
/// the tests. There is no call that writes to a device, and none shall be added (AC-03).
pub trait HidApi {
    /// A collection opened for reading its input reports; dropping it closes the handle.
    type Device;

    /// Every present HID collection whose ids `wanted` accepts.
    fn collections(&mut self, wanted: &dyn Fn(HidId) -> bool) -> Vec<Collection>;

    /// Opens `collection` for reading only, shared with every other program.
    fn open(&mut self, collection: &Collection) -> Result<Self::Device, OpenError>;

    /// Waits, without a timeout, for input reports of the open device (put into its
    /// [`Reports`], which the call empties first) or for a wake-up; without a device for the
    /// wake-up alone. A keyboard at rest ends no wait (module doc, The drain).
    fn wait(&mut self, open: Option<(&mut Self::Device, &mut Reports)>) -> Wait;
}

/// What the other threads ask of `bsp-analog`; a wake-up follows each change.
#[derive(Debug, Default)]
pub struct Asked {
    depth: AtomicBool,
    find: AtomicBool,
    quit: AtomicBool,
}

impl Asked {
    /// Whether a session records the press depth from now on.
    pub fn record(&self, depth: bool) {
        self.depth.store(depth, Ordering::Release);
    }

    /// Look for keyboards again.
    pub fn find(&self) {
        self.find.store(true, Ordering::Release);
    }

    /// End the thread.
    pub fn quit(&self) {
        self.quit.store(true, Ordering::Release);
    }

    fn depth(&self) -> bool {
        self.depth.load(Ordering::Acquire)
    }

    fn take_find(&self) -> bool {
        self.find.swap(false, Ordering::AcqRel)
    }

    fn quits(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }
}

/// Takes the keyboards whenever the list changed; `false` when it could not be passed on, so
/// the next change sends it again.
pub type Tell = Box<dyn FnMut(&[AnalogKeyboard]) -> bool + Send>;

/// What a [`Reader`] works with beside its [`HidApi`].
pub struct Parts {
    /// Stamps the reports when a wait brings them.
    pub clock: Arc<dyn Clock>,
    /// The input log's depth writer.
    pub depth: DepthWriter,
    /// The same log's reader, for its counters and whether the depth is live.
    pub log: LogReader,
    pub front: Arc<Front>,
    pub asked: Arc<Asked>,
    pub tell: Tell,
    /// Takes the summary of a session's depth recording when it ends.
    pub ended: Box<dyn FnMut(&DepthSummary) + Send>,
    /// The CPU time the calling thread has used; read when a session starts and ends.
    pub thread_cpu: Box<dyn Fn() -> Duration + Send>,
}

/// The running `bsp-analog` thread (module doc); dropping it ends and joins the thread.
pub struct Analog {
    asked: Arc<Asked>,
    wake: Box<dyn Fn() + Send + Sync>,
    thread: Option<JoinHandle<()>>,
}

impl Analog {
    /// Starts the thread over Windows' HID calls. `depth` and `log` are the two sides of the
    /// input log made with its depth ring, `front` whose input it keeps; the keyboards go to
    /// `queue` as [`ControlMsg::AnalogKeyboards`].
    pub fn start(
        (depth, log): (DepthWriter, LogReader),
        front: Arc<Front>,
        clock: Arc<dyn Clock>,
        queue: ControlQueue,
    ) -> io::Result<Self> {
        let api = platform::WinHid::new()?;
        let wake = Box::new(api.waker());
        let asked = Arc::new(Asked::default());
        let tell = move |keyboards: &[AnalogKeyboard]| {
            queue.push(ControlMsg::AnalogKeyboards(keyboards.to_vec())).is_ok()
        };
        let parts = Parts {
            clock,
            depth,
            log,
            front,
            asked,
            tell: Box::new(tell),
            ended: Box::new(|summary| info!("press depth recording ended after {summary}")),
            thread_cpu: Box::new(platform::thread_cpu),
        };
        Self::start_with(api, wake, parts)
    }

    /// [`Self::start`] over any [`HidApi`]; `wake` ends its wait with [`Wait::Woken`].
    fn start_with<A: HidApi + Send + 'static>(
        api: A,
        wake: Box<dyn Fn() + Send + Sync>,
        parts: Parts,
    ) -> io::Result<Self> {
        let asked = Arc::clone(&parts.asked);
        let thread = thread::Builder::new()
            .name("bsp-analog".to_owned())
            .spawn(move || Reader::new(api, parts).run())?;
        Ok(Self { asked, wake, thread: Some(thread) })
    }

    /// Whether a session records the press depth from now on (module doc, When).
    pub fn record(&self, depth: bool) {
        self.asked.record(depth);
        (self.wake)();
    }

    /// Looks for keyboards again; the list goes to the control thread when it changed.
    pub fn find(&self) {
        self.asked.find();
        (self.wake)();
    }
}

impl Drop for Analog {
    fn drop(&mut self) {
        self.asked.quit();
        (self.wake)();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("the bsp-analog thread panicked");
        }
    }
}

#[cfg(test)]
#[path = "analog_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "analog_tests.rs"]
mod tests;
