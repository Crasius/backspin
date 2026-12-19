//! The two rings of the log: fixed arrays of atomics, written by one thread and read by others
//! without a lock (the parent module's doc, Lock-free).
//!
//! A sample lives at `index % capacity`, where `index` counts every sample ever pushed. The
//! writer stores the sample's words and then publishes `head`, the count. A reader copies what
//! it wants below the `head` it loaded and then loads `head` again: every index that the writer
//! could have reached in between is no longer valid, so a copy that touched one starts over,
//! further from the oldest sample. A copy takes far less time than the ring's slack of seconds.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use bsp_model::clip::overlay::KeyPos;

use crate::sample::{Buttons, KeySample, KeyState, MouseSample};

/// How often a reader starts over before it gives up with nothing. Each try keeps 16 times more
/// distance from the writer, so the second already succeeds unless the writer pushed thousands
/// of samples during one copy.
const TRIES: u32 = 6;
/// The samples a reader stays away from the oldest one at its first try.
const FIRST_MARGIN: u64 = 64;

fn atoms<T>(len: usize, zero: impl Fn() -> T) -> Box<[T]> {
    (0..len.max(1)).map(|_| zero()).collect()
}

/// The first index a reader may still trust when the writer's count is `head`: the writer may be
/// storing sample `head` right now, into the slot of sample `head - capacity`.
fn valid_from(head: u64, capacity: u64) -> u64 {
    head.saturating_add(1).saturating_sub(capacity)
}

/// Where a reader that loaded `head` starts: at the first sample of a ring that has not wrapped,
/// else `margin` samples away from the one the writer takes next.
fn start(head: u64, capacity: u64, margin: u64) -> u64 {
    if head < capacity { 0 } else { valid_from(head, capacity).saturating_add(margin).min(head) }
}

/// The mouse samples: 12 bytes each, the time and the movement in one word, the buttons and the
/// wheel in a second.
pub(super) struct MouseRing {
    moves: Box<[AtomicU64]>,
    rest: Box<[AtomicU32]>,
    head: AtomicU64,
}

