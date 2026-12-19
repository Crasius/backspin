//! Writing a companion file: the header once, then chunks, one write per chunk.
//!
//! The writer carries the state every chunk header needs (the summed counts, the buttons and
//! keys held, the typing guard, the depths and whether they are live) from sample to sample,
//! so a caller only hands it spans in time order. The first span brings the state at its own
//! start, which the writer puts down as
//! chunks without samples where it is not the empty state; later spans continue from what the
//! writer wrote.

use std::io::{self, Write};

use bsp_model::clip::overlay::KeySet;

use super::{
    CHUNK_HEADER_LEN, DEPTH_LIVE, DEPTH_SAMPLE_LEN, Header, KEY_SAMPLE_LEN, KIND_DEPTH, KIND_KEYS,
    KIND_KEYS_GUARDED, KIND_MOUSE, MAX_CHUNK_MS, MAX_CHUNK_SAMPLES, MOUSE_SAMPLE_LEN,
};
use crate::sample::{Buttons, DepthSample, KeySample, MouseSample};
use crate::track::{DepthState, Track, apply_key, step};

/// Writes one companion file (module doc).
pub struct TrackWriter<W: Write> {
    out: W,
    started: bool,
    cum: [i64; 2],
    buttons: Buttons,
    keys: (KeySet, bool),
    depth: DepthState,
    /// The bytes of the chunk being made.
    chunk: Vec<u8>,
}

impl<W: Write> TrackWriter<W> {
    /// Starts a file on `out` with its header.
    pub fn new(mut out: W, header: Header) -> io::Result<Self> {
        out.write_all(&header.to_bytes())?;
        Ok(Self {
            out,
            started: false,
            cum: [0; 2],
            buttons: Buttons::NONE,
            keys: (KeySet::EMPTY, false),
            depth: DepthState::default(),
            chunk: Vec::with_capacity(CHUNK_HEADER_LEN + MAX_CHUNK_SAMPLES * MOUSE_SAMPLE_LEN),
        })
    }

    /// Appends `span`'s samples as chunks. Spans come in time order, in track time; a span
    /// without samples writes nothing.
    pub fn append(&mut self, span: &Track) -> io::Result<()> {
        if !self.started {
            self.started = true;
            (self.cum, self.buttons) = (span.cum, span.buttons);
            self.keys = (KeySet::of(&span.held), span.guarded);
            self.depth = DepthState::at_start(span);
            self.state_chunks(span.start_ms)?;
        }
        let (mut mouse, mut keys) = (span.mouse.as_slice(), span.keys.as_slice());
        let mut depth = span.depth.as_slice();
        loop {
            // The kind whose next sample is the earliest writes its chunk; the mouse goes
            // before the keys and the keys before the depth at the same time.
            let next = [
                mouse.first().map(|s| (s.t_ms, KIND_MOUSE)),
                keys.first().map(|s| (s.t_ms, KIND_KEYS)),
                depth.first().map(|s| (s.t_ms, KIND_DEPTH)),
            ];
            match next.into_iter().flatten().min() {
                None => return Ok(()),
                Some((at, KIND_MOUSE)) => mouse = self.mouse_chunk(mouse, at)?,
                Some((at, KIND_KEYS)) => keys = self.key_chunk(keys, at)?,
                Some((at, _)) => depth = self.depth_chunk(depth, at)?,
            }
        }
    }

