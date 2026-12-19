//! A view's shared section: its layout and the two hand-overs across it, in safe code over
//! [`Shared`], which each side's `platform` module implements on the mapped bytes.
//!
//! ```text
//! word 0  frame sequence   odd while the app writes the frame-in; even and higher after
//! word 1  frame length
//! word 2  front            serial of the newest paint list * 2 + the buffer that holds it
//! word 3, 4  length of paint buffer 0 and 1
//! FRAME_AT   the frame-in, FRAME_CAP bytes
//! PAINT_AT   the two paint buffers, PAINT_CAP bytes each
//! ```
//!
//! - **Nobody waits.** The app writes a frame-in over the last one whether the view read it
//!   or not; the view writes a paint list into the buffer that is not the front and then moves
//!   the front. A reader copies, then looks whether the word it started from still stands;
//!   if not, the copy may be torn and is thrown away. The reader tries [`TRIES`] times and
//!   then leaves it for its next turn.
//! - **The other side is untrusted.** A length above the buffer is cut to it; what the bytes
//!   hold is the format's reader's to judge.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::paint::MAX_LIST;

pub const FRAME_AT: usize = 4096;
pub const FRAME_CAP: usize = 60 << 10;
pub const PAINT_CAP: usize = MAX_LIST;
pub const PAINT_AT: [usize; 2] = [FRAME_AT + FRAME_CAP, FRAME_AT + FRAME_CAP + PAINT_CAP];
/// The section's length.
pub const LEN: usize = PAINT_AT[1] + PAINT_CAP;
/// How often a reader copies before it leaves a moving buffer for its next turn (our own).
pub const TRIES: usize = 3;

const FRAME_SEQ: usize = 0;
const FRAME_LEN: usize = 1;
const FRONT: usize = 2;
const PAINT_LEN: [usize; 2] = [3, 4];

/// The names of a view's section and of its two events ("a frame is in", "a paint list is
/// out") for the token `OpenView` carries.
pub fn names(token: &str) -> [String; 3] {
    ["section", "frame", "paint"].map(|part| format!("Local\\bsp-view-{token}-{part}"))
}

/// The mapped bytes of a section.
pub trait Shared {
    /// The 64-bit word number `index` at the section's start.
    fn word(&self, index: usize) -> &AtomicU64;
    /// Copies `out.len()` bytes from offset `at`; the range lies inside the section.
    fn copy_out(&self, at: usize, out: &mut [u8]);
    /// Copies `bytes` to offset `at`; the range lies inside the section.
    fn copy_in(&self, at: usize, bytes: &[u8]);
}

fn cut(len: u64, cap: usize) -> usize {
    usize::try_from(len).map_or(cap, |len| len.min(cap))
}

/// The app: puts `bytes` in as the newest frame-in. False for one above [`FRAME_CAP`].
pub fn write_frame(shared: &impl Shared, bytes: &[u8]) -> bool {
    if bytes.len() > FRAME_CAP {
        return false;
    }
    let seq = shared.word(FRAME_SEQ);
    seq.fetch_add(1, Ordering::AcqRel);
    shared.copy_in(FRAME_AT, bytes);
    shared.word(FRAME_LEN).store(bytes.len() as u64, Ordering::Release);
    seq.fetch_add(1, Ordering::AcqRel);
    true
}

/// The view: copies the frame-in into `out` when it is newer than the one read at sequence
/// `last`, and returns its sequence.
pub fn read_frame(shared: &impl Shared, last: u64, out: &mut Vec<u8>) -> Option<u64> {
    for _ in 0..TRIES {
        let before = shared.word(FRAME_SEQ).load(Ordering::Acquire);
        if before == last {
            return None;
        }
        if !before.is_multiple_of(2) {
            std::hint::spin_loop();
            continue;
        }
        let len = cut(shared.word(FRAME_LEN).load(Ordering::Acquire), FRAME_CAP);
        out.resize(len, 0);
        shared.copy_out(FRAME_AT, out);
        if shared.word(FRAME_SEQ).load(Ordering::Acquire) == before {
            return Some(before);
        }
    }
    None
}

