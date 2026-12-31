//! The deletes at X of clips that leave it at the same time, in few calls ([`Together`]).
//!
//! A place that deletes many objects with one call ([`Target::deletes_many`]) is asked by one clip at a
//! time, for all that wait then. The first asks at once, and those that come while its call is under way
//! go with the next one: so nobody waits for clips that may never come, and the more of them end in a
//! second, the more go with a call. Everywhere else each clip asks for itself.
//!
//! **A clip that waited for a call is looked at again where it goes** before the next one: the call may have
//! taken a minute, and the look its delete rests on was before that. Those that waited together look side by
//! side, each for itself, and the next call begins when the last of them did. One that is not there any more
//! goes with none.
//!
//! What a call brings is each clip's own, also what went wrong with it, and nothing else about the order
//! of a clip changes (`super`): its sidecar names X until X said that the copy is gone.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::CloudCopy;
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use crate::deletes::{Answer, delete_copies, delete_recorded};

type CameTo = Result<Answer, TargetError>;

/// Whether a clip is where it goes, by a look at it now.
type Look<'a> = &'a dyn Fn() -> Result<bool, TargetError>;

/// The deletes of one move (module doc). It holds no more copies than the move has clips open.
#[derive(Default)]
pub(in crate::carry) struct Together {
    state: Mutex<State>,
    came: Condvar,
}

#[derive(Default)]
struct State {
    next: u64,
    /// What goes with the next call.
    goes: Vec<(u64, (ClipId, CloudCopy))>,
    is_asking: bool,
    /// The calls that ended.
    calls: u64,
    /// The clips that wait for the call under way to end.
    waits: usize,
    /// Those that waited and look before the next one.
    looks: usize,
    came: BTreeMap<u64, CameTo>,
}

impl Together {
    /// Deletes `copy` of `clip` at its place `line` (`crate::deletes::delete_recorded`), the same for all of a
    /// move; `None` when it had to wait and `is_there` says that the clip is not where it goes any more.
    /// Nothing is asked for once `stop` came.
    pub(super) fn delete(
        &self,
        line: &dyn Target,
        (clip, copy): (ClipId, &CloudCopy),
        is_there: Look<'_>,
        stop: &StopSignal,
    ) -> Result<Option<Answer>, TargetError> {
        let is_on = || {
            let stopped = || TargetError::stopped(text!("storage.call.delete"));
            if stop.stopped() { Err(stopped()) } else { Ok(()) }
        };
        if !line.deletes_many() {
            return is_on().and_then(|()| delete_recorded(line, clip, copy)).map(Some);
        }
        let mut state = self.state();
        if state.is_asking {
            state = self.waits(state);
            drop(state);
            let looked = is_on().and_then(|()| is_there());
            state = self.state();
            state.looks -= 1;
            // The others may wait for this look alone.
            self.came.notify_all();
            if !matches!(looked, Ok(true)) {
                return looked.map(|_gone| None);
            }
        }
        let own = state.next;
        state.next += 1;
        state.goes.push((own, (clip, copy.clone())));
        loop {
            if let Some(came_to) = state.came.remove(&own) {
                return came_to.map(Some);
            }
            if state.is_asking || state.looks > 0 {
                state = self.came.wait(state).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            if let Err(stopped) = is_on() {
                state.goes.retain(|(at, _)| *at != own);
                return Err(stopped);
            }
            let (order, many): (Vec<u64>, Vec<_>) =
                std::mem::take(&mut state.goes).into_iter().unzip();
            state.is_asking = true;
            drop(state);
            let came = delete_copies(line, &many);
            state = self.state();
            state.is_asking = false;
            state.calls += 1;
            state.looks = std::mem::take(&mut state.waits);
            state.came.extend(order.into_iter().zip(came));
            self.came.notify_all();
        }
    }

    /// Waits until the call under way ended. Whoever does counts as one that looks from then on.
    fn waits<'a>(&self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let before = state.calls;
        state.waits += 1;
        #[cfg(test)]
        self.came.notify_all();
        let is_same = |state: &mut State| state.calls == before;
        self.came.wait_while(state, is_same).unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;
