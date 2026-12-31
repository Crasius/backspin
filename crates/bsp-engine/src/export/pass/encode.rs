//! The export's encoder: pictures made on the card in, the target's codec out, on their way into the
//! spool.
//!
//! - **The stream.** The hardware encoder through `bsp-encode`, on the adapter vendor's native
//!   SDK (`bsp_encode::backend_of`): NVENC, AMF or oneVPL. The codec, the size, the
//!   frame rate and the bitrate are the export's target (`crate::export::fit::Target`): the clip's own
//!   for "Save with overlay", so the new file is about as large as its source, a preset's
//!   otherwise. The rate control is constant bitrate, or constant quality for a re-encode whose
//!   recording settings name it; every backend has both. The
//!   stream shape is the recorder's: a closed GOP of one second, no B-frames, so packets leave
//!   in frame order and the n-th packet is the n-th frame.
//! - **The codec is the preset's promise.** A graphics card that does not encode it fails the
//!   export with that reason ([`ExportError::NoCodec`]); nothing falls back to another codec.
//! - **The device** is the one the pictures are made on (`super::card`): each is drawn straight into
//!   the texture the encoder reads.
//! - **No frame is dropped.** The recorder drops a frame when the encoder is busy (PL-02); an
//!   export waits instead: for a free output slot, and for a texture the encoder no longer
//!   reads. The wait is the encoder's own, bounded per round ([`ROUND`]) and in all
//!   ([`STALL`]); a try that is over ends it after the round. This is what keeps the decoder from
//!   running ahead.
//! - **Textures.** A pool of NV12 textures, each registered with the encoder once, before a picture
//!   is drawn into it; a texture goes back to the pool when the encoder is done with its frame
//!   (`Encoder::input_busy`). An encoder that takes none with rows below the picture gets a pool
//!   without (`crate::frame::inputs`, Spare rows).

use std::sync::Arc;

use bsp_encode::{
    DrainWait, EncodeError, Encoder, EncoderConfig, InputFormat, InputId, KeyframeRequest,
    MAX_QUEUE_DEPTH, SubmitOutcome,
};
use bsp_gpu::{GpuDevice, GpuError, Lease, OutputFormat, OutputPool, OutputTexture};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use super::beside::Packets;
use crate::export::ExportError;
use crate::export::control::Turn;
use crate::frame::inputs;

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

/// Who keeps the time of a try and ends it early.
pub(crate) type Watch<'a> = (&'a dyn Clock, &'a Turn<'a>);

/// The encoder of one pass (module doc).
pub(crate) struct Stage {
    device: Arc<GpuDevice>,
    encoder: Encoder,
    pool: OutputPool,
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

/// Has `drain` take out the frames an encoder still has, in rounds as every wait: it says how many came
/// and how many are left. A round may bring none, and a pause during it is heard all the same.
fn emptied(
    (clock, turn): Watch<'_>,
    mut drain: impl FnMut() -> Result<(usize, usize), ExportError>,
) -> Result<(), ExportError> {
    let mut heard = clock.now();
    loop {
        let (drained, left) = drain()?;
        turn.check()?;
        if left == 0 {
            return Ok(());
        } else if drained > 0 {
            heard = clock.now();
        } else if clock.now().since(heard) > STALL {
            return Err(ExportError::Encoder("the encoder kept its last frames".to_owned()));
        }
    }
}

impl Stage {
    /// Opens the encoder for `stream` on `device`.
    pub(crate) fn open(stream: Stream, device: &Arc<GpuDevice>) -> Result<Self, ExportError> {
        let backend = bsp_encode::backend_of(device.device()).map_err(|e| encoder_failed(&e))?;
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
            backend,
        };
        let encoder = Encoder::open(device.device(), config).map_err(|e| encoder_failed(&e))?;
        let textures = MAX_QUEUE_DEPTH + SPARE_TEXTURES;
        let pool =
            OutputPool::new(device, FrameSize::new(width, height), OutputFormat::Nv12, textures)?;
        Ok(Self {
            device: Arc::clone(device),
            encoder,
            pool,
            inputs: vec![None; textures],
            held: Vec::with_capacity(textures),
            submitted: 0,
        })
    }

    /// What a decoder of the new stream starts with (`Encoder::sequence_header`).
    pub(crate) fn sequence_header(&self) -> Result<Vec<u8>, ExportError> {
        self.encoder.sequence_header().map_err(|e| encoder_failed(&e))
    }

    /// Encodes the picture `draw` makes in the texture it gets as the next frame; finished frames go
    /// to `packets`.
    pub(crate) fn encode(
        &mut self,
        draw: impl FnOnce(&GpuDevice, &OutputTexture) -> Result<(), GpuError>,
        packets: &Packets,
        (clock, turn): Watch<'_>,
    ) -> Result<(), ExportError> {
        let (lease, input) = self.input(packets, (clock, turn))?;
        draw(&self.device, lease.texture())?;
        let pts = Timestamp::from_hns(self.submitted);
        let started = clock.now();
        loop {
            let outcome = self.encoder.submit(input, pts, KeyframeRequest::Auto);
            match outcome.map_err(|e| encoder_failed(&e))? {
                SubmitOutcome::Submitted => break,
                SubmitOutcome::Busy => _ = self.drain(DrainWait::Oldest(ROUND), packets)?,
            }
            turn.check()?;
            if clock.now().since(started) > STALL {
                return Err(ExportError::Encoder("the encoder took no frame".to_owned()));
            }
        }
        self.submitted += 1;
        self.held.push((lease, input));
        self.drain(DrainWait::Never, packets).map(drop)
    }

