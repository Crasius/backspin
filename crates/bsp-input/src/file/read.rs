//! Reading a companion file: one pass over the chunk headers, then only the chunks a span needs.
//!
//! The bytes come from disk and may be cut off or damaged, so nothing here indexes or unwraps
//! (RS-DONT-04): a file that ends inside a chunk reads up to its last whole chunk, a state byte
//! this build does not know drops its sample, and a wrong magic or a newer version is a
//! [`ReadError`], never a panic.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::io::{self, Read, Seek, SeekFrom};

use bsp_model::clip::overlay::KeyPos;

use super::{
    CHUNK_HEADER_LEN, ChunkKind, DEPTH_HELD_LEN, DEPTH_LIVE, DEPTH_SAMPLE_LEN, HEADER_LEN, Header,
    KEY_SAMPLE_LEN, KIND_KEYS_GUARDED, MAX_CHUNK_MS, MOUSE_SAMPLE_LEN, ReadError, split,
};
use crate::sample::{Buttons, DepthSample, KeySample, KeyState, MouseSample};
use crate::track::Track;

/// Where one chunk lies and what its header says.
#[derive(Clone, Copy, Debug)]
struct ChunkRef {
    /// Where the chunk's bytes after its header start.
    payload_at: u64,
    payload_len: u32,
    t0_ms: u32,
    kind: ChunkKind,
    /// A key chunk: the typing guard holds at its start.
    guarded: bool,
    /// A mouse chunk: the buttons held at its start. A depth chunk: bit 0, the depth is live.
    buttons: u8,
    cum: [i64; 2],
}

/// The chunk headers of one companion file, in the file's order (the parent module's doc).
#[derive(Clone, Debug)]
pub struct ChunkIndex {
    header: Header,
    chunks: Vec<ChunkRef>,
}

impl ChunkIndex {
    /// Reads the header and every whole chunk's header of `src`. Hand it a buffered reader: the
    /// scan reads 24 bytes per chunk and skips the rest.
    pub fn scan<R: Read + Seek>(src: &mut R) -> Result<Self, ReadError> {
        let len = src.seek(SeekFrom::End(0))?;
        src.seek(SeekFrom::Start(0))?;
        let mut raw_header = [0; HEADER_LEN];
        src.read_exact(&mut raw_header).map_err(not_a_track)?;
        let header = Header::from_bytes(raw_header)?;
        let mut chunks = Vec::new();
        let mut at = HEADER_LEN as u64;
        while at + CHUNK_HEADER_LEN as u64 <= len {
            let mut raw = [0; CHUNK_HEADER_LEN];
            src.read_exact(&mut raw)?;
            let (t0, rest) = split::<4, 20>(raw);
            let (count, rest) = split::<2, 18>(rest);
            let ([buttons, kind], rest) = split::<2, 16>(rest);
            let (cum_x, cum_y) = split::<8, 8>(rest);
            let count = u32::from(u16::from_le_bytes(count));
            let payload_at = at + CHUNK_HEADER_LEN as u64;
            // A kind this build does not know cannot be stepped over: the file reads up to it.
            let Some(chunk_kind) = ChunkKind::from_byte(kind) else { break };
            #[expect(clippy::cast_possible_truncation, reason = "lengths of 2 to 8 bytes")]
            let (sample_len, held_len) = match chunk_kind {
                ChunkKind::Mouse => (MOUSE_SAMPLE_LEN as u32, 0),
                ChunkKind::Keys => (KEY_SAMPLE_LEN as u32, 2),
                ChunkKind::Depth => (DEPTH_SAMPLE_LEN as u32, DEPTH_HELD_LEN as u32),
            };
            let payload_len = if chunk_kind == ChunkKind::Mouse {
                count * sample_len
            } else {
                let mut held = [0; 1];
                if src.read_exact(&mut held).is_err() {
                    break;
                }
                let [held] = held;
                1 + u32::from(held) * held_len + count * sample_len
            };
            let end = payload_at + u64::from(payload_len);
            if end > len {
                break;
            }
            chunks.push(ChunkRef {
                payload_at,
                payload_len,
                t0_ms: u32::from_le_bytes(t0),
                kind: chunk_kind,
                guarded: kind == KIND_KEYS_GUARDED,
                buttons,
                cum: [i64::from_le_bytes(cum_x), i64::from_le_bytes(cum_y)],
            });
            src.seek(SeekFrom::Start(end))?;
            at = end;
        }
        Ok(Self { header, chunks })
    }

    pub const fn header(&self) -> Header {
        self.header
    }

    /// Whether the file holds no sample at all.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// A time no sample of the file lies at or after: the last chunk's start plus the longest
    /// time a chunk covers.
    pub fn end_ms(&self) -> u32 {
        self.chunks.last().map_or(0, |chunk| chunk.t0_ms.saturating_add(MAX_CHUNK_MS))
    }

