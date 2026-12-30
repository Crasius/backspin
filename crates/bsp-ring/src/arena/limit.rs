//! What the arena does at the limit of its RAM (`crate::spill`, The limit): what a packet is short
//! of, which blocks giving up would win and which it takes, and whether a clip leaves the ring
//! enough to go on.

use bsp_model::time::Timestamp;

use super::{Arena, Entry, SSD_RAM_BLOCKS, Stored};
use crate::block::byte_len;

/// The RAM a clip leaves for the ring at the limit (`crate::spill`, The limit): the blocks SSD
/// mode works with while its drive keeps up.
const LIVE_BLOCKS: u64 = SSD_RAM_BLOCKS;

/// The packets of blocks given up at the RAM limit: the pts of the first and of the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lost {
    pub(crate) from: Timestamp,
    pub(crate) to: Timestamp,
}

/// What a packet of `len` bytes at `pts` needs beyond the RAM limit; 0 when it finds room. A
/// packet with a block of its own takes the pool's bytes ([`Arena::open_jumbo`]), any other
/// one of its blocks.
pub(crate) fn short_of(arena: &Arena, pts: Timestamp, len: usize) -> u64 {
    let Some(limit) = arena.limit else { return 0 };
    let is_jumbo = len > arena.block_size;
    if !is_jumbo && (arena.head_takes(pts, len) || !arena.pool.is_empty()) {
        return 0;
    }
    let block = if is_jumbo { len } else { arena.block_size + arena.align - 1 };
    let held = arena.total.bytes().saturating_sub(arena.pooled);
    (held + byte_len(block)).saturating_sub(limit)
}

/// The RAM that giving up every block that may be given up frees.
pub(crate) fn reclaimable(arena: &mut Arena) -> u64 {
    (0..arena.closed()).filter_map(|index| may_give_up(arena, index)).sum()
}

/// Gives up the oldest block in RAM that is neither the head, nor under a write, nor shared
/// with a snapshot, and with it every such block after it whose packets are all older than
/// the first keyframe after it, which `next_key` finds: they are of no use without it. `None`
/// when there is no such block.
pub(crate) fn give_up(
    arena: &mut Arena,
    next_key: impl Fn(Timestamp) -> Option<Timestamp>,
) -> Option<Lost> {
    let mut at = (0..arena.closed()).find(|&index| may_give_up(arena, index).is_some())?;
    let mut lost = drop_block(arena, at)?;
    let key = next_key(lost.to);
    let depends = |entry: &Entry| key.is_none_or(|key| entry.index.is_before(key));
    while at < arena.closed() && arena.entries.get(at).is_some_and(depends) {
        if may_give_up(arena, at).is_some()
            && let Some(more) = drop_block(arena, at)
        {
            lost.from = lost.from.min(more.from);
            lost.to = lost.to.max(more.to);
        } else {
            at += 1;
        }
    }
    arena.trim_records();
    Some(lost)
}

/// The RAM that giving up the block at `index` frees; `None` when nobody may: a snapshot
/// reads it, the drive writes it, or its bytes are gone from RAM.
fn may_give_up(arena: &mut Arena, index: usize) -> Option<u64> {
    match &mut arena.entries.get_mut(index)?.stored {
        Stored::Ram { block } => (!block.is_shared()).then(|| block.heap()),
        Stored::Writing { .. } | Stored::Disk { .. } => None,
    }
}

/// Takes the block at `index`, which may be given up, out of the ring; its RAM goes to the
/// pool, for the packet that needs it.
fn drop_block(arena: &mut Arena, index: usize) -> Option<Lost> {
    let (from, to) = arena.entries.get(index)?.index.span()?;
    let Entry { stored: Stored::Ram { block }, seq, index, size, .. } =
        arena.entries.remove(index)?
    else {
        return None;
    };
    arena.payload -= index.payload();
    arena.counts.packets_given_up += index.run().len;
    arena.counts.blocks_given_up += 1;
    arena.in_use = arena.in_use.saturating_sub(size);
    arena.ram = arena.ram.saturating_sub(block.heap());
    if block.len() == arena.block_size {
        arena.pooled += block.heap();
        arena.pool.push(block);
    }
    arena.forget_waiting(seq);
    Some(Lost { from, to })
}

/// The RAM of this ring's own blocks and its pool; `None` in memory mode, which shares no limit.
pub(crate) fn owned(arena: &Arena) -> Option<u64> {
    arena.limit.map(|_| arena.ram + arena.pooled)
}

/// Whether the rings of this drive but the one that holds `owned` have more than half the RAM all
/// of them may.
pub(crate) fn is_past_half(arena: &Arena, owned: u64) -> bool {
    arena.limit.is_some_and(|limit| arena.total.bytes().saturating_sub(owned) > limit / 2)
}

/// Whether a snapshot of the blocks `first..=last` leaves the ring enough RAM to go on at the
/// limit: what no give-up can free (the head, the blocks snapshots share, those under a write
/// and these) and the rest of the [`LIVE_BLOCKS`] stay within it. A block under a write is no
/// live one here: the drive that brought the ring to its limit may never finish it.
pub(super) fn admits(arena: &mut Arena, first: usize, last: usize) -> bool {
    let (Some(limit), true) = (arena.limit, arena.spill.is_some()) else { return true };
    let block = byte_len(arena.block_size + arena.align - 1);
    // While the drive keeps up, RAM holds a few blocks and no look at them is needed.
    if arena.total.bytes() + LIVE_BLOCKS * block <= limit {
        return true;
    }
    let head = arena.closed();
    let free: u64 =
        (0..first).chain(last + 1..head).filter_map(|index| may_give_up(arena, index)).sum();
    let kept = arena.total.bytes().saturating_sub(arena.pooled + free);
    // The head goes on taking packets unless this snapshot shares it.
    let live = u64::from(last < head);
    kept + (LIVE_BLOCKS - live) * block <= limit
}
