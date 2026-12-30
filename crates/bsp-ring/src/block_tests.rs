//! A block's bytes (`Block`).

use super::*;
use crate::spill::SPILL_ALIGN;

#[test]
fn a_new_block_is_zeroed_and_its_window_starts_on_the_alignment() {
    let ram = Ram::default();
    for (len, align) in [(4096, 1), (2 * SPILL_ALIGN, SPILL_ALIGN), (3 * SPILL_ALIGN + 512, 512)] {
        let mut block = Block::new(len, align, &ram);
        assert_eq!((block.len(), block.bytes().len()), (len, len));
        assert!(block.bytes().iter().all(|byte| *byte == 0), "zeroed");
        assert_eq!(block.bytes().as_ptr().align_offset(align), 0, "aligned to {align}");
        assert_eq!(block.heap(), byte_len(len + align - 1), "the padding counts as RAM");
        assert_eq!(ram.bytes(), block.heap(), "and it is counted while somebody holds it");
        assert!(!block.is_shared());
        *block.bytes_mut().unwrap().last_mut().unwrap() = 7;
        assert_eq!(block.bytes().last(), Some(&7), "the window is writable to its end");
        let mut shared = block.clone();
        assert!(shared.is_shared() && block.bytes_mut().is_none(), "a shared block is read-only");
    }
}
