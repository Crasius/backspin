//! The window thread's turn while input is kept (`crate::input`, submodule `drain`):
//! a wait that Raw Input does not end, a timer that does, and one read of the queue per tick.
//!
//! - **The wait** \[docs: `MsgWaitForMultipleObjectsEx`, `GetQueueStatus`\]: on the drain's
//!   timer and on every kind of queue input but `QS_RAWINPUT`, so a mouse report queues
//!   without waking the thread, and a hotkey, the mailbox, the poll's timer, the tray and a
//!   message Windows sends still wake it at once. Whether a tick or a waiting message ends
//!   the wait first when both are there is \[untested\]; a tick that came late spreads its
//!   reports over the longer time, so nothing is lost either way.
//! - **Messages** \[docs: `PeekMessageW`\]: one per turn, taken with a range below and a range
//!   above `WM_INPUT`, so the reports stay queued for the read; `WM_QUIT` comes "no matter which
//!   values you specify", and messages sent to the window are handled inside the call. The wait
//!   asks with `MWMO_INPUTAVAILABLE`, because one message was taken and others may wait
//!   ("does not return if there is unread input ... after the thread has called a function to
//!   check the queue, unless you use the `MWMO_INPUTAVAILABLE` flag"). The wait "can return
//!   even though no appropriate input is available": after a wake-up that found no message the
//!   next wait asks without the flag, so it sleeps until something new comes. Such wake-ups are
//!   counted in the session's line.
//! - **The rest** (`crate::input`, submodule `drain`): after some ticks without a report the
//!   timer stops and the wait listens for `QS_RAWINPUT` too. The report that ends it stays queued
//!   for the first tick of the timer that starts again.
//! - **The read**: every queued report through the [`RawQueue`] into the capture, which stamps
//!   it; what the bindings hear goes into the inbox like an event of the window procedure.
//!   Nothing here allocates: the batch and the queue's buffer were made when the first session
//!   asked for the drain. What was queued when the capture begins to keep input was typed before
//!   that, so the window has it read first ([`Drain::empty`]).
//! - **A `WM_INPUT` that is dispatched all the same** (the reports still queued when the
//!   drain stops) takes the window procedure's way as before.
//! - \[untested\] with a real mouse: that a queued report sets no wake bit but `QS_RAWINPUT`.
//!   If it did, every report would still wake the thread; the session's line then shows as many
//!   wake-ups without a message as reports.

use std::cell::{Cell, RefCell};
use std::io;
use std::time::Duration;

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, QS_RAWINPUT,
    QUEUE_STATUS_FLAGS, WM_INPUT, WM_QUIT,
};

use super::super::raw::binding_event;
use super::super::timer::PeriodTimer;
use super::{INPUT, now, queue_event};
use crate::input::{RawBatch, RawQueue, Rest};

/// What a turn of the loop brought.
pub(super) enum Turn {
    /// A tick or a message was handled, or nothing was there.
    Go,
    /// `WM_QUIT`: the loop is over.
    Quit,
    /// The wait or the read failed: the thread goes back to one message per report.
    Broken(io::Error),
}

/// What ended a wait.
enum Woke {
    Tick,
    Messages,
    Failed(io::Error),
}

/// The drain's timer, queue and batch (module doc); made when the first session asks for it.
pub(super) struct Drain {
    timer: PeriodTimer,
    queue: RefCell<Box<dyn RawQueue>>,
    batch: RefCell<RawBatch>,
    /// The last wake-up for a message found none (module doc, Messages).
    stale: Cell<bool>,
    /// The timer's period.
    every: Cell<Duration>,
    /// When the timer rests, and whether it does now (module doc, The rest).
    rest: RefCell<Rest>,
    resting: Cell<bool>,
}

impl Drain {
    pub(super) fn new(queue: Box<dyn RawQueue>) -> io::Result<Self> {
        let batch = RefCell::new(RawBatch::new(queue.capacity()));
        let timer = PeriodTimer::new()?;
        Ok(Self {
            timer,
            queue: RefCell::new(queue),
            batch,
            stale: Cell::new(false),
            every: Cell::new(Duration::ZERO),
            rest: RefCell::default(),
            resting: Cell::new(false),
        })
    }

