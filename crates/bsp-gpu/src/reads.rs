//! What the card still reads ([`Reads`]): things of someone else, such as the surfaces Windows
//! composes the captured frames on, that go back when the passes over them ran, not when they
//! were queued. Until then their owner may write into them only at the picture's cost.
//!
//! - **Looked at, never waited for.** Each thing gets an event query behind the work queued so far.
//!   [`Reads::give_back`] drops those the card is past, oldest first; the caller looks when it is
//!   awake anyway. A query reaches the card with the work it stands behind, whose flush the caller
//!   owes in any case (an encoder's submit does it).
//! - **The end** ([`Reads::finish`]) waits, with an event of Windows, on a thread that stops.
//! - **Bound.** [`Reads::new`] takes the most things that can be out at once, and nothing allocates
//!   after it; one more shares the query of the next, so it goes back a little later.

use std::collections::VecDeque;

use crate::error::GpuError;
use crate::platform::GpuDevice;
use crate::platform::event::EventQuery;
use crate::platform::fence::Fence;

/// Module doc.
pub struct Reads<T> {
    free: Vec<EventQuery>,
    out: VecDeque<(T, Option<EventQuery>)>,
}

impl<T> Reads<T> {
    pub fn new(device: &GpuDevice, most: usize) -> Result<Self, GpuError> {
        let free = (0..most).map(|_| EventQuery::new(device)).collect::<Result<_, _>>()?;
        Ok(Self { free, out: VecDeque::with_capacity(most) })
    }

    /// Keeps `thing` until the card is past everything queued so far.
    pub fn hold(&mut self, device: &GpuDevice, thing: T) {
        let query = self.free.pop().inspect(|query| query.mark(device));
        self.out.push_back((thing, query));
    }

    /// Drops what the card is done with (module doc).
    pub fn give_back(&mut self, device: &GpuDevice) {
        while self
            .out
            .iter()
            .find_map(|(_, query)| query.as_ref())
            .is_some_and(|q| q.is_past(device))
        {
            // Up to and with the first query, which stands behind the ones before it too.
            while let Some((thing, query)) = self.out.pop_front() {
                drop(thing);
                if let Some(query) = query {
                    self.free.push(query);
                    break;
                }
            }
        }
    }

    /// The things still out.
    pub fn len(&self) -> usize {
        self.out.len()
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// Sends what is queued to the card, waits until it is done and drops everything.
    pub fn finish(&mut self, device: &GpuDevice) -> Result<(), GpuError> {
        if self.is_empty() {
            return Ok(());
        }
        let mut fence = Fence::new(device)?;
        let end = fence.next();
        fence.mark(device)?;
        fence.wait(end)?;
        self.free.extend(self.out.drain(..).filter_map(|(_, query)| query));
        Ok(())
    }
}
