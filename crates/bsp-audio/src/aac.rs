//! AAC-LC encoding of a track through the Media Foundation encoder.
//!
//! - **Packets and time.** One [`AacPacket`] per 1024 input frames ([`AAC_FRAME`]). The encoder
//!   anchors at the first block's stamp; packet `k` gets `pts = k * 1024 - AAC_PRIMING` in
//!   48 kHz frames from the first input frame, and `time = origin + pts / 48000` on the QPC
//!   timeline, the time of the first input frame its decoded output stands for. The input must
//!   be contiguous (the queue guarantees it); a block that is not counts in
//!   [`AacEncoder::misaligned_blocks`].
//! - **Priming.** The decoded stream lags the encoder's input by [`AAC_PRIMING`] frames, and
//!   for the Media Foundation encoder that is zero: it compensates its own delay, so packet
//!   `k` decodes to input frames `k * 1024 ..`, and `ceil(frames / 1024)` packets cover the
//!   input (measured on Windows 11 build 26300, decoded with symphonia 0.6.1, in
//!   `tests/aac_round_trip.rs`, which pins the value). The MP4 writer puts
//!   `media_time = AAC_PRIMING` in the track's edit list; a Windows build with another delay
//!   fails that test instead of shifting the audio.
//! - **Bitrate.** The documented rates are 96, 128, 160 and 192 kbps; Windows 11 build 26300
//!   also accepts 256 and 320 kbps, which the documentation does not list (measured in
//!   `platform::mf`). [`AacBitrate`] keeps to the documented four and
//!   [`AacBitrate::nearest`] maps the setting into them.
//! - **Steady state.** The MF input and output samples are made once and reused; per packet
//!   nothing is allocated (`tests/steady_state.rs`). The encoder is not `Send`: it holds COM
//!   objects, so the encoder thread creates it.

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, TimeBase};

use crate::error::AudioError;
use crate::platform::mf::{INPUT_FRAMES, MfAac, PCM_FRAME_BYTES};
use crate::{AudioBlock, CHANNELS, SAMPLE_RATE};

/// Frames per AAC packet.
pub const AAC_FRAME: u32 = 1024;
/// Frames the decoded stream lags the input (the encoder delay), the MP4 edit list's
/// `media_time`. Zero for the Windows MF encoder, measured and pinned by
/// `tests/aac_round_trip.rs`.
pub const AAC_PRIMING: u32 = 0;

/// The bitrates the encoder accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AacBitrate {
    Kbps96,
    Kbps128,
    Kbps160,
    Kbps192,
}

impl AacBitrate {
    pub const ALL: [Self; 4] = [Self::Kbps96, Self::Kbps128, Self::Kbps160, Self::Kbps192];

    /// The accepted rate closest to `rate`; a tie goes to the lower one.
    pub fn nearest(rate: Bitrate) -> Self {
        let distance = |b: Self| b.bitrate().as_bps().abs_diff(rate.as_bps());
        Self::ALL.into_iter().min_by_key(|&b| (distance(b), b)).unwrap_or(Self::Kbps192)
    }

    pub const fn bitrate(self) -> Bitrate {
        Bitrate::from_kbps(match self {
            Self::Kbps96 => 96,
            Self::Kbps128 => 128,
            Self::Kbps160 => 160,
            Self::Kbps192 => 192,
        })
    }

    const fn bytes_per_second(self) -> u32 {
        self.bitrate().as_bps() / 8
    }
}

/// One AAC frame (a raw `raw_data_block()`, no ADTS header).
#[derive(Clone, Copy, Debug)]
pub struct AacPacket<'a> {
    /// The start in 48 kHz frames from the first input frame: `k * 1024 - AAC_PRIMING`.
    pub pts: i64,
    /// The QPC time of the input frame at `pts`.
    pub time: Timestamp,
    pub data: &'a [u8],
}

/// An AAC-LC encoder for one 48 kHz stereo track.
pub struct AacEncoder {
    mf: MfAac,
    bitrate: AacBitrate,
    base: TimeBase,
    origin: Option<Timestamp>,
    input_frames: u64,
    packets: u64,
    misaligned: u64,
}

