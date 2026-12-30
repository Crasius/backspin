//! The writing side of the log: what the window thread calls for every Raw Input report.
//!
//! Each call is a few additions and at most a handful of atomic stores; none waits, allocates or
//! reads a clock (the caller stamps the report, PL-04). The rules it applies are the parent
//! module's (What is kept) and the typing guard's ([`crate::guard`]).
//!
//! This thread owns the gate of the press depth too: the game in front, depth
//! recorded, the typing guard not holding. In a log with a depth ring it sets the gate there
//! where it changes, hands the ring the guard's erase and tells it each stored press of a
//! capture-set key (the live rule). Those are the only moments it takes the ring's mutex; a
//! mouse report never does.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::Timestamp;

use super::depth::Gate;
use super::{Capture, Shared};
use crate::guard::{ERASE_MS, Guard, Verdict};
use crate::sample::{Buttons, KeyReport, KeySample, KeyState, MouseReport, MouseSample};

/// The wheel's delta of one notch (`WHEEL_DELTA`).
const WHEEL_NOTCH: i32 = 120;

/// The bin the writer still adds to.
#[derive(Clone, Copy)]
struct OpenBin {
    t_ms: u32,
    dx: i32,
    dy: i32,
    wheel: i32,
}

/// The writing side of the log (module doc). One per log, owned by the window thread.
pub struct LogWriter {
    shared: Arc<Shared>,
    capture: Capture,
    in_front: bool,
    open: Option<OpenBin>,
    /// The time of the last pushed mouse sample.
    last_bin: Option<u32>,
    /// The buttons held now, and those of the last pushed sample.
    held: Buttons,
    pushed_buttons: Buttons,
    /// The wheel's delta that made no whole notch yet.
    wheel_rest: i32,
    /// The keys that are down, in the capture set or not.
    down: KeySet,
    /// The keys the track shows as down.
    shown: KeySet,
    /// The virtual key each position was last reported with.
    vkeys: [u8; 256],
    guard: Guard,
    /// The time of the last pushed key sample.
    last_key: u32,
    /// The depth gate as it was last set.
    gate: Gate,
}

