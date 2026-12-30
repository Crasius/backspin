//! One clip, one owner ([`Claims`]): whoever sends a clip to a place, takes it from there or deletes it
//! there has it to itself meanwhile. A move over many clips, the uploads a storage starts by itself
//! and what the user asks of a copy run side by side; two of them at one clip would write into one
//! journal, or send a file beside a video that was just deleted.
//!
//! Each storage has its own. A move needs its clip at two of them and takes the one with the smaller
//! name first (`crate::carry`), the others need one, so nobody waits in a circle. Held in memory only: what
//! a clip's files say is enough to go on after a crash.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_model::ids::ClipId;

/// The clips of a storage somebody works at (module doc).
#[derive(Debug, Default)]
pub(crate) struct Claims {
    held: Mutex<HashSet<ClipId>>,
    /// Notified when a clip is free again and when somebody who waits is to stop.
    freed: Condvar,
}

impl Claims {
    fn held(&self) -> MutexGuard<'_, HashSet<ClipId>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether somebody works at `clip`.
    pub(crate) fn has(&self, clip: ClipId) -> bool {
        self.held().contains(&clip)
    }

    /// The clip `clip`, unless somebody else has it.
    pub(crate) fn try_take(self: &Arc<Self>, clip: ClipId) -> Option<Claim> {
        let is_free = self.held().insert(clip);
        is_free.then(|| Claim { claims: Arc::clone(self), clip })
    }

    /// The clip `clip`, once it is free; `None` when `stop` came before.
    pub(crate) fn take(self: &Arc<Self>, clip: ClipId, stop: &StopSignal) -> Option<Claim> {
        if let Some(own) = self.try_take(clip) {
            return Some(own);
        }
        let waits = Arc::downgrade(self);
        stop.on_stop(move || {
            if let Some(own) = waits.upgrade() {
                let _held = own.held();
                own.freed.notify_all();
            }
        });
        let is_taken = |held: &mut HashSet<ClipId>| held.contains(&clip) && !stop.stopped();
        let held = self.freed.wait_while(self.held(), is_taken);
        let mut held = held.unwrap_or_else(PoisonError::into_inner);
        let is_ours = !stop.stopped() && held.insert(clip);
        is_ours.then(|| Claim { claims: Arc::clone(self), clip })
    }
}

/// A clip somebody has to itself until this is dropped.
#[derive(Debug)]
pub(crate) struct Claim {
    claims: Arc<Claims>,
    clip: ClipId,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims.held().remove(&self.clip);
        self.claims.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Who comes second waits for the first one's end, and a stop ends the wait.
    #[test]
    fn a_clip_has_one_owner_and_the_next_waits_for_its_end_or_a_stop() {
        let claims = Arc::<Claims>::default();
        let (clip, stop) = (ClipId::from_u128(1), StopSignal::new());
        let first = claims.take(clip, &stop).unwrap();
        assert!(claims.has(clip) && claims.try_take(clip).is_none());
        assert!(claims.try_take(ClipId::from_u128(2)).is_some(), "another clip is free");
        std::thread::scope(|scope| {
            let (has, hears) = channel();
            let (claims, stop) = (&claims, &stop);
            scope.spawn(move || {
                let own = claims.take(clip, stop);
                has.send(own.is_some()).unwrap();
            });
            drop(first);
            assert!(hears.recv().unwrap(), "it is free");
        });
        let held = claims.take(clip, &stop).unwrap();
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| claims.take(clip, &stop).is_none());
            stop.stop();
            assert!(waits.join().unwrap(), "the stop ended the wait");
        });
        drop(held);
        assert!(!claims.has(clip));
    }
}
