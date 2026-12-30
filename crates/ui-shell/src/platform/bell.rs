//! What a player's thread and the window's sleep on ([`Bell`]): until a time, until another thread
//! rings, or until the desktop took the last picture. The time is exact to a fraction of a millisecond;
//! the standard library's waits end with the system's timer, up to 16 ms late, which is two pictures at
//! 144 a second.
//!
//! The window's thread sleeps here rather than in winit's loop because a ring costs both sides less than
//! a message to the window, a third of what a playhead that moves had cost.
#![expect(unsafe_code, reason = "Windows events, a timer and the wait for them")]

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, INFINITE,
    SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
};
use windows::core::Owned;

use crate::error::{CallContext as _, DrawError};

/// What ended a sleep of the window's thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Woke {
    Rang(Rang),
    /// The window has a message to take.
    Message,
}

/// What ended a sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rang {
    /// Another thread rang, before the sleep or during it.
    Bell,
    /// The desktop takes another picture.
    Slot,
    /// The time was up.
    Late,
}

/// One sleeper's; anybody rings.
pub struct Bell {
    rung: Owned<HANDLE>,
    timer: Owned<HANDLE>,
}

// SAFETY: two handles of the process, which every call takes from any thread.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

impl Rang {
    fn of(woke: WAIT_EVENT) -> Self {
        match woke.0.wrapping_sub(WAIT_OBJECT_0.0) {
            0 => Self::Bell,
            2 => Self::Slot,
            // The timer, or a wait that failed, which must not become a sleep without end.
            _ => Self::Late,
        }
    }
}

/// The handles to wait for: the last only with a slot.
fn some_of(all: &[HANDLE; 3], slot: Option<HANDLE>) -> &[HANDLE] {
    if slot.is_some() { all } else { &all[..2] }
}

impl Bell {
    /// # Errors
    ///
    /// Windows has no event or no timer to give.
    pub fn new() -> Result<Self, DrawError> {
        // SAFETY: an event of ours without a name, reset by the wait it ends; the call gives a handle
        // to close.
        let rung = unsafe { CreateEventW(None, false, false, None) }.context("CreateEventW")?;
        // SAFETY: as above.
        let rung = unsafe { Owned::new(rung) };
        let (kind, access) = (CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0);
        // SAFETY: a timer of ours without a name, reset by the wait it ends.
        let timer = unsafe { CreateWaitableTimerExW(None, None, kind, access) };
        // SAFETY: as for the event.
        let timer = unsafe { Owned::new(timer.context("CreateWaitableTimerExW")?) };
        Ok(Self { rung, timer })
    }

    pub fn ring(&self) {
        // SAFETY: a live event of ours.
        if let Err(why) = unsafe { SetEvent(*self.rung) } {
            tracing::warn!("a player's thread was not woken: {why}");
        }
    }

    /// Sleeps until somebody rings or `most` is over; none sleeps as long as it takes.
    pub fn rest(&self, most: Option<Duration>) {
        self.listen(None, most);
    }

    /// Sleeps until somebody rings, `slot` is free or `most` is over; none sleeps as long as it takes.
    pub(crate) fn listen(&self, slot: Option<HANDLE>, most: Option<Duration>) -> Rang {
        if !self.set(most) {
            return Rang::Late;
        }
        let all = self.handles(slot);
        // SAFETY: live handles of ours or the caller's.
        let woke = unsafe { WaitForMultipleObjects(some_of(&all, slot), false, INFINITE) };
        Rang::of(woke)
    }

    /// The same on a thread with a window, whose messages end the sleep too; those that came before
    /// count.
    pub(crate) fn attend(&self, slot: Option<HANDLE>, most: Option<Duration>) -> Woke {
        if !self.set(most) {
            return Woke::Rang(Rang::Late);
        }
        let all = self.handles(slot);
        let some = some_of(&all, slot);
        // SAFETY: as above; the call takes no message out of the queue.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(Some(some), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let is_message = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize == some.len();
        if is_message { Woke::Message } else { Woke::Rang(Rang::of(woke)) }
    }

    fn handles(&self, slot: Option<HANDLE>) -> [HANDLE; 3] {
        [*self.rung, *self.timer, slot.unwrap_or_default()]
    }

    /// Sets the timer to end in `most`, or never; false when that is over or cannot be.
    fn set(&self, most: Option<Duration>) -> bool {
        // Far beyond any sleep: a timer that is set anew is not signalled by its last time.
        const NEVER: i64 = i64::MAX / 2;
        let due = match most {
            None => NEVER,
            Some(most) => i64::try_from(most.as_nanos().div_ceil(100)).unwrap_or(NEVER),
        };
        if due == 0 {
            return false;
        }
        let due = -due;
        // SAFETY: a live timer of ours and a valid local; no routine to call.
        unsafe { SetWaitableTimer(*self.timer, &raw const due, 0, None, None, false) }.is_ok()
    }
}
