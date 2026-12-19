//! A block's bytes, and the measurement behind how a new block gets them (`Block::new`).
//!
//! `cargo test --release -p bsp-ring --lib block_allocation_measure -- --ignored --nocapture`
//! prints, for SSD mode's block (4 MiB and its alignment padding) and memory mode's largest
//! (16 MiB), how long each way of making zeroed, shareable bytes takes and how long the first
//! write of all of them takes after it. The ring opens a new block inside a push, under its lock
//! (PL-01), until the pool is warm.

use std::sync::Arc;

use bsp_model::time::{Clock, QpcClock, TimeSpan};

use super::*;

#[test]
fn a_new_block_is_zeroed_and_its_window_starts_on_the_alignment() {
    for (len, align) in [(4096, 1), (2 * SPILL_ALIGN, SPILL_ALIGN), (3 * SPILL_ALIGN + 512, 512)] {
        let mut block = Block::new(len, align);
        assert_eq!((block.len(), block.bytes().len()), (len, len));
        assert!(block.bytes().iter().all(|byte| *byte == 0), "zeroed");
        assert_eq!(block.bytes().as_ptr().align_offset(align), 0, "aligned to {align}");
        assert_eq!(block.heap(), byte_len(len + align - 1), "the padding counts as RAM");
        assert!(!block.is_shared());
        *block.bytes_mut().unwrap().last_mut().unwrap() = 7;
        assert_eq!(block.bytes().last(), Some(&7), "the window is writable to its end");
        let mut shared = block.clone();
        assert!(shared.is_shared() && block.bytes_mut().is_none(), "a shared block is read-only");
    }
}

/// Mean and longest of `rounds` in µs.
fn spread(rounds: &[TimeSpan]) -> String {
    let us = |span: TimeSpan| span.as_hns() / 10;
    let total: i64 = rounds.iter().map(|round| us(*round)).sum();
    let longest = rounds.iter().copied().max().unwrap_or_default();
    format!("mean {} us, longest {} us", total / i64::try_from(rounds.len()).unwrap(), us(longest))
}

/// Times `make` and the first write of all its bytes (`fill`), 20 times, each on a fresh buffer.
fn measure<T>(name: &str, make: impl Fn() -> T, fill: impl Fn(&mut T)) {
    let clock = QpcClock;
    let (mut news, mut first_writes) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        let start = clock.now();
        let mut buffer = make();
        let between = clock.now();
        fill(&mut buffer);
        news.push(between.since(start));
        first_writes.push(clock.now().since(between));
    }
    println!("  {name}: new {}; first write {}", spread(&news), spread(&first_writes));
}

#[test]
#[ignore = "measure: release build"]
fn block_allocation_measure() {
    for (label, len, align) in
        [("SSD mode, 4 MiB", 4 << 20, SPILL_ALIGN), ("memory mode, 16 MiB", 16 << 20, 1)]
    {
        let bytes = len + align - 1;
        println!("{label}:");
        measure(
            "bytes collected into an Arc<[u8]>",
            || std::iter::repeat_n(0_u8, bytes).collect::<Arc<[u8]>>(),
            |buffer| Arc::get_mut(buffer).unwrap().fill(1),
        );
        measure(
            "a zeroed Vec copied into an Arc<[u8]>",
            || Arc::<[u8]>::from(vec![0_u8; bytes]),
            |buffer| Arc::get_mut(buffer).unwrap().fill(1),
        );
        measure(
            "Block::new (a zeroed Vec moved into an Arc)",
            || Block::new(len, align),
            |block| block.bytes_mut().unwrap().fill(1),
        );
    }
}
