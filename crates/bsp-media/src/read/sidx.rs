//! The segment index (`sidx`, ISO/IEC 14496-12, 8.16.3) of a DASH rendition: the layout a
//! video platform streams, `ftyp`, `moov`, `sidx`, then one `moof` and its `mdat` per
//! subsegment.
//!
//! - **Why the walk follows it.** Without an index the walk reads a header per top-level box,
//!   two reads per fragment (`moof`, then `mdat`'s header to step over it). The `sidx` names
//!   where every subsegment starts and how long it is, so the walk ([`super::walk`]) reads each
//!   fragment's `moof` with one read of [`FRAGMENT_HEAD`] bytes at the place the index names and
//!   never touches an `mdat`. Over a source that maps a read onto a ranged request of its size
//!   (an add-on's own fetch), opening a rendition costs one small request per fragment and no
//!   byte of any sample; a stored [`Layout`](super::Layout) of it costs none.
//! - **What it trusts.** The index says where a subsegment is; the `moof` inside says where its
//!   samples are, and those go through the same parser as in a plain walk. A subsegment that holds
//!   no `moof`, or an index whose subsegments run past the file, ends in an error or a truncated
//!   file as the walk's own rules say; a nested index (a reference to another `sidx`) is
//!   refused as unsupported: no platform this app streams from writes one.
//! - **Seeking.** Once open, a rendition seeks like any fragmented file, by its sample table;
//!   the index has done its work at the open.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::{Reader, parse_header};
use crate::error::{MediaError, Result};
use crate::read::source::{ByteSource, read_exact_at};
use crate::read::walk::MAX_MOOF;

/// The bytes read at the start of a subsegment, enough for the `moof` of a few seconds of video
/// in one read (our own: 300 samples at 16 bytes in `trun` are 4.8 KB). A larger `moof` costs a
/// second read for the rest.
pub(super) const FRAGMENT_HEAD: u64 = 16 << 10;
/// References an index may name (our own bound against hostile files: a ten-hour rendition in
/// five-second fragments has 7,200).
const MAX_REFERENCES: usize = 1 << 20;
/// `reference_type` 1: the reference points at another `sidx`.
const NESTED: u32 = 0x8000_0000;

/// One subsegment the index names: its first byte in the file and its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Subsegment {
    pub offset: u64,
    pub size: u64,
}

/// The subsegments of the `sidx` whose body is `body` and whose box ends at file offset `end`.
pub(super) fn parse_sidx(body: &[u8], end: u64) -> Result<Vec<Subsegment>> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_header()?;
    r.u32()?; // reference_ID
    r.u32()?; // timescale
    let first_offset = if version == 0 {
        r.u32()?; // earliest_presentation_time
        u64::from(r.u32()?)
    } else {
        r.u64()?;
        r.u64()?
    };
    r.u16()?; // reserved
    let count = usize::from(r.u16()?);
    if count > MAX_REFERENCES || count.saturating_mul(12) > r.remaining() {
        return Err(MediaError::Truncated("sidx references"));
    }
    let mut offset = end.checked_add(first_offset).ok_or(MediaError::Malformed("sidx offset"))?;
    let mut subsegments = Vec::with_capacity(count);
    for _ in 0..count {
        let reference = r.u32()?;
        r.u32()?; // subsegment_duration
        r.u32()?; // starts_with_SAP, SAP_type, SAP_delta_time
        if reference & NESTED != 0 {
            return Err(MediaError::Unsupported("a nested segment index"));
        }
        let size = u64::from(reference & !NESTED);
        if size == 0 {
            return Err(MediaError::Malformed("sidx subsegment of no bytes"));
        }
        subsegments.push(Subsegment { offset, size });
        offset = offset.checked_add(size).ok_or(MediaError::Malformed("sidx size"))?;
    }
    Ok(subsegments)
}

/// The `moof` of `subsegment` in a file of `size` bytes: its offset and body, read with one read
/// of at most [`FRAGMENT_HEAD`] bytes where it fits (module doc). `None` when the subsegment runs
/// past the end of the file (a torn tail).
pub(super) fn fragment_moof(
    source: &dyn ByteSource,
    subsegment: Subsegment,
    size: u64,
) -> Result<Option<(u64, Vec<u8>)>> {
    let end = subsegment.offset.saturating_add(subsegment.size);
    if end > size {
        return Ok(None);
    }
    let mut at = subsegment.offset;
    let (mut held, mut held_at) = (Vec::new(), at);
    // Boxes before the `moof` (`styp`, `prft`, `emsg`) are stepped over.
    while at < end {
        let ahead = usize::try_from((end - at).min(FRAGMENT_HEAD)).unwrap_or(0);
        let start = usize::try_from(at - held_at).unwrap_or(usize::MAX);
        if held.get(start..).is_none_or(|rest| rest.len() < ahead.min(16)) {
            held = vec![0; ahead];
            read_exact_at(source, &mut held, at)?;
            held_at = at;
        }
        let start = usize::try_from(at - held_at).unwrap_or(usize::MAX);
        let bytes = held.get(start..).unwrap_or_default();
        let header = parse_header(&mut Reader::new(bytes))?;
        let box_end = header.size.map_or(end, |box_size| at.saturating_add(box_size));
        if box_end > end {
            return Err(MediaError::Malformed("a box across a sidx subsegment's end"));
        }
        if &header.kind == b"moof" {
            let body_at = at + u64::from(header.header_len);
            if box_end - body_at > MAX_MOOF {
                return Err(MediaError::TooLarge("moof"));
            }
            let body_len =
                usize::try_from(box_end - body_at).map_err(|_| MediaError::TooLarge("moof"))?;
            let from = usize::from(header.header_len);
            if let Some(body) = bytes.get(from..from.saturating_add(body_len)) {
                return Ok(Some((at, body.to_vec())));
            }
            let mut body = vec![0; body_len];
            read_exact_at(source, &mut body, body_at)?;
            return Ok(Some((at, body)));
        }
        at = box_end;
    }
    Err(MediaError::Malformed("a sidx subsegment without a moof"))
}