impl MouseRing {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            moves: atoms(capacity, || AtomicU64::new(0)),
            rest: atoms(capacity, || AtomicU32::new(0)),
            head: AtomicU64::new(0),
        }
    }

    fn capacity(&self) -> u64 {
        self.moves.len() as u64
    }

    /// The samples pushed so far.
    pub(super) fn pushed(&self) -> u64 {
        self.head.load(Ordering::Acquire)
    }

    fn slot(&self, index: u64) -> usize {
        usize::try_from(index % self.capacity()).unwrap_or(0)
    }

    /// Appends `sample`, over the oldest one when the ring is full. Only the writer calls it.
    pub(super) fn push(&self, sample: MouseSample) {
        let head = self.head.load(Ordering::Relaxed);
        let slot = self.slot(head);
        let moves = u64::from(sample.t_ms)
            | u64::from(sample.dx.cast_unsigned()) << 32
            | u64::from(sample.dy.cast_unsigned()) << 48;
        let rest = u32::from(sample.buttons.bits()) | u32::from(sample.wheel.cast_unsigned()) << 8;
        if let (Some(a), Some(b)) = (self.moves.get(slot), self.rest.get(slot)) {
            a.store(moves, Ordering::Relaxed);
            b.store(rest, Ordering::Relaxed);
        }
        self.head.store(head + 1, Ordering::Release);
    }

    #[expect(clippy::cast_possible_truncation, reason = "each field is cut out of its own bits")]
    fn get(&self, index: u64) -> MouseSample {
        let slot = self.slot(index);
        let moves = self.moves.get(slot).map_or(0, |a| a.load(Ordering::Relaxed));
        let rest = self.rest.get(slot).map_or(0, |b| b.load(Ordering::Relaxed));
        MouseSample {
            t_ms: moves as u32,
            dx: ((moves >> 32) as u16).cast_signed(),
            dy: ((moves >> 48) as u16).cast_signed(),
            buttons: Buttons::from_bits(rest as u8),
            wheel: ((rest >> 8) as u8).cast_signed(),
        }
    }

    /// Copies the samples with `from <= t_ms < to` into `out`, oldest first, and returns the
    /// buttons held before the first of them (none when the ring holds nothing older).
    pub(super) fn copy(&self, from: u32, to: u32, out: &mut Vec<MouseSample>) -> Buttons {
        let mut margin = FIRST_MARGIN;
        for _ in 0..TRIES {
            out.clear();
            let head = self.head.load(Ordering::Acquire);
            let oldest = start(head, self.capacity(), margin);
            let (mut low, mut high) = (oldest, head);
            while low < high {
                let mid = low + (high - low) / 2;
                if self.get(mid).t_ms < from {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
            let before = if low > oldest { self.get(low - 1).buttons } else { Buttons::NONE };
            for index in low..head {
                let sample = self.get(index);
                if sample.t_ms >= to {
                    break;
                }
                out.push(sample);
            }
            if oldest >= valid_from(self.head.load(Ordering::Acquire), self.capacity()) {
                return before;
            }
            margin = margin.saturating_mul(16);
        }
        out.clear();
        Buttons::NONE
    }
}

/// The key samples: one word each. Besides the oldest sample giving way to the newest, the
/// writer can take its newest samples back ([`KeyRing::rewind`], the typing guard's erase);
/// `epoch` is odd while it does and changes with each one, so a reader that overlapped one
/// starts over.
pub(super) struct KeyRing {
    slots: Box<[AtomicU64]>,
    head: AtomicU64,
    epoch: AtomicU64,
}

impl KeyRing {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            slots: atoms(capacity, || AtomicU64::new(0)),
            head: AtomicU64::new(0),
            epoch: AtomicU64::new(0),
        }
    }

    fn capacity(&self) -> u64 {
        self.slots.len() as u64
    }

    fn slot(&self, index: u64) -> Option<&AtomicU64> {
        self.slots.get(usize::try_from(index % self.capacity()).unwrap_or(0))
    }

    #[expect(clippy::cast_possible_truncation, reason = "each field is cut out of its own bits")]
    fn get(&self, index: u64) -> KeySample {
        let word = self.slot(index).map_or(0, |slot| slot.load(Ordering::Relaxed));
        KeySample {
            t_ms: word as u32,
            key: KeyPos::from_bits((word >> 32) as u16),
            vkey: (word >> 48) as u8,
            state: KeyState::from_byte((word >> 56) as u8).unwrap_or(KeyState::Up),
        }
    }

    /// Appends `sample`, over the oldest one when the ring is full, and returns that one's time.
    /// Only the writer calls it.
    pub(super) fn push(&self, sample: KeySample) -> Option<u32> {
        let head = self.head.load(Ordering::Relaxed);
        let lost = (head >= self.capacity()).then(|| self.get(head).t_ms);
        let word = u64::from(sample.t_ms)
            | u64::from(sample.key.bits()) << 32
            | u64::from(sample.vkey) << 48
            | u64::from(sample.state as u8) << 56;
        if let Some(slot) = self.slot(head) {
            slot.store(word, Ordering::Relaxed);
        }
        self.head.store(head + 1, Ordering::Release);
        lost
    }

    /// Takes back the newest samples with `t_ms >= from`, handing each to `taken`. Only the
    /// writer calls it.
    pub(super) fn rewind(&self, from: u32, mut taken: impl FnMut(KeySample)) {
        let head = self.head.load(Ordering::Relaxed);
        let oldest = head.saturating_sub(self.capacity());
        let mut keep = head;
        while keep > oldest {
            let sample = self.get(keep - 1);
            if sample.t_ms < from {
                break;
            }
            taken(sample);
            keep -= 1;
        }
        if keep != head {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            self.head.store(keep, Ordering::Release);
            self.epoch.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Copies every sample the ring holds into `out`, oldest first.
    pub(super) fn snapshot(&self, out: &mut Vec<KeySample>) {
        let mut margin = FIRST_MARGIN / 4;
        for _ in 0..TRIES * 4 {
            out.clear();
            let epoch = self.epoch.load(Ordering::Acquire);
            if epoch & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let head = self.head.load(Ordering::Acquire);
            let oldest = start(head, self.capacity(), margin);
            out.extend((oldest..head).map(|index| self.get(index)));
            let now = self.head.load(Ordering::Acquire);
            let untouched = oldest >= valid_from(now, self.capacity());
            if self.epoch.load(Ordering::Acquire) == epoch {
                if untouched {
                    return;
                }
                margin = margin.saturating_mul(16);
            }
        }
        out.clear();
    }
}
