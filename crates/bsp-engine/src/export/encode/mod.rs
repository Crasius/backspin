//! The export's encoder: finished frames in, the target's codec out, into the spool.
//!
//! - **The stream.** The hardware encoder through `bsp-encode`, on the adapter vendor's native
//!   SDK (`bsp_encode::encode_support`): NVENC, AMF or oneVPL. The codec, the size, the
//!   frame rate and the bitrate are the export's target (`super::fit::Target`): the clip's own
//!   for "Save with overlay", so the new file is about as large as its source, a preset's
//!   otherwise. The rate control is constant bitrate, or constant quality for a re-encode whose
//!   recording settings name it; every backend has both. The
//!   stream shape is the recorder's: a closed GOP of one second, no B-frames, so packets leave
//!   in frame order and the n-th packet is the n-th frame.
//! - **The codec is the preset's promise.** A graphics card that does not encode it fails the
//!   export with that reason ([`ExportError::NoCodec`]); nothing falls back to another codec.
//! - **The GPU.** The adapter the settings name, else the high-performance one; `bsp-gpu` puts
//!   the process into the below-normal GPU class, so a game's frames go first.
//! - **No frame is dropped.** The recorder drops a frame when the encoder is busy (PL-02); an
//!   export waits instead: for a free output slot, and for a texture the encoder no longer
//!   reads. The wait is the encoder's own, bounded per round ([`ROUND`]) and in all
//!   ([`STALL`]). A paused export waits between two frames, outside these bounds.
//! - **Textures.** A pool of NV12 textures, each registered with the encoder once; a texture
//!   goes back to the pool when the encoder is done with its frame (`Encoder::input_busy`).

mod platform;

use bsp_encode::{
    DrainWait, EncodeError, Encoder, EncoderConfig, InputFormat, InputId, KeyframeRequest,
    MAX_QUEUE_DEPTH, SubmitOutcome,
};
use bsp_gpu::{AdapterChoice, GpuDevice, Lease, OutputFormat, OutputPool, OutputTexture};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{GpuChoice, RateControl, SharpRegions};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use super::ExportError;
use super::picture::blend::Nv12;
use super::spool::Spool;
use platform::Upload;

/// The textures beyond the ones the encoder holds: the one being written and one spare.
const SPARE_TEXTURES: usize = 2;
/// How long one wait for the encoder's oldest frame lasts. Ours.
const ROUND: TimeSpan = TimeSpan::from_millis(50);
/// How long the encoder may make no progress before the export gives up. Ours: a hardware
/// encoder takes milliseconds for a frame, so seconds without one mean a lost device.
const STALL: TimeSpan = TimeSpan::from_secs(10);

/// The stream an export writes (module doc, The stream).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stream {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub rate: RateControl,
}

/// The encoder of one export (module doc).
pub(crate) struct Stage {
    device: GpuDevice,
    encoder: Encoder,
    pool: OutputPool,
    upload: Upload,
    /// Each pool texture's encoder input, registered on first use.
    inputs: Vec<Option<InputId>>,
    /// The textures the encoder may still read.
    held: Vec<(Lease<OutputTexture>, InputId)>,
    submitted: i64,
}

fn encoder_failed(error: &EncodeError) -> ExportError {
    match error {
        EncodeError::CodecUnsupported(codec) => ExportError::NoCodec(*codec),
        error if error.is_unavailable() => ExportError::NoEncoder(error.to_string()),
        error => ExportError::Encoder(error.to_string()),
    }
}

