//! The depth ring of the log and its second writer: how far each key of the capture set is
//! pressed, from the recorder's `bsp-analog` thread.
//!
//! - **One mutex, three callers.** The depth ring has two writers, so it is not the lock-free
//!   ring the mouse and the keys have: the `bsp-analog` thread pushes every report
//!   ([`DepthWriter`]), the window thread sets the gate and counts presses
//!   ([`super::LogWriter`]), and a reader copies. Each holds the mutex for one push or one copy
//!   of a ring of at most a few hundred kilobytes. The window thread takes it only where the
//!   gate changes and on a press of a capture-set key, never for a mouse report; neither writer
//!   is a pipeline thread (PL-01), and nothing here allocates after the log is made (PL-03).
//! - **The keys' gate.** A key outside the capture set is dropped. A depth is stored only while
//!   the gate is open: the game in front, depth recorded, the typing guard not holding. When
//!   the gate closes, every key that is not at rest gets a depth of 0, as a held key gets a
//!   release; when it opens, the keys that are pressed then are stored with what the keyboard
//!   last said in the game. What it says while another program is in front is not even
//!   remembered, so after a return every key is at rest until its next report. When the typing
//!   guard trips, the depth samples of the erased time go with the key samples. The window thread
//!   sees another program in front with a report of its own or at its next poll, and a key that is
//!   pressed a little makes no such report, so the thread that reads the keyboard says what it
//!   sees with its reports ([`DepthWriter::look`]): the gate is closed as well while that is not
//!   the game.
//! - **Changes only**, with the dead band of [`crate::analog::stores`], and at most one sample
//!   per key and millisecond: a value that comes in a millisecond that already has one of its
//!   key replaces it. So an 8 kHz board costs what a 1 kHz board costs.
//! - **Live marks.** The ring holds a mark where the depth becomes live (the keyboard's first
//!   report) and where it stops being so (the keyboard is lost, or found silent by
//!   [`crate::analog::LiveRule`]). A mark holds no key, so it passes a closed gate.
//! - **Capacity (RS-ENG-03).** [`super::DEPTH_PER_SEC`] samples per second of the log's length:
//!   276 KB for a two-minute buffer, 2.5 MB for twenty minutes. A busier buffer gives its
//!   oldest sample to the newest, counted when that one is younger than the log's span
//!   ([`super::LogStats::depth_lost_early`]). The ring keeps what the samples it gave up left
//!   behind (each key's depth, whether the depth was live), so a held key and the live state
//!   outlast their samples; a clip that starts before the ring's oldest sample shows that state
//!   until there.

use std::sync::Arc;

use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::Timestamp;

use super::Shared;
use crate::analog::{Decoder, LiveRule, stores};
use crate::sample::DepthSample;
use crate::track::{DepthState, Track};

/// What the window thread's gate is made of: whether it is open, whether the game is in front, and
/// the capture set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Gate {
    pub open: bool,
    pub in_front: bool,
    pub keys: KeySet,
}

/// The depth ring and what its writers know (module doc). It lives in the log's mutex.
pub(super) struct DepthLog {
    ring: Box<[DepthSample]>,
    /// The slot of the oldest sample, and how many the ring holds.
    first: usize,
    len: usize,
    /// The state the samples the ring gave up left behind: the state before its oldest sample.
    base: DepthState,
    span_ms: u32,
    /// The window thread's gate, and whether that thread and the keyboard's last saw the game in
    /// front.
    gate: bool,
    in_front: bool,
    seen: bool,
    /// The capture set.
    keys: KeySet,
    /// What the keyboard last said of each key of the capture set in the game, stored or not.
    current: [u16; 256],
    /// What the ring last holds of each key.
    stored: [u16; 256],
    /// The time of the newest sample: times in the ring never fall.
    last_ms: u32,
    live: LiveRule,
    pub(super) samples: u64,
    pub(super) lost_early: u64,
}

impl DepthLog {
    pub(super) fn new(capacity: usize, span_ms: u32) -> Self {
        Self {
            ring: vec![DepthSample::mark(0, false); capacity.max(1)].into_boxed_slice(),
            first: 0,
            len: 0,
            base: DepthState::default(),
            span_ms,
            gate: false,
            in_front: false,
            seen: true,
            keys: KeySet::EMPTY,
            current: [0; 256],
            stored: [0; 256],
            last_ms: 0,
            live: LiveRule::default(),
            samples: 0,
            lost_early: 0,
        }
    }

    /// The slot of the sample `index` places after the oldest.
    fn slot(&self, index: usize) -> usize {
        (self.first + index) % self.ring.len()
    }

