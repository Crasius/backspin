//! The fetch threads of a [`super::PipeSource`] (its module doc, The fetch threads): which block
//! a thread asks for next, and one round trip on its data pipe.

use std::fs::File;
use std::sync::atomic::Ordering;

use bsp_ipc::data;
use bsp_ipc::storage::block::{BlockRequest, BlockStatus};
use bsp_model::time::Timestamp;

use super::{Inner, STALE, Shared};

/// What a fetch thread asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Only the block a reader waits for (the first of two pipes).
    Wanted,
    /// Only blocks ahead in the window (the second of two pipes).
    Ahead,
    /// Both, the wanted block first (a track with one pipe).
    Both,
}

/// One fetch thread's work.
pub struct FetchJob {
    pub shared: std::sync::Arc<Shared>,
    pub pipe: File,
    pub ids: (u32, u32),
    pub role: Role,
    /// Its place in `Inner::fetching`.
    pub index: usize,
}

/// The block a thread of `role` fetches next (module doc).
fn next(inner: &Inner, role: Role, count: u64, now: Timestamp) -> Option<u64> {
    let wanted = inner.wanted.filter(|&wanted| !inner.holds(wanted));
    if role != Role::Ahead && wanted.is_some() {
        return wanted;
    }
    if role == Role::Wanted || inner.sought.is_some_and(|sought| now.since(sought) < STALE) {
        return None;
    }
    let low = inner.low?;
    let span = u64::try_from(inner.slots.len()).unwrap_or(u64::MAX);
    let end = low.saturating_add(span).min(count);
    (low..end).find(|block| !inner.holds(*block))
}

/// The buffer of a slot whose block left the window, emptied for a fetch.
fn take_victim(inner: &mut Inner) -> Option<Box<[u8]>> {
    let at = inner.slots.iter().position(|slot| {
        slot.data.is_some() && slot.block.is_none_or(|block| !inner.in_window(block))
    })?;
    let slot = inner.slots.get_mut(at)?;
    slot.block = None;
    slot.data.take()
}

impl FetchJob {
    pub fn run(self) {
        let Self { shared, pipe, ids: (stream, track), role, index } = self;
        let mut inner = shared.inner();
        loop {
            if inner.closed {
                return;
            }
            let now = shared.clock.now();
            if inner.sought.is_some_and(|sought| now.since(sought) >= STALE) {
                inner.sought = None;
            }
            let next = if inner.lost { None } else { next(&inner, role, shared.count, now) };
            let taken = next.and_then(|block| Some((block, take_victim(&mut inner)?)));
            let Some((block, mut data)) = taken else {
                // Woken by a read; by itself only to fetch ahead once the last seek is old.
                let old = inner.sought.map(|sought| sought + STALE);
                inner = shared.wait(inner, old);
                continue;
            };
            if let Some(mine) = inner.fetching.get_mut(index) {
                *mine = Some((block, now));
            }
            let is_awaited = inner.waiting > 0;
            drop(inner);
            if is_awaited {
                shared.changed.notify_all();
            }
            let got = round_trip(&pipe, BlockRequest { stream, track, block }, &mut data);
            shared.fetched.fetch_add(1, Ordering::Relaxed);
            inner = shared.inner();
            if let Some(mine) = inner.fetching.get_mut(index) {
                *mine = None;
            }
            if inner.wanted == Some(block) {
                inner.wanted = None;
            }
            let is_lost = got.is_none();
            inner.lost |= is_lost;
            if let Some(slot) = inner.slots.iter_mut().find(|slot| slot.data.is_none()) {
                slot.data = Some(data);
                slot.block = got.map(|_| block);
                slot.len = got.unwrap_or(0);
                slot.used = Some(shared.clock.now());
            }
            shared.changed.notify_all();
            if is_lost {
                drop(inner);
                (shared.wake)();
                inner = shared.inner();
            }
        }
    }
}

/// Asks for `request` and reads its answer into `into` (head and bytes): the block's length,
/// or `None` when the pipe broke, the read was cancelled or the add-on could not serve it.
fn round_trip(mut pipe: &File, request: BlockRequest, into: &mut [u8]) -> Option<usize> {
    data::write_request(&mut pipe, request).ok()?;
    let answer = data::read_answer_into(&mut pipe, into).ok()?;
    (answer.status == BlockStatus::Ok).then(|| usize::try_from(answer.len).ok()).flatten()
}
