//! The deletes at X of clips that leave it at the same time, in few calls ([`Together`]).
//!
//! A place that deletes many objects with one call ([`Target::deletes_many`]) is asked by one clip at a
//! time, for all that wait then. The first asks at once, and those that come while its call is under way
//! go with the next one: so nobody waits for clips that may never come, and the more of them end in a
//! second, the more go with a call. Everywhere else each clip asks for itself.
//!
//! What a call brings is each clip's own, also what went wrong with it, and nothing else about the order
//! of a clip changes (`super`): its sidecar names X until X said that the copy is gone.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, PoisonError};

use bsp_cloud::CloudCopy;
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use crate::deletes::{Deleted, delete_copies, delete_recorded};

type CameTo = Result<Deleted, TargetError>;

/// The deletes of one move (module doc). It holds no more copies than the move has clips open.
#[derive(Default)]
pub(in crate::carry) struct Together {
    state: Mutex<State>,
    came: Condvar,
}

#[derive(Default)]
struct State {
    next: u64,
    waits: Vec<(u64, (ClipId, CloudCopy))>,
    is_asking: bool,
    came: BTreeMap<u64, CameTo>,
}

impl Together {
    /// Deletes `copy` of `clip` at its place `line` (`crate::deletes::delete_recorded`). Nothing is asked
    /// for once `stop` came.
    pub(super) fn delete(
        &self,
        line: &dyn Target,
        (clip, copy): (ClipId, &CloudCopy),
        stop: &StopSignal,
    ) -> CameTo {
        let stopped = || TargetError::stopped(text!("storage.call.delete"));
        if !line.deletes_many() {
            return if stop.stopped() { Err(stopped()) } else { delete_recorded(line, clip, copy) };
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let own = state.next;
        state.next += 1;
        state.waits.push((own, (clip, copy.clone())));
        #[cfg(test)]
        self.came.notify_all();
        loop {
            if let Some(came_to) = state.came.remove(&own) {
                return came_to;
            }
            if state.is_asking {
                state = self.came.wait(state).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            if stop.stopped() {
                state.waits.retain(|(at, _)| *at != own);
                return Err(stopped());
            }
            // Those at another place, which the user set meanwhile, ask for themselves.
            let is_there =
                |(_, (_, other)): &mut (u64, (_, CloudCopy))| other.target == copy.target;
            let (order, many): (Vec<u64>, Vec<_>) = state.waits.extract_if(.., is_there).unzip();
            state.is_asking = true;
            drop(state);
            let came = delete_copies(line, &many);
            state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.is_asking = false;
            state.came.extend(order.into_iter().zip(came));
            self.came.notify_all();
        }
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;
