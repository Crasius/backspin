//! The process's heap, counted: every allocation goes through the system allocator as before, and
//! [`live_bytes`] says how many bytes are allocated right now. The frame stats overlay shows it,
//! and memory walkthroughs check that a closed clip gives its memory back (UM-02).
//!
//! The count covers what Rust code allocates (the app, egui, the decoders), not the memory the
//! graphics driver or system libraries allocate.
//! Counting costs one relaxed atomic add per allocation and free. Tests also count what a thread
//! asked for (`asked_by_thread`).
//!
//! This crate owns the process's `#[global_allocator]`: a binary or test that links it installs
//! no other.
#![expect(unsafe_code, reason = "a global allocator implements the unsafe GlobalAlloc trait")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// Bytes allocated and not yet freed, as the callers asked for them.
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Bytes the process holds on the heap right now.
pub fn live_bytes() -> usize {
    LIVE.load(Ordering::Relaxed)
}

#[cfg(feature = "test-support")]
thread_local! {
    static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Bytes this thread has asked for so far, whatever it gave back since: what a piece of work
/// builds, also when it keeps nothing.
#[cfg(feature = "test-support")]
pub fn asked_by_thread() -> usize {
    ASKED.with(std::cell::Cell::get)
}

fn added(bytes: usize) {
    LIVE.fetch_add(bytes, Ordering::Relaxed);
    #[cfg(feature = "test-support")]
    ASKED.with(|asked| asked.set(asked.get() + bytes));
}

fn removed(bytes: usize) {
    LIVE.fetch_sub(bytes, Ordering::Relaxed);
}

/// The system allocator with a running count of the bytes it handed out.
struct CountingAllocator;

// SAFETY: every method forwards to `System` with the caller's arguments unchanged and returns its
// result unchanged; the count is a side effect that never touches the memory.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            added(layout.size());
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            added(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` came from this allocator (that is, from `System`) with `layout`.
        unsafe { System.dealloc(pointer, layout) };
        removed(layout.size());
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `pointer` came from `System` with `layout`; the caller upholds `realloc`'s
        // contract for `new_size`.
        let moved = unsafe { System.realloc(pointer, layout, new_size) };
        if !moved.is_null() {
            if new_size >= layout.size() {
                added(new_size - layout.size());
            } else {
                removed(layout.size() - new_size);
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::live_bytes;

    /// Another test thread may allocate meanwhile: a block far larger than any test's churn
    /// shows up and goes away.
    #[test]
    fn counts_a_block_while_it_lives() {
        const BLOCK: usize = 256 * 1024 * 1024;
        let before = live_bytes();
        // Zeroed: the system hands out untouched pages, so the block costs no real memory.
        let block = std::hint::black_box(vec![0_u8; BLOCK]);
        let during = live_bytes();
        assert!(during >= before + BLOCK / 2, "{before} -> {during}");
        drop(block);
        let after = live_bytes();
        assert!(after + BLOCK / 2 <= during, "{during} -> {after}");
    }
}