    /// Loads the span `[from_ms, to_ms)` of the track into `out`, with the state at `from_ms`:
    /// the chunks that overlap it and, per kind, the one before, whose samples give that state.
    pub fn load<R: Read + Seek>(
        &self,
        src: &mut R,
        from_ms: u32,
        to_ms: u32,
        out: &mut Track,
    ) -> Result<(), ReadError> {
        out.clear();
        out.keys_recorded = self.header.keys_recorded;
        out.depth_recorded = self.header.depth_recorded;
        out.end_ms = u32::MAX;
        let mut bytes = Vec::new();
        for kind in ChunkKind::ALL {
            let of_kind = || self.chunks.iter().filter(move |chunk| chunk.kind == kind);
            // The last chunk that starts at or before the span, else the first one after it.
            let before = of_kind().take_while(|chunk| chunk.t0_ms <= from_ms).count();
            let mut first = true;
            for chunk in of_kind().skip(before.saturating_sub(1)) {
                if chunk.t0_ms >= to_ms && !first {
                    break;
                }
                src.seek(SeekFrom::Start(chunk.payload_at))?;
                bytes.resize(chunk.payload_len as usize, 0);
                src.read_exact(&mut bytes)?;
                match kind {
                    ChunkKind::Mouse => read_mouse(chunk, &bytes, first, out),
                    ChunkKind::Keys => read_keys(chunk, &bytes, first, out),
                    ChunkKind::Depth => read_depth(chunk, &bytes, first, out),
                }
                first = false;
            }
        }
        out.crop(from_ms, to_ms);
        (out.start_ms, out.end_ms) = (from_ms, to_ms.max(from_ms));
        Ok(())
    }
}

/// A file too short for a header is no track; any other failure is the reader's.
fn not_a_track(error: io::Error) -> ReadError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        ReadError::NotATrack
    } else {
        ReadError::Io(error)
    }
}

/// Appends a mouse chunk's samples to `out`; the first chunk also gives the state at its start.
fn read_mouse(chunk: &ChunkRef, bytes: &[u8], first: bool, out: &mut Track) {
    if first {
        (out.cum, out.buttons) = (chunk.cum, Buttons::from_bits(chunk.buttons));
    }
    for &[t0, t1, x0, x1, y0, y1, buttons, wheel] in bytes.as_chunks::<MOUSE_SAMPLE_LEN>().0 {
        out.mouse.push(MouseSample {
            t_ms: chunk.t0_ms.saturating_add(u32::from(u16::from_le_bytes([t0, t1]))),
            dx: i16::from_le_bytes([x0, x1]),
            dy: i16::from_le_bytes([y0, y1]),
            buttons: Buttons::from_bits(buttons),
            wheel: wheel.cast_signed(),
        });
    }
}

/// Appends a key chunk's samples to `out`; the first chunk also gives the state at its start.
fn read_keys(chunk: &ChunkRef, bytes: &[u8], first: bool, out: &mut Track) {
    let Some((&held_count, rest)) = bytes.split_first() else { return };
    let Some((held, samples)) = rest.split_at_checked(usize::from(held_count) * 2) else { return };
    if first {
        out.guarded = chunk.guarded;
        let keys = held.as_chunks::<2>().0.iter();
        out.held.extend(keys.map(|raw| KeyPos::from_bits(u16::from_le_bytes(*raw))));
    }
    for &[t0, t1, k0, k1, vkey, state] in samples.as_chunks::<KEY_SAMPLE_LEN>().0 {
        let Some(state) = KeyState::from_byte(state) else { continue };
        out.keys.push(KeySample {
            t_ms: chunk.t0_ms.saturating_add(u32::from(u16::from_le_bytes([t0, t1]))),
            key: KeyPos::from_bits(u16::from_le_bytes([k0, k1])),
            vkey,
            state,
        });
    }
}

/// Appends a depth chunk's samples to `out`; the first chunk also gives the state at its start.
fn read_depth(chunk: &ChunkRef, bytes: &[u8], first: bool, out: &mut Track) {
    let Some((&held_count, rest)) = bytes.split_first() else { return };
    let held_len = usize::from(held_count) * DEPTH_HELD_LEN;
    let Some((held, samples)) = rest.split_at_checked(held_len) else { return };
    if first {
        out.depth_live = chunk.buttons & DEPTH_LIVE != 0;
        for &[k0, k1, d0, d1] in held.as_chunks::<DEPTH_HELD_LEN>().0 {
            let key = KeyPos::from_bits(u16::from_le_bytes([k0, k1]));
            out.depths.push((key, u16::from_le_bytes([d0, d1])));
        }
    }
    for &[t0, t1, k0, k1, d0, d1] in samples.as_chunks::<DEPTH_SAMPLE_LEN>().0 {
        out.depth.push(DepthSample {
            t_ms: chunk.t0_ms.saturating_add(u32::from(u16::from_le_bytes([t0, t1]))),
            key: KeyPos::from_bits(u16::from_le_bytes([k0, k1])),
            depth: u16::from_le_bytes([d0, d1]),
        });
    }
}

/// Reads a whole companion file: its header and its track from time 0 to its last sample.
pub fn read<R: Read + Seek>(src: &mut R) -> Result<(Header, Track), ReadError> {
    let index = ChunkIndex::scan(src)?;
    let mut track = Track::default();
    index.load(src, 0, u32::MAX, &mut track)?;
    let last_mouse = track.mouse.last().map_or(0, |sample| sample.t_ms.saturating_add(1));
    let last_key = track.keys.last().map_or(0, |sample| sample.t_ms.saturating_add(1));
    let last_depth = track.depth.last().map_or(0, |sample| sample.t_ms.saturating_add(1));
    track.end_ms = last_mouse.max(last_key).max(last_depth);
    Ok((index.header, track))
}
