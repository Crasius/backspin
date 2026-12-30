//! A global allocator that counts allocations on the threads that ask for it (RS-ENG-02).
//!
//! Counting is per thread: a test enables it around the steps it measures, so allocations of
//! the test harness's other threads do not count. The thread-local state is const-initialised,
//! so reading it never allocates (an allocating thread-local inside `alloc` would recurse).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
    static HELD: Cell<i64> = const { Cell::new(0) };
}

/// Install in a test binary: `#[global_allocator] static A: CountingAllocator = CountingAllocator;`
pub struct CountingAllocator;

/// Notes an allocation (`count` 1) or a release (0) that leaves `bytes` more on the heap.
fn note(count: u64, bytes: i64) {
    // try_with: during thread teardown the slots may be gone; an allocation then is not ours.
    let counting = COUNTING.try_with(Cell::get).unwrap_or(false);
    if counting {
        let _counted = COUNT.try_with(|c| c.set(c.get() + count));
        let _held = HELD.try_with(|own| own.set(own.get() + bytes));
    }
}

fn signed(bytes: usize) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

// SAFETY: every method forwards to `System` with the caller's layout and pointer unchanged; the
// counting touches only const-initialised thread-locals and never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(1, signed(layout.size()));
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract; forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(1, signed(layout.size()));
        // SAFETY: as in `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(1, signed(new_size) - signed(layout.size()));
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract; forwarded unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(0, -signed(layout.size()));
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract; forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Runs `f` and returns its result with the number of allocations (including reallocations)
/// it made on this thread. Counts only when [`CountingAllocator`] is the global allocator.
pub fn count_allocations<R>(f: impl FnOnce() -> R) -> (R, u64) {
    COUNT.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    let result = f();
    COUNTING.with(|c| c.set(false));
    (result, COUNT.with(Cell::get))
}

/// Runs `f` and returns its result with the bytes this thread has on the heap for it: what `f`
/// allocated and did not release. Counts as [`count_allocations`] does.
pub fn count_held<R>(f: impl FnOnce() -> R) -> (R, i64) {
    HELD.with(|own| own.set(0));
    let (result, _count) = count_allocations(f);
    (result, HELD.with(Cell::get))
}