impl AacEncoder {
    /// An encoder at the accepted bitrate nearest to `bitrate`.
    pub fn new(bitrate: Bitrate) -> Result<Self, AudioError> {
        let bitrate = AacBitrate::nearest(bitrate);
        Ok(Self {
            mf: MfAac::new(bitrate.bytes_per_second())?,
            bitrate,
            base: TimeBase::new(1, SAMPLE_RATE),
            origin: None,
            input_frames: 0,
            packets: 0,
            misaligned: 0,
        })
    }

    pub fn bitrate(&self) -> AacBitrate {
        self.bitrate
    }

    /// The `AudioSpecificConfig` for the MP4 `esds` box (`[0x11, 0x90]`: AAC-LC, 48 kHz, stereo).
    pub fn audio_specific_config(&self) -> &[u8] {
        self.mf.asc()
    }

    /// Blocks whose stamp was more than one frame away from where the input stood.
    pub fn misaligned_blocks(&self) -> u64 {
        self.misaligned
    }

    /// Encodes a block; `f` gets every packet that completes.
    pub fn encode(
        &mut self,
        block: AudioBlock<'_>,
        mut f: impl FnMut(AacPacket<'_>),
    ) -> Result<(), AudioError> {
        let origin = *self.origin.get_or_insert(block.time);
        let expected = origin + self.span(self.input_frames);
        if (block.time - expected).abs() > self.span(1) {
            self.misaligned += 1;
        }
        for piece in block.frames.chunks(INPUT_FRAMES * CHANNELS) {
            let frames = (piece.len() / CHANNELS) as u64;
            let time = self.span(self.input_frames).as_hns();
            let duration = self.span(frames).as_hns();
            let Self { mf, base, packets, .. } = self;
            let mut emit = |data: &[u8]| emit_packet(*base, origin, packets, data, &mut f);
            mf.feed(time, duration, |bytes| write_pcm16(piece, bytes), &mut emit)?;
            self.input_frames += frames;
        }
        Ok(())
    }

    /// Ends the stream: `f` gets the packets the encoder still holds.
    pub fn finish(mut self, mut f: impl FnMut(AacPacket<'_>)) -> Result<(), AudioError> {
        let origin = self.origin.unwrap_or_default();
        let Self { mf, base, packets, .. } = &mut self;
        mf.drain(&mut |data: &[u8]| emit_packet(*base, origin, packets, data, &mut f))
    }

    fn span(&self, frames: u64) -> TimeSpan {
        let frames = i64::try_from(frames).unwrap_or(i64::MAX);
        self.base.span_of(frames).unwrap_or(TimeSpan::ZERO)
    }
}

fn emit_packet(
    base: TimeBase,
    origin: Timestamp,
    packets: &mut u64,
    data: &[u8],
    f: &mut impl FnMut(AacPacket<'_>),
) {
    let index = i64::try_from(*packets).unwrap_or(i64::MAX);
    let pts = index.saturating_mul(i64::from(AAC_FRAME)) - i64::from(AAC_PRIMING);
    let time = origin + base.span_of(pts).unwrap_or(TimeSpan::ZERO);
    f(AacPacket { pts, time, data });
    *packets += 1;
}

/// Writes `frames` as 16-bit little-endian PCM into `out`, rounding and clamping; returns the
/// bytes written (whole frames only).
fn write_pcm16(frames: &[f32], out: &mut [u8]) -> usize {
    let samples = frames.len().min(out.len() / PCM_FRAME_BYTES * CHANNELS);
    for (sample, bytes) in frames[..samples].iter().zip(out.as_chunks_mut::<2>().0) {
        #[expect(clippy::cast_possible_truncation, reason = "clamped to the i16 range first")]
        let value = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        *bytes = value.to_le_bytes();
    }
    samples * 2
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::AudioTrackKind;
    use bsp_model::time::{Clock, QpcClock};

    use super::*;

    #[test]
    fn settings_bitrates_map_into_the_encoder_set() {
        let cases =
            [(96, AacBitrate::Kbps96), (112, AacBitrate::Kbps96), (120, AacBitrate::Kbps128)];
        let more =
            [(150, AacBitrate::Kbps160), (192, AacBitrate::Kbps192), (320, AacBitrate::Kbps192)];
        for (kbps, want) in cases.into_iter().chain(more) {
            assert_eq!(AacBitrate::nearest(Bitrate::from_kbps(kbps)), want, "{kbps} kbps");
        }
    }

    #[test]
    fn pcm16_rounds_clamps_and_writes_whole_frames() {
        let mut out = [0xAA_u8; 10];
        let written = write_pcm16(&[0.5, -1.5, 1.0, f32::NAN, 0.25, 0.25], &mut out);
        assert_eq!(written, 8, "two whole frames fit into ten bytes");
        let values: Vec<i16> =
            out[..8].as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
        assert_eq!(values, [16_384, -32_767, 32_767, 0]);
        assert_eq!(out[8..], [0xAA, 0xAA]);
    }

    /// Seconds of audio per pass of [`bench_pcm16_and_aac_cost`].
    const BENCH_SECONDS: u32 = 10;
    /// Passes of each measurement; the fastest is the cost, the others met preemption.
    const BENCH_PASSES: usize = 5;

    #[test]
    #[ignore = "bench: release mode on request, `cargo test --release -p bsp-audio --lib -- \
                --ignored bench --nocapture`"]
    fn bench_pcm16_and_aac_cost() {
        let noise = noise(BENCH_SECONDS);
        let silence = vec![0.0; noise.len()];
        let mut out = [0_u8; INPUT_FRAMES * PCM_FRAME_BYTES];
        let pcm = fastest(|| {
            timed(|| {
                for piece in noise.chunks(INPUT_FRAMES * CHANNELS) {
                    std::hint::black_box(write_pcm16(std::hint::black_box(piece), &mut out));
                }
            })
        });
        println!("write_pcm16: {:.3} ms per second of audio", per_audio_second(pcm));
        for (name, signal) in [("silence", &silence), ("noise", &noise)] {
            let took = fastest(|| {
                let mut encoder = AacEncoder::new(Bitrate::from_kbps(192)).unwrap();
                timed(|| encode_all(&mut encoder, signal))
            });
            println!("AAC encode of {name}: {:.3} ms per second of audio", per_audio_second(took));
        }
    }

    /// `seconds` of 48 kHz stereo noise in `[-0.5, 0.5)` from a fixed xorshift seed.
    fn noise(seconds: u32) -> Vec<f32> {
        let samples = usize::try_from(seconds * SAMPLE_RATE).unwrap() * CHANNELS;
        let mut state = 0x2545_F491_u32;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            f32::from(u16::try_from(state >> 16).unwrap()) / 65_536.0 - 0.5
        };
        (0..samples).map(|_| next()).collect()
    }

    /// Encodes `signal` in blocks of one AAC frame, as the engine's audio thread gets them.
    fn encode_all(encoder: &mut AacEncoder, signal: &[f32]) {
        let base = TimeBase::new(1, SAMPLE_RATE);
        let mut bytes = 0;
        for (k, frames) in signal.chunks(INPUT_FRAMES * CHANNELS).enumerate() {
            let offset = base.span_of(i64::try_from(k * INPUT_FRAMES).unwrap()).unwrap();
            let time = Timestamp::from_hns(0) + offset;
            let block = AudioBlock { track: AudioTrackKind::Game, time, frames };
            encoder.encode(block, |packet| bytes += packet.data.len()).unwrap();
        }
        std::hint::black_box(bytes);
    }

    fn timed(f: impl FnOnce()) -> TimeSpan {
        let start = QpcClock.now();
        f();
        QpcClock.now().since(start)
    }

    fn fastest(mut pass: impl FnMut() -> TimeSpan) -> TimeSpan {
        (0..BENCH_PASSES).map(|_| pass()).min().unwrap()
    }

    fn per_audio_second(took: TimeSpan) -> f64 {
        took.as_secs_f64() * 1_000.0 / f64::from(BENCH_SECONDS)
    }
}
