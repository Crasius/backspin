//! The companion's side of the editor's lossless saves ("Save as new clip", "Trim this clip"):
//! the part of a track that belongs to a cut video, as a file of its own.
//!
//! The cut keeps the track from [`LEAD_MS`] before the in point to the out point, sets the new
//! lead, and starts its first chunks with the source's state at that moment: the summed counts,
//! the buttons and keys held, the typing guard, the depths of the keys that are not at rest and
//! whether the depth is live. It also writes the source's automatic
//! sensitivity into the header. So the overlay at a kept frame is the same picture before and
//! after the cut, for every look.

use std::io::{Read, Seek, Write};

use bsp_model::time::TimeSpan;

use super::{ChunkIndex, Header, LEAD_MS, Overview, ReadError, TrackWriter};
use crate::track::Track;

/// The track time one step of a cut holds in memory: at most 480 KB of mouse samples.
const STEP_MS: u32 = 60_000;

/// Writes the part of the track in `src` that belongs to the video cut `[in_at, out_at]` to
/// `dst`. Both are offsets from the source video's first frame, as the editor's trim has them;
/// `out_at` is the end of the last kept frame.
pub fn cut<R: Read + Seek, W: Write>(
    src: &mut R,
    dst: W,
    in_at: TimeSpan,
    out_at: TimeSpan,
) -> Result<W, ReadError> {
    let index = ChunkIndex::scan(src)?;
    let source = index.header();
    let track_ms = |at: TimeSpan| {
        let ms = u32::try_from(at.as_millis().max(0)).unwrap_or(u32::MAX);
        ms.saturating_add(source.lead_ms)
    };
    let (in_ms, out_ms) = (track_ms(in_at), track_ms(out_at).saturating_add(1));
    let lead_ms = in_ms.min(LEAD_MS);
    let from_ms = in_ms - lead_ms;
    let auto_counts = match source.auto_counts {
        Some(counts) => counts,
        None => Overview::scan(&index, src, (0, 0), 0)?.auto_counts,
    };
    let header = Header { lead_ms, auto_counts: Some(auto_counts), ..source };
    let mut writer = TrackWriter::new(dst, header)?;
    let mut span = Track::default();
    let end_ms = out_ms.min(index.end_ms());
    let mut at_ms = from_ms;
    while at_ms < end_ms {
        let to_ms = at_ms.saturating_add(STEP_MS).min(end_ms);
        index.load(src, at_ms, to_ms, &mut span)?;
        span.shift_earlier(from_ms);
        writer.append(&span)?;
        at_ms = to_ms;
    }
    Ok(writer.finish()?)
}