    pub(super) fn start(&self, every: Duration) -> io::Result<()> {
        self.stale.set(false);
        self.every.set(every);
        self.resting.set(false);
        self.rest.borrow_mut().over();
        self.timer.start(every)
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        self.timer.stop()
    }

    /// Waits, then reads the queue at a tick or dispatches one message.
    pub(super) fn turn(&self) -> Turn {
        match self.wait() {
            Woke::Tick => self.tick().map_or_else(Turn::Broken, |()| Turn::Go),
            Woke::Messages if self.resting.get() && self.queue.borrow_mut().waits() => {
                self.end_rest().map_or_else(Turn::Broken, |()| Turn::Go)
            }
            Woke::Messages => {
                let Some(msg) = next_message() else {
                    self.stale.set(true);
                    INPUT.with_borrow_mut(|input| {
                        if let Some(input) = input {
                            input.woke_for_nothing();
                        }
                    });
                    return Turn::Go;
                };
                self.stale.set(false);
                if msg.message == WM_QUIT {
                    return Turn::Quit;
                }
                // SAFETY: `msg` was filled by PeekMessageW.
                unsafe { DispatchMessageW(&raw const msg) };
                Turn::Go
            }
            Woke::Failed(e) => Turn::Broken(e),
        }
    }

    fn wait(&self) -> Woke {
        let flags = if self.stale.get() {
            MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0)
        } else {
            MWMO_INPUTAVAILABLE
        };
        let left_out = if self.resting.get() { 0 } else { QS_RAWINPUT.0 };
        let mask = QUEUE_STATUS_FLAGS(QS_ALLINPUT.0 & !left_out);
        let handles = [self.timer.handle()];
        // SAFETY: the timer's handle lives as long as `self`; the array outlives the call.
        let woke = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, mask, flags) };
        if woke == WAIT_OBJECT_0 {
            Woke::Tick
        } else if woke.0 == WAIT_OBJECT_0.0 + 1 {
            Woke::Messages
        } else {
            Woke::Failed(io::Error::last_os_error())
        }
    }

    /// Reads the queue, and rests once some reads in a row brought nothing.
    fn tick(&self) -> io::Result<()> {
        let brought = self.read()?;
        if self.rest.borrow_mut().drained(brought) && !self.resting.replace(true) {
            self.timer.stop()?;
        }
        Ok(())
    }

    /// The timer runs again for the report that waits (module doc, The rest).
    fn end_rest(&self) -> io::Result<()> {
        INPUT.with_borrow_mut(|input| {
            if let Some(input) = input {
                input.woke(now());
            }
        });
        self.start(self.every.get())
    }

    #[cfg(test)]
    pub(super) fn refuse_timer(&self) {
        self.timer.refuse_start();
    }

    /// Reads what is queued before the capture begins to keep input (module doc, The read).
    pub(super) fn empty(&self) -> io::Result<()> {
        self.read().map(drop)
    }

    /// Reads every queued report into the capture (module doc, The read); how many there were.
    fn read(&self) -> io::Result<usize> {
        let (mut queue, mut batch) = (self.queue.borrow_mut(), self.batch.borrow_mut());
        let mut brought = 0;
        loop {
            batch.clear();
            let more = queue.read(&mut batch)?;
            let at = now();
            brought += batch.reports().len();
            INPUT.with_borrow_mut(|input| {
                let Some(input) = input else { return };
                input.drained(at, batch.reports(), |at, report| {
                    if let Some(event) = binding_event(at, report) {
                        queue_event(event);
                    }
                });
            });
            if !more {
                return Ok(brought);
            }
        }
    }
}

/// Takes the next message that is not a `WM_INPUT` off the queue, if one waits.
fn next_message() -> Option<MSG> {
    let mut msg = MSG::default();
    for (min, max) in [(0, WM_INPUT - 1), (WM_INPUT + 1, u32::MAX)] {
        // SAFETY: `msg` is a writable local; the filter takes every window of the thread.
        if unsafe { PeekMessageW(&raw mut msg, None, min, max, PM_REMOVE) }.as_bool() {
            return Some(msg);
        }
    }
    None
}