    /// Ends the stream: every frame still in the encoder goes to `packets`.
    pub(crate) fn finish(mut self, packets: &Packets, watch: Watch<'_>) -> Result<(), ExportError> {
        // The end itself waits for all that is left in one go.
        emptied(watch, || {
            let drained = self.drain(DrainWait::Oldest(ROUND), packets)?;
            Ok((drained, self.encoder.in_flight()))
        })?;
        let Self { encoder, held, .. } = self;
        let mut written = Ok(());
        let finished = encoder.finish(|packet| {
            if written.is_ok() {
                written = packets.push(packet.data, packet.keyframe);
            }
        });
        drop(held);
        finished.map_err(|e| encoder_failed(&e))?;
        written
    }

    /// A texture the encoder does not read, as an input of its own (module doc, Textures).
    fn input(
        &mut self,
        packets: &Packets,
        watch: Watch<'_>,
    ) -> Result<(Lease<OutputTexture>, InputId), ExportError> {
        loop {
            let lease = self.free_texture(packets, watch)?;
            let slot = self.inputs.get_mut(lease.index());
            let slot = slot.ok_or(ExportError::Picture("a pool slot"))?;
            if let Some(input) = *slot {
                return Ok((lease, input));
            }
            let registered = inputs::register(&mut self.encoder, &self.device, lease.texture());
            *slot = registered.map_err(|e| encoder_failed(&e))?;
            if let Some(input) = *slot {
                return Ok((lease, input));
            }
            // Refused once for its rows: the pool is made again without them, before any picture.
            let size = lease.size();
            self.pool.resize(&self.device, size)?;
        }
    }

    /// A texture the encoder does not read, waiting for one if all are in flight.
    fn free_texture(
        &mut self,
        packets: &Packets,
        (clock, turn): Watch<'_>,
    ) -> Result<Lease<OutputTexture>, ExportError> {
        let started = clock.now();
        loop {
            let encoder = &self.encoder;
            self.held.retain(|(_, input)| encoder.input_busy(*input));
            if let Some(lease) = self.pool.acquire() {
                return Ok(lease);
            }
            self.drain(DrainWait::Oldest(ROUND), packets)?;
            turn.check()?;
            if clock.now().since(started) > STALL {
                return Err(ExportError::Encoder("the encoder kept every texture".to_owned()));
            }
        }
    }

    /// Hands on the frames that are done, and says how many.
    fn drain(&mut self, wait: DrainWait, packets: &Packets) -> Result<usize, ExportError> {
        let mut written = Ok(());
        let drained = self.encoder.drain(wait, |packet| {
            if written.is_ok() {
                written = packets.push(packet.data, packet.keyframe);
            }
        });
        let drained = drained.map_err(|e| encoder_failed(&e))?;
        written.map(|()| drained)
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{ManualClock, WallTime};

    use super::*;
    use crate::export::Control;

    /// What [`emptied`] makes of an encoder that answers `rounds` one after the other, and how many of
    /// them it heard. `at` says something before a round, and each takes `takes`.
    fn ended(
        rounds: &[(usize, usize)],
        takes: TimeSpan,
        at: impl Fn(&Control, usize),
    ) -> (Result<(), ExportError>, usize) {
        let clock = ManualClock::new(Timestamp::default(), WallTime::default());
        let (control, mut heard) = (Control::new(), 0);
        let made = control.on_the_card(&mut None::<()>, |_, turn, _| {
            // Once more after a pause that is over.
            heard = 0;
            emptied((&clock, turn), || {
                at(&control, heard);
                clock.advance(takes);
                let round = rounds.get(heard).copied().unwrap_or((0, 1));
                heard += 1;
                Ok(round)
            })
        });
        (made, heard)
    }

    #[test]
    fn the_encoders_end_waits_for_every_frame_and_hears_a_cancel_in_a_round_without_one() {
        let quiet = |_: &Control, _| {};
        let slow = [(1, 2), (0, 2), (1, 1), (0, 1), (1, 0)];
        let (made, heard) = ended(&slow, ROUND, quiet);
        assert!(made.is_ok() && heard == slow.len(), "{heard}");
        // The frame it waits for does not come: the cancel is heard after that round.
        let (made, heard) = ended(&[(1, 1)], ROUND, |control, round| {
            if round == 1 {
                control.cancel();
            }
        });
        assert!(matches!(made, Err(ExportError::Cancelled)) && heard == 2, "{made:?} {heard}");
        let (made, heard) = ended(&[(1, 1)], STALL, quiet);
        assert!(matches!(made, Err(ExportError::Encoder(_))) && heard <= 4, "{made:?} {heard}");
    }
}
