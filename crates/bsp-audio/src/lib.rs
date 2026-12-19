//! WASAPI capture of the game, the other apps and the microphone, QPC stamps, resampling, AAC
//! encoding (`docs/architecture.md`, step 6).
//!
//! Three tracks, each its own WASAPI stream on its own thread ([`AudioCapture`]): the game's
//! process tree and everything except it through process loopback, and the microphone. Every
//! track leaves this crate as a gap-free stream of 48 kHz interleaved stereo `f32` in
//! [`AudioBlock`]s whose frame `n` sits at `start + n / 48000` on the QPC timeline (PL-04), so
//! a track's sample count is its clock:
//!
//! ```text
//! WASAPI packet ─► SourceFormat::to_stereo ─► Timeline (gaps, overlaps, drift) ─► Resampler
//!   (QPC stamp)        (mic formats)            (silence when nothing arrives)    (mic only)
//!   ─► AudioBlock ─► AudioProducer ═ rtrb ═► AudioConsumer ─► AacEncoder ─► AacPacket
//!                     (capture thread)        (encoder thread)     (MF AAC-LC, QPC time)
//! ```
//!
//! - [`timeline`]: the gap-free position, pure and tested over an hour of synthetic stamps.
//! - [`resample`]: polyphase windowed sinc from any common microphone rate to 48 kHz.
//! - [`TrackAssembler`]: format conversion, timeline and resampler for one track, pure.
//! - [`audio_queue`]: the bounded SPSC hand-over from a capture thread to the encoder thread;
//!   overflow is counted and comes out as silence on the right time, never as a shift (PL-02).
//! - [`AacEncoder`]: the Media Foundation AAC encoder that ships with Windows, its priming
//!   delay and its `AudioSpecificConfig` for the MP4 `esds` box.
//! - [`AudioCapture`]: the capture threads, event-driven, MMCSS, with device-loss restart.
//! - [`LevelMeter`]: the microphone's peak level per twentieth of a second, for the Audio page's
//!   test bar; the engine runs it on a capture of its own only while the app asks for it.
//!
//! Only WASAPI is used to see a game (AC-01): process loopback reads the mix Windows makes of
//! the game's streams, endpoint loopback the mix of an output device; nothing touches the game
//! process. The FFI lives in `platform/`.
//!
//! # What is captured
//!
//! Three sources, each a [`CaptureSource`]; the engine opens the ones the settings enable, and
//! nothing here opens anything else:
//!
//! - **The game, always.** [`CaptureSource::GameTree`]: process loopback in the include-tree
//!   mode, the render streams of the game's process and its children [docs:
//!   `PROCESS_LOOPBACK_MODE`]. Voice chat, music and the system sounds are not in it, so this
//!   track is the game's sound alone, unless it fell back to the whole system (below).
//! - **Other apps, only when turned on.** [`CaptureSource::AllButTree`]: process loopback in the
//!   exclude-tree mode, everything the PC plays except the game's tree [docs:
//!   `PROCESS_LOOPBACK_MODE`]. Off by default; it keeps Discord or music apart from the game on
//!   a track of its own.
//! - **The microphone, only when turned on.** [`CaptureSource::Microphone`]: a capture endpoint,
//!   the default one or the one the user chose. Off by default.
//!
//! Only as a fallback: [`CaptureSource::WholeSystem`], the endpoint loopback of the default
//! output device, which puts every app into one track. The game track opens it only when this
//! Windows has no process loopback (before Windows 10 build 20348), and the engine then leaves
//! the other-apps track out, which would repeat the mix. No virtual audio device is
//! installed or needed; every loopback mode is Windows' own, and the user sees nothing of them
//! in the sound settings.

mod aac;
mod assembler;
mod capture;
mod convert;
mod error;
mod meter;
mod platform;
mod queue;
pub mod resample;
pub mod timeline;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;

pub use aac::{AAC_FRAME, AAC_PRIMING, AacBitrate, AacEncoder, AacPacket};
pub use assembler::{Packet, PacketData, TrackAssembler};
pub use capture::{AudioCapture, CaptureSource, CaptureStats};
pub use convert::{SampleKind, SourceFormat};
pub use error::AudioError;
pub use meter::{LevelMeter, METER_FRAMES};
pub use platform::devices::list_capture_devices;
pub use queue::{
    AudioConsumer, AudioProducer, CHUNK_FRAMES, QUEUE_CHUNKS, QueueStats, audio_queue,
};

/// The rate of every track this crate delivers.
pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved channels of every track this crate delivers (left, right).
pub const CHANNELS: usize = 2;

/// A run of frames of one track.
#[derive(Clone, Copy, Debug)]
pub struct AudioBlock<'a> {
    pub track: AudioTrackKind,
    /// The capture time of the first frame on the QPC timeline. Blocks of a track are
    /// contiguous: the next block starts where this one ends.
    pub time: Timestamp,
    /// Interleaved stereo at [`SAMPLE_RATE`]: `L R L R ...`.
    pub frames: &'a [f32],
}

impl AudioBlock<'_> {
    pub fn frame_count(&self) -> usize {
        self.frames.len() / CHANNELS
    }
}

/// Where a capture thread delivers its blocks. It runs on the capture thread, so it must not
/// block or allocate (PL-01, PL-03); [`AudioProducer`] is the one the engine uses.
pub trait AudioSink: Send {
    fn push(&mut self, block: AudioBlock<'_>);

    /// The capture stopped; hand on whatever is still buffered.
    fn finish(&mut self) {}
}
