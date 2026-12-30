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

/// A track opened for several cuts: the parts of a long recording. Its chunks are looked up once,
/// and so is its automatic sensitivity, which takes a pass over the whole track where the header
/// does not name it, as in every recording.
pub struct Cutter<R> {
    src: R,
    index: ChunkIndex,
    auto_counts: u32,
}

impl<R: Read + Seek> Cutter<R> {
    pub fn open(mut src: R) -> Result<Self, ReadError> {
        let index = ChunkIndex::scan(&mut src)?;
        let auto_counts = match index.header().auto_counts {
            Some(counts) => counts,
            None => Overview::scan(&index, &mut src, (0, 0), 0)?.auto_counts,
        };
        Ok(Self { src, index, auto_counts })
    }

    /// Writes the part of the track that belongs to the video cut `[in_at, out_at]` to `dst`. Both
    /// are offsets from the source video's first frame, as the editor's trim has them; `out_at` is
    /// the end of the last kept frame.
    pub fn cut<W: Write>(
        &mut self,
        dst: W,
        in_at: TimeSpan,
        out_at: TimeSpan,
    ) -> Result<W, ReadError> {
        let source = self.index.header();
        let track_ms = |at: TimeSpan| {
            let ms = u32::try_from(at.as_millis().max(0)).unwrap_or(u32::MAX);
            ms.saturating_add(source.lead_ms)
        };
        let (in_ms, out_ms) = (track_ms(in_at), track_ms(out_at).saturating_add(1));
        let lead_ms = in_ms.min(LEAD_MS);
        let from_ms = in_ms - lead_ms;
        let header = Header { lead_ms, auto_counts: Some(self.auto_counts), ..source };
        let mut writer = TrackWriter::new(dst, header)?;
        let mut span = Track::default();
        let end_ms = out_ms.min(self.index.end_ms());
        let mut at_ms = from_ms;
        while at_ms < end_ms {
            let to_ms = at_ms.saturating_add(STEP_MS).min(end_ms);
            self.index.load(&mut self.src, at_ms, to_ms, &mut span)?;
            span.shift_earlier(from_ms);
            writer.append(&span)?;
            at_ms = to_ms;
        }
        Ok(writer.finish()?)
    }
}

/// [`Cutter::cut`] of a track that is cut once.
pub fn cut<R: Read + Seek, W: Write>(
    src: &mut R,
    dst: W,
    in_at: TimeSpan,
    out_at: TimeSpan,
) -> Result<W, ReadError> {
    Cutter::open(src)?.cut(dst, in_at, out_at)
}
