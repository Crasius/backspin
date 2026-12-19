//! Device sample formats and their conversion to interleaved stereo `f32`.
//!
//! Loopback streams arrive as the 48 kHz float stereo we request. A microphone arrives in its
//! shared-mode mix format: float or integer PCM, mono, stereo or a multi-channel array. Mono
//! is duplicated to both sides; with more than two channels the first two (front left and
//! right in WAVE channel order) are kept, because a downmix of an array microphone's raw
//! elements is not a better stereo picture. The bytes come from the device, so nothing here
//! indexes or panics on them.
#![warn(clippy::indexing_slicing)]

use crate::error::AudioError;

/// `WAVE_FORMAT_PCM` (mmreg.h).
pub const WAVE_FORMAT_PCM: u16 = 1;
/// `WAVE_FORMAT_IEEE_FLOAT` (mmreg.h).
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// How one sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    F32,
    I16,
    /// 24-bit integer in 3 bytes.
    I24,
    /// 32-bit integer; also 24 valid bits left-aligned in 32.
    I32,
}

impl SampleKind {
    const fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::F32 | Self::I32 => 4,
        }
    }

    /// One little-endian sample as `f32` in `[-1, 1]`; a short slice decodes as silence.
    fn decode(self, b: &[u8]) -> f32 {
        match (self, b) {
            (Self::F32, &[b0, b1, b2, b3]) => f32::from_le_bytes([b0, b1, b2, b3]),
            (Self::I16, &[b0, b1]) => f32::from(i16::from_le_bytes([b0, b1])) / 32_768.0,
            // Shifted into the top of an i32 so the sign extends, then scaled like I32.
            (Self::I24, &[b0, b1, b2]) => i32_to_f32(i32::from_le_bytes([0, b0, b1, b2])),
            (Self::I32, &[b0, b1, b2, b3]) => i32_to_f32(i32::from_le_bytes([b0, b1, b2, b3])),
            _ => 0.0,
        }
    }
}

/// A capture stream's format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceFormat {
    pub rate: u32,
    pub channels: u16,
    pub kind: SampleKind,
}

impl SourceFormat {
    /// The format loopback streams are opened with.
    pub const FLOAT_STEREO_48K: Self = Self { rate: 48_000, channels: 2, kind: SampleKind::F32 };

    /// The format from a `WAVEFORMATEX`'s fields, with `tag` already resolved from an
    /// extensible format's sub-format to `WAVE_FORMAT_PCM` or `WAVE_FORMAT_IEEE_FLOAT`.
    pub fn from_wave(
        tag: u16,
        channels: u16,
        rate: u32,
        bits: u16,
        block_align: u16,
    ) -> Result<Self, AudioError> {
        let kind = match (tag, bits) {
            (WAVE_FORMAT_IEEE_FLOAT, 32) => Some(SampleKind::F32),
            (WAVE_FORMAT_PCM, 16) => Some(SampleKind::I16),
            (WAVE_FORMAT_PCM, 24) => Some(SampleKind::I24),
            (WAVE_FORMAT_PCM, 32) => Some(SampleKind::I32),
            _ => None,
        };
        let unsupported = AudioError::UnsupportedFormat { tag, bits, channels, rate };
        let Some(kind) = kind else { return Err(unsupported) };
        let format = Self { rate, channels, kind };
        let aligned = usize::from(block_align) == format.bytes_per_frame();
        if channels == 0 || rate == 0 || !aligned {
            return Err(unsupported);
        }
        Ok(format)
    }

    pub fn bytes_per_frame(self) -> usize {
        usize::from(self.channels) * self.kind.bytes()
    }

    /// Appends the whole frames in `bytes` to `out` as interleaved stereo; a trailing partial
    /// frame is ignored.
    pub fn to_stereo(self, bytes: &[u8], out: &mut Vec<f32>) {
        let width = self.kind.bytes();
        let frame_bytes = self.bytes_per_frame();
        if frame_bytes == 0 {
            return;
        }
        for frame in bytes.chunks_exact(frame_bytes) {
            let left = frame.get(..width).map_or(0.0, |b| self.kind.decode(b));
            let right = if self.channels == 1 {
                left
            } else {
                frame.get(width..2 * width).map_or(0.0, |b| self.kind.decode(b))
            };
            out.push(left);
            out.push(right);
        }
    }
}