    /// Appends `sample`, over the oldest one when the ring is full, no earlier than the newest.
    fn push(&mut self, mut sample: DepthSample) {
        sample.t_ms = sample.t_ms.max(self.last_ms);
        self.last_ms = sample.t_ms;
        if self.len == self.ring.len() {
            if let Some(oldest) = self.ring.get(self.first).copied() {
                if sample.t_ms.saturating_sub(oldest.t_ms) < self.span_ms {
                    self.lost_early += 1;
                }
                self.base.apply(oldest);
            }
            self.first = self.slot(1);
        } else {
            self.len += 1;
        }
        let slot = self.slot(self.len - 1);
        if let Some(place) = self.ring.get_mut(slot) {
            *place = sample;
        }
        self.samples += 1;
    }

    /// Takes the newest sample back.
    fn pop(&mut self) -> Option<DepthSample> {
        let newest = self.len.checked_sub(1)?;
        let sample = self.ring.get(self.slot(newest)).copied();
        self.len = newest;
        sample
    }

    /// The sample of `key` in the millisecond `t_ms`, when that is the ring's newest one.
    fn same_ms(&mut self, key: KeyPos, t_ms: u32) -> Option<&mut DepthSample> {
        let mut found = None;
        for index in (0..self.len).rev() {
            let slot = self.slot(index);
            let sample = self.ring.get(slot)?;
            if sample.t_ms != t_ms {
                break;
            }
            if sample.key == key {
                found = Some(slot);
                break;
            }
        }
        self.ring.get_mut(found?)
    }

    /// Stores `depth` for `key` at `t_ms` when it is a change worth storing (module doc,
    /// Changes only).
    fn store(&mut self, t_ms: u32, key: KeyPos, depth: u16) {
        let Some(stored) = self.stored.get_mut(usize::from(key.index())) else { return };
        if !stores(*stored, depth) {
            return;
        }
        *stored = depth;
        let t_ms = t_ms.max(self.last_ms);
        if let Some(sample) = self.same_ms(key, t_ms) {
            sample.depth = depth;
        } else {
            self.push(DepthSample { t_ms, key, depth });
        }
    }

    /// Brings every key the ring holds as pressed to rest at `t_ms`.
    fn rest_all(&mut self, t_ms: u32) {
        for index in 0..=u8::MAX {
            if self.stored.get(usize::from(index)).is_some_and(|depth| *depth != 0) {
                self.store(t_ms, KeyPos::from_index(index), 0);
            }
        }
    }

    /// The keyboard sent a report at `t_ms`: the depth is live from its first one.
    pub(super) fn report(&mut self, t_ms: u32) {
        if self.live.on_report() {
            self.push(DepthSample::mark(t_ms, true));
        }
    }

    /// A report at `t_ms` says `key` is pressed `depth` deep.
    pub(super) fn take(&mut self, t_ms: u32, key: KeyPos, depth: u16) {
        if !self.is_game() || !self.keys.contains(key) {
            return;
        }
        if let Some(current) = self.current.get_mut(usize::from(key.index())) {
            *current = depth;
        }
        if self.is_open() {
            self.store(t_ms, key, depth);
        }
    }

    /// The key track stored a press of a capture-set key at `t_ms`. A keyboard that answered
    /// none of the last presses is silent: the depth is not live from the first of them.
    pub(super) fn press(&mut self, t_ms: u32) {
        if let Some(from) = self.live.on_press(t_ms) {
            self.current = [0; 256];
            self.rest_all(from);
            self.push(DepthSample::mark(from, false));
        }
    }

    /// The keyboard is gone at `t_ms`: every key goes to rest and the depth is no longer live.
    pub(super) fn lost(&mut self, t_ms: u32) {
        self.current = [0; 256];
        self.rest_all(t_ms);
        if self.live.on_lost() {
            self.push(DepthSample::mark(t_ms, false));
        }
    }

    const fn is_game(&self) -> bool {
        self.in_front && self.seen
    }

    const fn is_open(&self) -> bool {
        self.gate && self.is_game()
    }

    /// Whether the keyboard's thread sees the game in front at `t_ms` (module doc, The keys' gate).
    fn look(&mut self, t_ms: u32, in_front: bool) {
        if self.seen && !in_front {
            self.forget(t_ms);
        }
        self.seen = in_front;
    }

    /// Another program is in front from `t_ms` on: every key is at rest, and nothing is known of
    /// it.
    fn forget(&mut self, t_ms: u32) {
        self.current = [0; 256];
        self.rest_all(t_ms);
    }

    /// Stores what the keyboard last said of the keys that are pressed.
    fn show_pressed(&mut self, t_ms: u32) {
        for index in 0..=u8::MAX {
            let depth = self.current.get(usize::from(index)).copied().unwrap_or(0);
            if depth != 0 {
                self.store(t_ms, KeyPos::from_index(index), depth);
            }
        }
    }