impl Stage {
    /// Opens the GPU and the encoder for `stream`; `adapter` is the settings' adapter, if the
    /// user chose one.
    pub(crate) fn open(stream: Stream, adapter: Option<&GpuChoice>) -> Result<Self, ExportError> {
        let choice = AdapterChoice::of_setting(adapter);
        let gpu = |error: bsp_gpu::GpuError| ExportError::Gpu(error.to_string());
        let device = GpuDevice::new(choice).map_err(gpu)?;
        let support =
            bsp_encode::encode_support(device.device()).map_err(|e| encoder_failed(&e))?;
        let (width, height) = (stream.width, stream.height);
        let config = EncoderConfig {
            codec: stream.codec,
            width,
            height,
            frame_rate: stream.frame_rate,
            rate_control: stream.rate,
            format: InputFormat::Nv12,
            queue_depth: MAX_QUEUE_DEPTH,
            regions: SharpRegions::NONE,
            level: None,
            backend: support.backend,
        };
        let encoder = Encoder::open(device.device(), config).map_err(|e| encoder_failed(&e))?;
        let textures = MAX_QUEUE_DEPTH + SPARE_TEXTURES;
        let size = FrameSize::new(width, height);
        let pool = OutputPool::new(&device, size, OutputFormat::Nv12, textures).map_err(gpu)?;
        let target = pool.textures().first().ok_or(ExportError::Picture("a pool slot"))?;
        let upload = Upload::new(&device, size, target.texture())?;
        Ok(Self {
            device,
            encoder,
            pool,
            upload,
            inputs: vec![None; textures],
            held: Vec::with_capacity(textures),
            submitted: 0,
        })
    }

    /// What a decoder of the new stream starts with (`Encoder::sequence_header`).
    pub(crate) fn sequence_header(&self) -> Result<Vec<u8>, ExportError> {
        self.encoder.sequence_header().map_err(|e| encoder_failed(&e))
    }

    /// Encodes `picture` as the next frame; finished packets go into `spool`.
    pub(crate) fn encode(
        &mut self,
        picture: &Nv12,
        spool: &mut Spool,
        clock: &dyn Clock,
    ) -> Result<(), ExportError> {
        let lease = self.free_texture(spool, clock)?;
        self.upload.send(&self.device, picture, lease.texture().texture())?;
        let slot = self.inputs.get_mut(lease.index()).ok_or(ExportError::Picture("a pool slot"))?;
        let input = if let Some(input) = *slot {
            input
        } else {
            let registered = self.encoder.register(lease.texture().texture());
            *slot.insert(registered.map_err(|e| encoder_failed(&e))?)
        };
        let pts = Timestamp::from_hns(self.submitted);
        let started = clock.now();
        loop {
            let outcome = self.encoder.submit(input, pts, KeyframeRequest::Auto);
            match outcome.map_err(|e| encoder_failed(&e))? {
                SubmitOutcome::Submitted => break,
                SubmitOutcome::Busy => self.drain(DrainWait::Oldest(ROUND), spool)?,
            }
            if clock.now().since(started) > STALL {
                return Err(ExportError::Encoder("the encoder took no frame".to_owned()));
            }
        }
        self.submitted += 1;
        self.held.push((lease, input));
        self.drain(DrainWait::Never, spool)
    }

    /// Ends the stream: every frame still in the encoder goes into `spool`.
    pub(crate) fn finish(self, spool: &mut Spool) -> Result<(), ExportError> {
        let Self { encoder, held, .. } = self;
        let mut written = Ok(());
        let finished = encoder.finish(|packet| {
            if written.is_ok() {
                written = spool.push(packet.data, packet.keyframe);
            }
        });
        drop(held);
        finished.map_err(|e| encoder_failed(&e))?;
        written.map_err(ExportError::Write)
    }

    /// A texture the encoder does not read, waiting for one if all are in flight.
    fn free_texture(
        &mut self,
        spool: &mut Spool,
        clock: &dyn Clock,
    ) -> Result<Lease<OutputTexture>, ExportError> {
        let started = clock.now();
        loop {
            let encoder = &self.encoder;
            self.held.retain(|(_, input)| encoder.input_busy(*input));
            if let Some(lease) = self.pool.acquire() {
                return Ok(lease);
            }
            self.drain(DrainWait::Oldest(ROUND), spool)?;
            if clock.now().since(started) > STALL {
                return Err(ExportError::Encoder("the encoder kept every texture".to_owned()));
            }
        }
    }

    fn drain(&mut self, wait: DrainWait, spool: &mut Spool) -> Result<(), ExportError> {
        let mut written = Ok(());
        let drained = self.encoder.drain(wait, |packet| {
            if written.is_ok() {
                written = spool.push(packet.data, packet.keyframe);
            }
        });
        drained.map_err(|e| encoder_failed(&e))?;
        written.map_err(ExportError::Write)
    }
}
