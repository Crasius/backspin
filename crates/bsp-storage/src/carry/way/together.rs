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
//! **The last of these looks is waited for without another one**, by those that looked faster and by a clip that
//! comes meanwhile, whose own look was right before. That is the time of one answer at most, as long as a delete
//! by itself may take between its look and its end. A look after that wait would make the others wait again, and
//! so on.
//!
//! **Whoever the others wait for lets them go, whatever ends it.** A look and a call end when their guards are
//! dropped ([`Look`], [`Call`]), so also when a thread breaks off. What came of such a call nobody knows: the
//! clips that went with it hear that it failed and ask once more, each after a look.
//!
//! What a call brings is each clip's own, also what went wrong with it, and nothing else about the order
//! of a clip changes (`super`): its sidecar names X until X said that the copy is gone.

use std::collections::BTreeMap;
use std::iter::repeat_with;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::CloudCopy;
use bsp_cloud::target::{Problem, Target, TargetError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use crate::deletes::{Answer, delete_copies, delete_recorded};

type CameTo = Result<Answer, TargetError>;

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
        is_there: &dyn Fn() -> Result<bool, TargetError>,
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
        let own = if state.is_asking {
            self.waits(state);
            let _look = Look(self);
            if !is_on().and_then(|()| is_there())? {
                return Ok(None);
            }
            // Before the look ends, or a call could begin without it.
            self.state().takes((clip, copy.clone()))
        } else {
            let own = state.takes((clip, copy.clone()));
            drop(state);
            own
        };
        state = self.state();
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
            let mut call = Call { together: self, order, came: Vec::new() };
            call.came = delete_copies(line, &many);
            drop(call);
            state = self.state();
        }
    }

    /// Waits until the call under way ended. Whoever does counts as one that looks from then on ([`Look`]).
    fn waits(&self, mut state: MutexGuard<'_, State>) {
        let before = state.calls;
        state.waits += 1;
        #[cfg(test)]
        self.came.notify_all();
        let is_same = |state: &mut State| state.calls == before;
        drop(self.came.wait_while(state, is_same));
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    /// The next call takes `own` along; its number.
    fn takes(&mut self, own: (ClipId, CloudCopy)) -> u64 {
        let at = self.next;
        self.next += 1;
        self.goes.push((at, own));
        at
    }
}

/// The look of one clip that waited; the next call begins when none is left (module doc).
struct Look<'a>(&'a Together);

impl Drop for Look<'_> {
    fn drop(&mut self) {
        self.0.state().looks -= 1;
        self.0.came.notify_all();
    }
}

/// The call under way for the clips of these numbers, and what it came to for each (module doc).
struct Call<'a> {
    together: &'a Together,
    order: Vec<u64>,
    came: Vec<CameTo>,
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        let broke_off = || Err(TargetError::new(Problem::Busy, text!("carry.lost")));
        let each = std::mem::take(&mut self.came).into_iter().chain(repeat_with(broke_off));
        let mut state = self.together.state();
        state.is_asking = false;
        state.calls += 1;
        state.looks = std::mem::take(&mut state.waits);
        state.came.extend(self.order.drain(..).zip(each));
        drop(state);
        self.together.came.notify_all();
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;