    /// Opens or closes the gate at `t_ms` (module doc, The keys' gate).
    pub(super) fn set_gate(&mut self, t_ms: u32, Gate { open, in_front, keys }: Gate) {
        if self.is_open() {
            self.rest_all(t_ms);
        }
        if self.in_front && !in_front {
            self.forget(t_ms);
        }
        self.in_front = in_front;
        if keys != self.keys {
            self.keys = keys;
            for index in 0..=u8::MAX {
                if !keys.contains(KeyPos::from_index(index))
                    && let Some(current) = self.current.get_mut(usize::from(index))
                {
                    *current = 0;
                }
            }
        }
        self.gate = open;
        if self.is_open() {
            self.show_pressed(t_ms);
        }
    }

    /// The typing guard tripped: the samples from `from_ms` on leave the ring, every key they
    /// touched and every key pressed then goes to rest at `from_ms`, and the gate closes.
    pub(super) fn erase(&mut self, from_ms: u32) {
        let (mut touched, mut marks) = (KeySet::EMPTY, false);
        while let Some(sample) = self.pop() {
            if sample.t_ms < from_ms {
                // The newest sample that stays: put it back.
                self.len += 1;
                break;
            }
            match sample.live() {
                Some(_) => marks = true,
                None => touched.insert(sample.key),
            }
        }
        self.last_ms = self.last_ms.min(from_ms);
        // What an erased sample replaced is not known any more: such a key is at rest from here,
        // as is every key the ring still holds as pressed.
        for key in touched.iter() {
            if let Some(stored) = self.stored.get_mut(usize::from(key.index())) {
                *stored = 0;
            }
            self.push(DepthSample { t_ms: from_ms, key, depth: 0 });
        }
        self.rest_all(from_ms);
        if marks {
            self.push(DepthSample::mark(from_ms, self.live.is_live()));
        }
        self.gate = false;
    }

    /// Copies the depth of `[from_ms, to_ms)` into `out` with the state at `from_ms`, as far as
    /// the ring reaches back, in times from `zero_ms`.
    pub(super) fn copy(&self, zero_ms: u32, from_ms: u32, to_ms: u32, out: &mut Track) {
        let mut state = self.base;
        for index in 0..self.len {
            let Some(mut sample) = self.ring.get(self.slot(index)).copied() else { break };
            if sample.t_ms >= to_ms {
                break;
            }
            if sample.t_ms < from_ms {
                state.apply(sample);
            } else {
                sample.t_ms = sample.t_ms.saturating_sub(zero_ms);
                out.depth.push(sample);
            }
        }
        state.write(out);
        out.depth_recorded = true;
    }
}

/// The depth ring's writer for the recorder's `bsp-analog` thread (module doc). One per log; it
/// is made only where a session records the press depth
/// ([`super::InputLog::start_with_depth`]).
pub struct DepthWriter {
    pub(super) shared: Arc<Shared>,
}

impl DepthWriter {
    /// One input report of the keyboard, stamped `at` when its read completed: `decoder` reads
    /// it and every key of the capture set it names goes into the log, under the gate.
    /// `false` when the report carried no depth.
    pub fn report(
        &mut self,
        at: Timestamp,
        decoder: &mut Decoder,
        report_id: u8,
        data: &[u8],
    ) -> bool {
        let t_ms = self.shared.ms(at);
        let Some(mut log) = self.shared.depth() else { return false };
        let mut first = true;
        let mut take = |log: &mut DepthLog, key: Option<(KeyPos, u16)>| {
            if std::mem::take(&mut first) {
                log.report(t_ms);
            }
            if let Some((key, depth)) = key {
                log.take(t_ms, key, depth);
            }
        };
        let carried = decoder.decode(report_id, data, |key, depth| {
            take(&mut log, Some((key, depth)));
        });
        if carried {
            // A report that names no key (the last key came to rest) is still a report.
            take(&mut log, None);
        }
        carried
    }

    /// Whether the reports a wait brought by `at` came while the recorded game was in front, said
    /// before they are handed over: while they did not, no key's depth is stored (module doc, The
    /// keys' gate).
    pub fn look(&mut self, at: Timestamp, in_front: bool) {
        let t_ms = self.shared.ms(at);
        if let Some(mut log) = self.shared.depth() {
            log.look(t_ms, in_front);
        }
    }

    /// One decoded report stamped `at`: the keys it names with their depths.
    pub fn push(&mut self, at: Timestamp, keys: &[(KeyPos, u16)]) {
        let t_ms = self.shared.ms(at);
        let Some(mut log) = self.shared.depth() else { return };
        log.report(t_ms);
        for &(key, depth) in keys {
            log.take(t_ms, key, depth);
        }
    }

    /// The keyboard is gone at `at` (a read error): every key goes to rest in the track and
    /// the depth is no longer live. The next keyboard starts with a new [`Decoder`].
    pub fn lost(&mut self, at: Timestamp) {
        let t_ms = self.shared.ms(at);
        if let Some(mut log) = self.shared.depth() {
            log.lost(t_ms);
        }
    }
}