    /// Flushes the file and hands the sink back.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.flush()?;
        Ok(self.out)
    }

    /// Writes what the first span starts with as chunks without samples, so a button or a key
    /// that is held through the whole file, and a sum the file never adds to, are still read.
    fn state_chunks(&mut self, t0_ms: u32) -> io::Result<()> {
        if self.cum != [0; 2] || !self.buttons.is_empty() {
            self.mouse_chunk(&[], t0_ms)?;
        }
        if !self.keys.0.is_empty() || self.keys.1 {
            self.key_chunk(&[], t0_ms)?;
        }
        if self.depth.live || self.depth.pressed().next().is_some() {
            self.depth_chunk(&[], t0_ms)?;
        }
        Ok(())
    }

    fn header(&mut self, t0_ms: u32, count: usize, buttons: Buttons, kind: u8) {
        self.chunk.clear();
        self.chunk.extend(t0_ms.to_le_bytes());
        self.chunk.extend(u16::try_from(count).unwrap_or(u16::MAX).to_le_bytes());
        self.chunk.extend([buttons.bits(), kind]);
    }

    /// Writes the first chunk of `samples`, which starts at `t0_ms`, and returns the rest.
    fn mouse_chunk<'a>(
        &mut self,
        samples: &'a [MouseSample],
        t0_ms: u32,
    ) -> io::Result<&'a [MouseSample]> {
        let (chunk, rest) = samples.split_at(chunk_len(samples.iter().map(|s| s.t_ms), t0_ms));
        self.header(t0_ms, chunk.len(), self.buttons, KIND_MOUSE);
        let [x, y] = self.cum;
        self.chunk.extend(x.to_le_bytes());
        self.chunk.extend(y.to_le_bytes());
        for sample in chunk {
            self.chunk.extend(dt(sample.t_ms, t0_ms));
            self.chunk.extend(sample.dx.to_le_bytes());
            self.chunk.extend(sample.dy.to_le_bytes());
            self.chunk.extend([sample.buttons.bits(), sample.wheel.cast_unsigned()]);
            self.cum = step(self.cum, sample);
            self.buttons = sample.buttons;
        }
        debug_assert_eq!(self.chunk.len(), CHUNK_HEADER_LEN + chunk.len() * MOUSE_SAMPLE_LEN);
        self.out.write_all(&self.chunk)?;
        Ok(rest)
    }

    /// Writes the first chunk of `samples`, which starts at `t0_ms`, and returns the rest.
    fn key_chunk<'a>(
        &mut self,
        samples: &'a [KeySample],
        t0_ms: u32,
    ) -> io::Result<&'a [KeySample]> {
        let (chunk, rest) = samples.split_at(chunk_len(samples.iter().map(|s| s.t_ms), t0_ms));
        let kind = if self.keys.1 { KIND_KEYS_GUARDED } else { KIND_KEYS };
        self.header(t0_ms, chunk.len(), Buttons::NONE, kind);
        self.chunk.extend([0; 16]);
        let held = self.keys.0;
        self.chunk.push(u8::try_from(held.len()).unwrap_or(u8::MAX));
        for key in held.iter().take(usize::from(u8::MAX)) {
            self.chunk.extend(key.bits().to_le_bytes());
        }
        let start = self.chunk.len();
        for sample in chunk {
            self.chunk.extend(dt(sample.t_ms, t0_ms));
            self.chunk.extend(sample.key.bits().to_le_bytes());
            self.chunk.extend([sample.vkey, sample.state as u8]);
            apply_key(&mut self.keys, *sample);
        }
        debug_assert_eq!(self.chunk.len(), start + chunk.len() * KEY_SAMPLE_LEN);
        self.out.write_all(&self.chunk)?;
        Ok(rest)
    }

    /// Writes the first chunk of `samples`, which starts at `t0_ms`, and returns the rest.
    fn depth_chunk<'a>(
        &mut self,
        samples: &'a [DepthSample],
        t0_ms: u32,
    ) -> io::Result<&'a [DepthSample]> {
        let (chunk, rest) = samples.split_at(chunk_len(samples.iter().map(|s| s.t_ms), t0_ms));
        let live = Buttons::from_bits(if self.depth.live { DEPTH_LIVE } else { 0 });
        self.header(t0_ms, chunk.len(), live, KIND_DEPTH);
        self.chunk.extend([0; 16]);
        let pressed = self.depth;
        let count = pressed.pressed().take(usize::from(u8::MAX)).count();
        self.chunk.push(u8::try_from(count).unwrap_or(u8::MAX));
        for (key, depth) in pressed.pressed().take(count) {
            self.chunk.extend(key.bits().to_le_bytes());
            self.chunk.extend(depth.to_le_bytes());
        }
        let start = self.chunk.len();
        for sample in chunk {
            self.chunk.extend(dt(sample.t_ms, t0_ms));
            self.chunk.extend(sample.key.bits().to_le_bytes());
            self.chunk.extend(sample.depth.to_le_bytes());
            self.depth.apply(*sample);
        }
        debug_assert_eq!(self.chunk.len(), start + chunk.len() * DEPTH_SAMPLE_LEN);
        self.out.write_all(&self.chunk)?;
        Ok(rest)
    }
}

/// How many of the samples at `times`, the first of which is at `t0_ms`, one chunk takes.
fn chunk_len(times: impl Iterator<Item = u32>, t0_ms: u32) -> usize {
    times.take(MAX_CHUNK_SAMPLES).take_while(|t| t.saturating_sub(t0_ms) < MAX_CHUNK_MS).count()
}

/// A sample's time from its chunk's start, as the file holds it.
fn dt(t_ms: u32, chunk_ms: u32) -> [u8; 2] {
    u16::try_from(t_ms.saturating_sub(chunk_ms)).unwrap_or(u16::MAX).to_le_bytes()
}

/// Writes `track`, a whole track from its time 0, as one file on `out`.
pub fn write<W: Write>(out: W, header: Header, track: &Track) -> io::Result<W> {
    let mut writer = TrackWriter::new(out, header)?;
    writer.append(track)?;
    writer.finish()
}
