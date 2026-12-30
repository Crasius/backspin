//! The replay buffer: the encoded video and audio packets of the last minutes,
//! in RAM or with their closed blocks on the SSD, ready to become a clip without re-encoding.
//!
//! - **Arena.** [`ReplayRing::push_video`] and [`ReplayRing::push_audio`] copy each packet into
//!   fixed-size blocks (memory mode: 1/64 of the budget, between 1 and 16 MiB; SSD mode: the block
//!   size the engine chose). A packet never spans two blocks, so a clip writer gets every packet
//!   as one `&[u8]`; one that does not fit the rest of the newest block starts the next, at the
//!   cost of that block's tail (a few percent at 100 Mbps). A packet larger than a block gets a
//!   block of its own size (counted as a jumbo block; at 100 Mbps and 1.5 GB it would be 190
//!   times an average frame). Freed blocks return to a pool, so after the first fill pushing and
//!   evicting allocate nothing (RS-ENG-02, PL-03).
//! - **Storage**. Memory mode keeps every block in RAM. SSD mode ([`ReplayRing::with_spill`],
//!   module `spill`) hands each closed block to a spill thread that writes it to a slot of one
//!   file through a [`SlotStore`]; RAM keeps the head, the blocks being written and a small pool.
//!   A block the disk cannot take waits in RAM, counted, up to a limit for the blocks of all
//!   rings of that disk ([`RamLimit`]); past it the oldest that wait are given up in whole groups
//!   of pictures, and the hole is known (module `spill`, The limit).
//! - **Index.** Each block names the records of its packets, which lie in chunks of a fixed size
//!   (module `records`), and knows the bounds of each stream (video, each audio track of
//!   [`AudioTrackKind`]) in it (module `block`); beside them the ring keeps only the pts of every
//!   keyframe. A record is 16 bytes, so 144 fps with three tracks take 4.5 KB a second, in RAM in
//!   both modes. Packets of a stream arrive in pts order; one
//!   that does not is dropped and counted. An eviction and a snapshot touch blocks, so what they
//!   cost under the ring's lock follows the blocks, not the packets in them.
//! - **Capacity and overflow policy (RS-ENG-03).** Drop the oldest, in whole GOPs: after each
//!   push the ring evicts the oldest GOP (video from its keyframe to the next, with the audio
//!   before the next keyframe) while its blocks in use exceed the budget or the time after the
//!   oldest GOP still covers `max_span` (the last GOP of a stretch counts up to its last video
//!   packet, not across the hole after it, so a hole longer than `max_span` evicts the whole
//!   earlier stretch). So it holds `max_span` plus less than one GOP when the budget allows, and
//!   its blocks stay within the budget plus one block. Video frames are dropped (counted) from a
//!   lost packet to the next keyframe, since they cannot be decoded without it. Every count is
//!   in [`RingStats`] for `bsp-engine`'s statistics (PL-02).
//! - **Stretches** (several games at once: a game out of focus parks its ring). A ring
//!   whose encoder stops for a while ([`ReplayRing::park`]) and later runs again holds a hole in
//!   time. A clip over the hole would show the frame before it for the hole's length, since an MP4
//!   sample lasts until the next one, so the ring keeps its packets in stretches: a stretch
//!   begins at the ring's oldest keyframe and at the first keyframe pushed after a park (a flag
//!   beside that keyframe's entry in the index), and ends at the last video packet before the
//!   next stretch begins; the newest stretch is open unless the ring is parked. Nothing else
//!   marks them: they leave with their GOPs by the eviction below, so they need no list of their
//!   own, no bound and nothing allocated on a push. A clip lies inside one stretch:
//!   [`ReplayRing::snapshot`] takes an anchor (the moment the clip must show) and cuts its window
//!   to the stretch that holds the anchor, else to the first that begins after it inside the
//!   window, else gives none. [`ReplayRing::span`] sums the stretches and leaves the holes out.
//!   A ring never parked is one stretch and behaves as before.
//! - **New limits while it runs** ([`ReplayRing::set_limits`]). The ring takes another byte
//!   budget and span and keeps its packets: it evicts down to them at once, oldest GOPs first,
//!   as a push would. Memory mode hands the pooled blocks above a smaller budget back
//!   ([`Released`]) for the caller to free outside its lock, and takes the blocks of a larger
//!   one from the allocator as it fills, once (the same warm-up as a new ring's). The block size
//!   stays the one the ring was made with, so a budget many times larger keeps small blocks: more
//!   of them, and more packets that need a block of their own. SSD mode gets the slots of a
//!   larger budget; the caller makes the file that long first (a store that cannot take them
//!   keeps their blocks in RAM, counted). The slots of a smaller budget stay in the file,
//!   unused. RAM holds the same few blocks either way.
//! - **Why blocks are reference counted.** A clip writer reads a [`Snapshot`] for a second or more
//!   while the ring keeps recording and evicting. The snapshot holds an `Arc` of each RAM block
//!   its packets live in, one of each chunk of records and a hold on each disk slot, so eviction
//!   drops only the ring's reference: the block or slot is freed when the last writer is done,
//!   and the ring allocates a replacement block or takes another slot meanwhile (counted). Ring
//!   and writer share no lock and no RAM packet is copied for the clip (RS-PERF-06); disk blocks
//!   are read whole into a few reusable buffers ([`PacketReader`]). Shared blocks are never
//!   written again: a snapshot closes the newest block, and the next packet starts a fresh one.
//!
//! The ring is owned by one thread at a time (the ring writer, PL-01); a snapshot is `Send` and
//! moves to the clip writer. Time is the QPC [`Timestamp`] of `bsp-model` (PL-04).
//!
//! [`AudioTrackKind`]: bsp_model::clip::AudioTrackKind
//! [`Timestamp`]: bsp_model::time::Timestamp
#![forbid(unsafe_code)]

mod arena;
mod block;
mod records;
mod ring;
mod snapshot;
mod spill;

pub use ring::{CutGap, FrameKind, Released, ReplayRing, RingStats};
pub use snapshot::{PacketKind, PacketReader, Packets, READ_CACHE, Snapshot, SnapshotPacket};
pub use spill::{RamLimit, SPILL_ALIGN, SPILL_QUEUE, SlotStore, SpillWorker, spill_slots};

#[cfg(test)]
#[path = "ring_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "spill_tests.rs"]
mod spill_tests;

#[cfg(test)]
#[path = "limits_tests.rs"]
mod limits_tests;
