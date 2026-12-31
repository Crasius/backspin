//! What the card still reads ([`Reads`]): things of someone else, such as the surfaces Windows
//! composes the captured frames on, that go back when the passes over them ran, not when they
//! were queued. Until then their owner may write into them only at the picture's cost.
//!
//! - **Marks.** An event query stands behind the work queued so far, and with it behind everything
//!   held so far. [`Reads::give_back`] drops what the card is past, oldest first, and never waits.
//!   While every query is out, a thing waits for the next mark, which is set as soon as one is free.
//! - **Sent and asked.** A mark reaches the card with the work it stands behind, once somebody sends
//!   that: an encoder that is given a picture does ([`GpuDevice::sent_by_reader`]). And the driver
//!   answers from what it learnt with the last work it was given: with nothing sent any more a mark
//!   the card was long past stayed open for 8 s, however often the empty queue was flushed
//!   \[measured on an RTX 5090\]. So whoever holds things calls [`Reads::ask`] before it sleeps: if
//!   nothing was sent since the last time, what is queued goes to the card and the card itself is
//!   asked. While an encoder takes every frame that never happens, and nothing is sent twice.
//! - **Past, or not known.** A query that cannot be read says nothing about the card. Only a device
//!   that is gone reads nothing any more.
//! - **Why queries.** One fence that counts would need neither them nor marks that wait, but its
//!   `Signal` sends by itself: 7 to 13 us more of the thread and one signal packet more on the
//!   engine the game draws with, for each frame \[measured on an RTX 5090\].
//! - **The end** ([`Reads::finish`]) waits, with an event of Windows, on a thread that stops, and
//!   leaves nothing behind.
//! - **Bound.** [`Reads::new`] takes the most things that are out at once, and nothing allocates
//!   after it while they are no more.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::error::GpuError;
use crate::platform::GpuDevice;
use crate::platform::event::EventQuery;
use crate::platform::fence::{Fence, PATIENCE};

/// Module doc.
pub struct Reads<T> {
    device: Arc<GpuDevice>,
    out: VecDeque<T>,
    /// The things held and those given back so far.
    held: u64,
    back: u64,
    /// Each with how many of the things held it stands behind, rising.
    marks: VecDeque<(u64, EventQuery)>,
    free: Vec<EventQuery>,
    /// What the device had sent when the newest mark was set or [`Self::ask`] last came by.
    sent: u64,
}

impl<T> Reads<T> {
    pub fn new(device: Arc<GpuDevice>, most: usize) -> Result<Self, GpuError> {
        let free = (0..most).map(|_| EventQuery::new(&device)).collect::<Result<_, _>>()?;
        let (out, marks) = (VecDeque::with_capacity(most), VecDeque::with_capacity(most));
        Ok(Self { device, out, held: 0, back: 0, marks, free, sent: 0 })
    }

    /// Keeps `thing` until the card is past everything queued so far.
    pub fn hold(&mut self, thing: T) {
        self.out.push_back(thing);
        self.held += 1;
        self.mark();
    }

    /// Sets a mark behind what has none, if a query is free (module doc, Marks).
    fn mark(&mut self) {
        if self.marks.back().map_or(self.back, |(behind, _)| *behind) < self.held
            && let Some(query) = self.free.pop()
        {
            query.mark(&self.device);
            self.marks.push_back((self.held, query));
            self.sent = self.device.sent();
        }
    }

    /// Drops what the card is done with.
    pub fn give_back(&mut self) {
        self.look(EventQuery::is_past);
    }

    fn look(&mut self, is_past: impl Fn(&EventQuery, &GpuDevice) -> bool) {
        while let Some((behind, query)) =
            self.marks.pop_front_if(|(_, query)| is_past(query, &self.device))
        {
            self.free.push(query);
            while self.back < behind && self.out.pop_front().is_some() {
                self.back += 1;
            }
        }
        self.mark();
    }

    /// Sends what is queued and asks the card itself, if nothing was sent since the last time or the
    /// newest mark (module doc, Sent and asked).
    pub fn ask(&mut self) {
        if self.device.sent() == self.sent {
            self.look(EventQuery::is_past_now);
        }
        self.sent = self.device.sent();
    }

    /// The things still out.
    pub fn len(&self) -> usize {
        self.out.len()
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// Sends what is queued to the card, waits until it is done and drops everything. After a wait
    /// that failed too: by then the device is gone, or its card stood still for longer than Windows
    /// lets one, so nothing reads any more.
    pub fn finish(&mut self) -> Result<(), GpuError> {
        if self.is_empty() {
            return Ok(());
        }
        let caught_up =
            Fence::new(&self.device).and_then(|mut fence| fence.catch_up(&self.device, PATIENCE));
        self.out.clear();
        self.back = self.held;
        self.free.extend(self.marks.drain(..).map(|(_, query)| query));
        caught_up
    }
}