#[expect(clippy::cast_possible_truncation, reason = "audio samples need no more than f32")]
fn i32_to_f32(value: i32) -> f32 {
    (f64::from(value) / 2_147_483_648.0) as f32
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{Clock, QpcClock};

    use super::*;

    fn decode(format: SourceFormat, bytes: &[u8]) -> Vec<f32> {
        let mut out = Vec::new();
        format.to_stereo(bytes, &mut out);
        out
    }

    #[test]
    fn device_formats_decode_to_stereo_f32() {
        let f32_stereo = [0.5_f32.to_le_bytes(), (-0.25_f32).to_le_bytes()].concat();
        assert_eq!(decode(SourceFormat::FLOAT_STEREO_48K, &f32_stereo), [0.5, -0.25]);

        let mono16 = SourceFormat { rate: 44_100, channels: 1, kind: SampleKind::I16 };
        let bytes = [16_384_i16.to_le_bytes(), i16::MIN.to_le_bytes()].concat();
        assert_eq!(decode(mono16, &bytes), [0.5, 0.5, -1.0, -1.0]);

        // 24-bit packed: 0x400000 is +0.5, 0xC00000 is -0.5.
        let stereo24 = SourceFormat { rate: 48_000, channels: 2, kind: SampleKind::I24 };
        assert_eq!(decode(stereo24, &[0, 0, 0x40, 0, 0, 0xC0]), [0.5, -0.5]);

        // Four channels: only the first two survive; a trailing partial frame is ignored.
        let quad32 = SourceFormat { rate: 48_000, channels: 4, kind: SampleKind::I32 };
        let frame = [i32::MIN / 2, i32::MAX, 7, 7].map(i32::to_le_bytes).concat();
        let mut bytes = frame.clone();
        bytes.extend_from_slice(&frame[..5]);
        let out = decode(quad32, &bytes);
        assert_eq!(out.len(), 2);
        assert!((out[0] + 0.5).abs() < 1e-7 && (out[1] - 1.0).abs() < 1e-7);
    }

    #[test]
    fn wave_fields_map_to_formats_and_odd_ones_are_refused() {
        let float = SourceFormat::from_wave(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 32, 8).unwrap();
        assert_eq!(float, SourceFormat::FLOAT_STEREO_48K);
        let mono = SourceFormat::from_wave(WAVE_FORMAT_PCM, 1, 16_000, 16, 2).unwrap();
        assert_eq!(mono.kind, SampleKind::I16);
        // 8-bit PCM, a wrong block alignment and zero channels are refused.
        assert!(SourceFormat::from_wave(WAVE_FORMAT_PCM, 1, 8_000, 8, 1).is_err());
        assert!(SourceFormat::from_wave(WAVE_FORMAT_PCM, 2, 48_000, 16, 2).is_err());
        assert!(SourceFormat::from_wave(WAVE_FORMAT_IEEE_FLOAT, 0, 48_000, 32, 0).is_err());
    }

    #[test]
    #[ignore = "bench: release mode on request, `cargo test --release -p bsp-audio --lib -- \
                --ignored bench --nocapture`"]
    fn bench_to_stereo_cost() {
        const SECONDS: usize = 10;
        let mono16 = SourceFormat { rate: 48_000, channels: 1, kind: SampleKind::I16 };
        for (name, format) in
            [("float stereo", SourceFormat::FLOAT_STEREO_48K), ("i16 mono", mono16)]
        {
            let bytes: Vec<u8> = (0..48_000 * SECONDS * format.bytes_per_frame())
                .map(|i| u8::try_from(i % 251).unwrap())
                .collect();
            let mut out = Vec::with_capacity(48_000 * SECONDS * 2);
            // 10 ms per call, the size of a WASAPI period.
            let piece = 480 * format.bytes_per_frame();
            let took = (0..5)
                .map(|_| {
                    out.clear();
                    let start = QpcClock.now();
                    for chunk in bytes.chunks(piece) {
                        format.to_stereo(std::hint::black_box(chunk), &mut out);
                    }
                    QpcClock.now().since(start)
                })
                .min()
                .unwrap();
            std::hint::black_box(&out);
            let ms = took.as_secs_f64() * 1_000.0 / f64::from(u32::try_from(SECONDS).unwrap());
            println!("to_stereo of {name}: {ms:.3} ms per second of audio");
        }
    }
}
