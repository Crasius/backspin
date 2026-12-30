//! [`HeldParts`]: what the cache has of a clip, for a download of the whole clip to this PC. The user
//! trims a clip in the editor, whose stream has brought a part or all of it already: those bytes are
//! read from the disk, and only the rest comes over the line.
//!
//! They are proven with the others: the download holds the whole file against the copy
//! (`crate::transfer::download`, Proof).

use std::os::windows::fs::FileExt as _;
use std::sync::Arc;

use bsp_model::ids::ClipId;

use super::StreamSetup;
use super::cache::{Cache, ClipCache, ObjectTag};
use crate::CloudCopy;
use crate::target::{ByteRange, Sink};

/// The parts of one clip that are on this PC; nothing drops them while it lives.
pub struct HeldParts(ClipCache);

impl std::fmt::Debug for HeldParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeldParts").field(&self.0.dir()).finish()
    }
}

impl HeldParts {
    /// What `cache` has of `copy`, the copy of `clip`; `None` for nothing.
    pub fn of(cache: &Arc<Cache>, clip: ClipId, copy: &CloudCopy) -> Option<Self> {
        Self::cut_by(cache, clip, copy, &StreamSetup::default())
    }

    /// [`Self::of`] for blocks a stream of `setup` brought.
    pub(super) fn cut_by(
        cache: &Arc<Cache>,
        clip: ClipId,
        copy: &CloudCopy,
        setup: &StreamSetup,
    ) -> Option<Self> {
        cache.view_held(clip, &ObjectTag::of(copy, setup)).map(Self)
    }

    /// Hands `into` the bytes of `range` from its start that are here in a row: how many, or how many
    /// from its start are to come over the line.
    pub(crate) fn give(&self, range: ByteRange, into: &mut dyn Sink) -> Result<u64, u64> {
        let (file, mut at, len) = self.0.lies(range.start, range.len)?;
        let mut left = usize::try_from(len).unwrap_or(usize::MAX);
        let mut given = 0;
        while left > 0 {
            let room = into.room();
            let most = left.min(room.len());
            // A file that does not read is no reason to fail: the line has the bytes too.
            let read = file.seek_read(room.get_mut(..most).unwrap_or_default(), at);
            let read = read.ok().filter(|read| *read > 0).ok_or(range.len - given)?;
            let bytes = u64::try_from(read).unwrap_or(0);
            (at, left, given) = (at + bytes, left - read, given + bytes);
            if into.came(read).is_err() {
                // The sink knows why: the caller asks it.
                return Ok(given);
            }
        }
        Ok(given)
    }
}