impl LogWriter {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            capture: Capture::OFF,
            in_front: false,
            open: None,
            last_bin: None,
            held: Buttons::NONE,
            pushed_buttons: Buttons::NONE,
            wheel_rest: 0,
            down: KeySet::EMPTY,
            shown: KeySet::EMPTY,
            vkeys: [0; 256],
            guard: Guard::default(),
            last_key: 0,
            gate: Gate::default(),
        }
    }

    /// What is recorded from `at` on: a session's capture when it starts, [`Capture::OFF`] when
    /// it ends. A change releases what the track holds, as a focus loss does.
    pub fn set_capture(&mut self, at: Timestamp, capture: Capture) {
        if capture != self.capture {
            self.release_all(self.shared.ms(at));
            self.capture = capture;
            self.shared.keys_recorded.store(capture.wants_keys(), Ordering::Relaxed);
            self.sync_gate(self.shared.ms(at));
        }
    }

    /// The capture in force.
    pub const fn capture(&self) -> Capture {
        self.capture
    }

    /// Whether the recorded game is in front from `at` on. Nothing is kept while it is not; when
    /// it leaves, every held key and button is released in the track.
    pub fn set_focus(&mut self, at: Timestamp, in_front: bool) {
        if in_front != self.in_front {
            self.release_all(self.shared.ms(at));
            self.in_front = in_front;
            self.sync_gate(self.shared.ms(at));
        }
    }

    /// One mouse report, stamped `at`.
    pub fn mouse(&mut self, at: Timestamp, report: MouseReport) {
        if !self.capture.mouse || !self.in_front {
            return;
        }
        if report.absolute {
            self.shared.absolute_skipped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let bin = self.bin_at(self.shared.ms(at));
        bin.dx = bin.dx.saturating_add(report.dx);
        bin.dy = bin.dy.saturating_add(report.dy);
        bin.wheel = bin.wheel.saturating_add(i32::from(report.wheel));
        self.held = self.held.with(report.pressed).without(report.released);
    }

    /// One keyboard report, stamped `at`.
    pub fn key(&mut self, at: Timestamp, report: KeyReport) {
        if report.is_filler() || !self.in_front || !self.capture.wants_keys() {
            return;
        }
        let t_ms = self.shared.ms(at);
        self.expire_guard(t_ms);
        let key = report.key;
        if report.down == self.down.contains(key) {
            // A held key repeating its press, or the release of a key that was never seen down.
            return;
        }
        if report.down {
            self.down.insert(key);
        } else {
            self.down.remove(key);
        }
        let vkey = u8::try_from(report.vkey).unwrap_or(0);
        if let Some(known) = self.vkeys.get_mut(usize::from(key.index())) {
            *known = vkey;
        }
        let in_set = self.capture.keys.contains(key);
        match self.guard.on_key(t_ms, report.vkey, report.down, in_set) {
            Verdict::Pass if in_set => {
                let state = if report.down { KeyState::Down } else { KeyState::Up };
                self.push_key(KeySample { t_ms, key, vkey, state });
                if report.down
                    && self.gate.open
                    && let Some(mut depth) = self.shared.depth()
                {
                    depth.press(t_ms);
                }
            }
            Verdict::Pass | Verdict::Hold => {}
            Verdict::Trip => self.trip(t_ms),
            Verdict::End => self.end_guard(t_ms),
        }
    }

    /// Lets time pass without a report: pushes the open bin once its millisecond is over and
    /// ends a typing guard that ran out. The window thread calls it from its 100 ms timer, so a
    /// reader sees a resting mouse's last movement and a clip's lane shows where the guard ended.
    pub fn tick(&mut self, at: Timestamp) {
        let t_ms = self.shared.ms(at);
        if self.open.is_some_and(|open| open.t_ms < t_ms) {
            self.close_bin();
        }
        self.expire_guard(t_ms);
    }

    /// The open bin for a report at `t_ms`, after the bin before it was pushed.
    fn bin_at(&mut self, t_ms: u32) -> &mut OpenBin {
        if self.open.is_some_and(|open| open.t_ms < t_ms) {
            self.close_bin();
        }
        // Sample times only rise: a report stamped at or before the last pushed bin (a bin
        // pushed early by a release) goes into the millisecond after it.
        let floor = self.last_bin.map_or(0, |last| last.saturating_add(1));
        self.open.get_or_insert(OpenBin { t_ms: t_ms.max(floor), dx: 0, dy: 0, wheel: 0 })
    }

    /// Pushes the open bin, unless nothing happened in it.
    fn close_bin(&mut self) {
        let Some(open) = self.open.take() else { return };
        let cut =
            |sum: i32| i16::try_from(sum).unwrap_or(if sum < 0 { i16::MIN } else { i16::MAX });
        let (dx, dy) = (cut(open.dx), cut(open.dy));
        if i32::from(dx) != open.dx || i32::from(dy) != open.dy {
            self.shared.saturated_bins.fetch_add(1, Ordering::Relaxed);
        }
        let turned = self.wheel_rest.saturating_add(open.wheel);
        let notches = turned / WHEEL_NOTCH;
        self.wheel_rest = turned - notches * WHEEL_NOTCH;
        let wheel = i8::try_from(notches).unwrap_or(if notches < 0 { i8::MIN } else { i8::MAX });
        if dx == 0 && dy == 0 && wheel == 0 && self.held == self.pushed_buttons {
            return;
        }
        self.shared.mouse.push(MouseSample { t_ms: open.t_ms, dx, dy, buttons: self.held, wheel });
        self.last_bin = Some(open.t_ms);
        self.pushed_buttons = self.held;
    }

    fn push_key(&mut self, mut sample: KeySample) {
        sample.t_ms = sample.t_ms.max(self.last_key);
        self.last_key = sample.t_ms;
        match sample.state {
            KeyState::Down => self.shown.insert(sample.key),
            KeyState::Up => self.shown.remove(sample.key),
            KeyState::GuardStart | KeyState::GuardEnd => {}
        }
        let shared = &*self.shared;
        shared.key_samples.fetch_add(1, Ordering::Relaxed);
        if let Some(lost) = shared.keys.push(sample)
            && sample.t_ms.saturating_sub(lost) < shared.span_ms
        {
            shared.keys_lost_early.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The virtual key `key` was last reported with.
    fn vkey(&self, key: KeyPos) -> u8 {
        self.vkeys.get(usize::from(key.index())).copied().unwrap_or(0)
    }

    /// Releases every key the track shows as down, at `t_ms`.
    fn release_shown(&mut self, t_ms: u32) {
        let shown = self.shown;
        for key in shown.iter() {
            self.push_key(KeySample { t_ms, key, vkey: self.vkey(key), state: KeyState::Up });
        }
    }

    /// The typing guard tripped at `t_ms`: the key samples of the last [`ERASE_MS`] leave the
    /// log, the keys the track then shows as down are released, and the guard's start is marked,
    /// all at the start of the erased time.
    fn trip(&mut self, t_ms: u32) {
        let from = t_ms.saturating_sub(ERASE_MS);
        let mut touched = KeySet::EMPTY;
        self.shared.keys.rewind(from, |sample| {
            if matches!(sample.state, KeyState::Down | KeyState::Up) {
                touched.insert(sample.key);
            }
        });
        // A key whose release was erased is down again in the track, and one whose press was
        // erased may be: release every key the erased time touched. A release of a key that is
        // not down changes nothing for a reader.
        for key in touched.iter() {
            self.shown.insert(key);
        }
        self.last_key = from;
        self.release_shown(from);
        self.push_key(KeySample::mark(from, KeyState::GuardStart));
        self.shared.guard_trips.fetch_add(1, Ordering::Relaxed);
        if self.gate.open
            && let Some(mut depth) = self.shared.depth()
        {
            depth.erase(from);
            self.gate.open = false;
        }
    }

    /// Sets the depth gate at `t_ms` to what the capture, the focus and the typing guard say
    /// now, where that changed (module doc).
    fn sync_gate(&mut self, t_ms: u32) {
        let open = self.in_front && self.capture.wants_depth() && !self.guard.holds();
        let gate = Gate { open, in_front: self.in_front, keys: self.capture.keys };
        if gate != self.gate
            && let Some(mut depth) = self.shared.depth()
        {
            depth.set_gate(t_ms, gate);
        }
        self.gate = gate;
    }

    /// The typing guard stopped holding at `t_ms`: its end is marked, and the capture-set keys
    /// that are down then show as down from there.
    fn end_guard(&mut self, t_ms: u32) {
        self.push_key(KeySample::mark(t_ms, KeyState::GuardEnd));
        let (down, set) = (self.down, self.capture.keys);
        for key in down.iter().filter(|key| set.contains(*key)) {
            self.push_key(KeySample { t_ms, key, vkey: self.vkey(key), state: KeyState::Down });
        }
        self.sync_gate(t_ms);
    }

    fn expire_guard(&mut self, t_ms: u32) {
        if let Some(end) = self.guard.expire(t_ms) {
            self.end_guard(end);
        }
    }

    /// Releases every held button and key in the track at `t_ms` and forgets what is down.
    fn release_all(&mut self, t_ms: u32) {
        if !self.held.is_empty() || self.open.is_some() {
            // The open bin first, with the buttons it had: a press right before is kept.
            self.close_bin();
            self.held = Buttons::NONE;
            let _bin = self.bin_at(t_ms);
            self.close_bin();
        }
        self.wheel_rest = 0;
        self.expire_guard(t_ms);
        self.release_shown(t_ms);
        if self.guard.holds() {
            self.push_key(KeySample::mark(t_ms, KeyState::GuardEnd));
        }
        self.guard = Guard::default();
        self.down.clear();
        self.shown.clear();
    }
}