/// The view: puts `bytes` in as paint list `serial` and makes it the front. False for a list
/// above [`PAINT_CAP`].
pub fn write_paint(shared: &impl Shared, serial: u64, bytes: &[u8]) -> bool {
    if bytes.len() > PAINT_CAP {
        return false;
    }
    let front = shared.word(FRONT).load(Ordering::Acquire);
    let back = usize::from(front.is_multiple_of(2) && front != 0);
    shared.copy_in(PAINT_AT[back], bytes);
    shared.word(PAINT_LEN[back]).store(bytes.len() as u64, Ordering::Release);
    shared.word(FRONT).store(serial * 2 + back as u64, Ordering::Release);
    true
}

/// The serial of the newest paint list; 0 before the first. One load, no system call.
pub fn newest_paint(shared: &impl Shared) -> u64 {
    shared.word(FRONT).load(Ordering::Acquire) / 2
}

/// The app: copies the newest paint list into `out` when its serial is above `holds`, and
/// returns the serial.
pub fn read_paint(shared: &impl Shared, holds: u64, out: &mut Vec<u8>) -> Option<u64> {
    for _ in 0..TRIES {
        let front = shared.word(FRONT).load(Ordering::Acquire);
        if front / 2 <= holds {
            return None;
        }
        let buffer = usize::from(!front.is_multiple_of(2));
        let len = cut(shared.word(PAINT_LEN[buffer]).load(Ordering::Acquire), PAINT_CAP);
        out.resize(len, 0);
        shared.copy_out(PAINT_AT[buffer], out);
        if shared.word(FRONT).load(Ordering::Acquire) == front {
            return Some(front / 2);
        }
    }
    None
}

/// A section in this process's own memory: the tests' stand-in for the mapped one.
#[derive(Default)]
pub struct Local {
    words: [AtomicU64; 5],
    bytes: std::sync::Mutex<Vec<u8>>,
}

impl Local {
    pub fn new() -> Self {
        Self { words: Default::default(), bytes: std::sync::Mutex::new(vec![0; LEN]) }
    }

    fn bytes(&self) -> std::sync::MutexGuard<'_, Vec<u8>> {
        self.bytes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Shared for Local {
    fn word(&self, index: usize) -> &AtomicU64 {
        &self.words[index]
    }

    fn copy_out(&self, at: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.bytes()[at..at + out.len()]);
    }

    fn copy_in(&self, at: usize, bytes: &[u8]) {
        self.bytes()[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_frame_in_is_read_once() {
        let section = Local::new();
        let mut out = Vec::new();
        assert_eq!(read_frame(&section, 0, &mut out), None);
        assert!(write_frame(&section, b"one"));
        assert!(write_frame(&section, b"second"));
        assert_eq!(read_frame(&section, 0, &mut out), Some(4));
        assert_eq!(out, b"second");
        assert_eq!(read_frame(&section, 4, &mut out), None);
        assert!(!write_frame(&section, &vec![0; FRAME_CAP + 1]));
    }

    #[test]
    fn paint_lists_alternate_buffers_and_the_reader_takes_only_newer_ones() {
        let section = Local::new();
        let mut out = Vec::new();
        assert_eq!(read_paint(&section, 0, &mut out), None);
        assert!(write_paint(&section, 1, b"first"));
        assert_eq!((read_paint(&section, 0, &mut out), out.as_slice()), (Some(1), &b"first"[..]));
        assert!(write_paint(&section, 2, b"2nd"));
        assert!(write_paint(&section, 3, b"third"));
        assert_eq!(newest_paint(&section), 3);
        assert_eq!((read_paint(&section, 1, &mut out), out.as_slice()), (Some(3), &b"third"[..]));
        assert_eq!(read_paint(&section, 3, &mut out), None);
    }

    #[test]
    fn a_length_above_the_buffer_is_cut_to_it() {
        let section = Local::new();
        assert!(write_paint(&section, 1, b"x"));
        section.word(PAINT_LEN[0]).store(u64::MAX, Ordering::Release);
        let mut out = Vec::new();
        assert_eq!(read_paint(&section, 0, &mut out), Some(1));
        assert_eq!(out.len(), PAINT_CAP);
    }
}
