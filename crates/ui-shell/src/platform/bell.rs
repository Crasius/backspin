//! What a player's thread sleeps on ([`Bell`]): until a time, until another thread rings, or until
//! the desktop took the last picture. The time is exact to a fraction of a millisecond; the standard
//! library's waits end with the system's timer, up to 16 ms late, which is two pictures at 144 a
//! second.
#![expect(unsafe_code, reason = "Windows events, a timer and the wait for them")]

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, INFINITE,
    SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects,
};
use windows::core::Owned;

use crate::error::{CallContext as _, DrawError};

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
pub(crate) struct Bell {
    rung: Owned<HANDLE>,
    timer: Owned<HANDLE>,
}

// SAFETY: two handles of the process, which every call takes from any thread.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

impl Bell {
    pub(crate) fn new() -> Result<Self, DrawError> {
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

    pub(crate) fn ring(&self) {
        // SAFETY: a live event of ours.
        if let Err(why) = unsafe { SetEvent(*self.rung) } {
            tracing::warn!("a player's thread was not woken: {why}");
        }
    }

    /// Sleeps until somebody rings, `slot` is free or `most` is over; none sleeps as long as it takes.
    pub(crate) fn listen(&self, slot: Option<HANDLE>, most: Option<Duration>) -> Rang {
        let mut all = [*self.rung, *self.timer, HANDLE::default()];
        let mut count = 2;
        if let Some(slot) = slot {
            all[2] = slot;
            count = 3;
        }
        if !self.set(most) {
            return Rang::Late;
        }
        // SAFETY: live handles of ours or the caller's.
        let woke = unsafe { WaitForMultipleObjects(&all[..count], false, INFINITE) };
        match woke.0.wrapping_sub(WAIT_OBJECT_0.0) {
            0 => Rang::Bell,
            2 => Rang::Slot,
            // The timer, or a wait that failed, which must not become a sleep without end.
            _ => Rang::Late,
        }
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
