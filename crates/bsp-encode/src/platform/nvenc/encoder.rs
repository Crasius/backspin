//! The NVENC backend of `crate::Encoder`: one NVENC session for AV1, HEVC or H.264 on
//! the caller's D3D11 device, fed with registered NV12, P010 or AYUV textures and drained in
//! submit order; and the question which of the codecs a device's GPU encodes ([`support`]).
//!
//! - Zero copy: a texture is registered once (`register`) and mapped while its frames are in
//!   flight (`super::inputs`), so NVENC reads the capture's own texture.
//! - Output: one bitstream buffer per slot of a fixed ring (capacity = queue depth). With
//!   `NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT` each slot has a completion event and `drain` polls or
//!   waits on it; without, `drain` locks with `doNotWait` and a blocking lock is the wait.
//! - Back-pressure: `submit` answers `Busy` when every slot is in flight or NVENC reports itself
//!   busy; the caller drops its oldest frame (PL-02, the overflow policy in `crate::ring`).
//! - Rate control: a new bitrate or quality level goes into the running session
//!   (`Encoder::set_rate_control`; `super::setup`, Rate control in the session), so the stream,
//!   its sequence header or parameter sets and the frames in flight stay. The session keeps
//!   the level and tier of its open for that; a bitrate they do not allow is refused.
//! - Level: an open names the level and tier of `EncoderConfig::level` where the caller gives
//!   them, so a new session can continue an earlier one's sequence header (`super::setup`,
//!   Level); without them NVENC picks. NVENC's refusal of a named level reaches the caller
//!   without the QP delta map's second try, which would only be refused again.
//! - Sharper regions: the session opens for a QP delta map (`super::setup`, QP delta
//!   map) and every frame carries one (`super::qp`), a map of zeros while no region is
//!   marked: \[measured on an RTX 5090, driver 32.0.16.2101\] an AV1 session whose
//!   frames stop carrying a map goes on with the last one, so taking the regions away needs
//!   the zeros; a map of zeros encodes as no map does. The map of
//!   the regions in force is kept once; a submit copies it into its output slot's own bytes and
//!   hands NVENC those, so a map NVENC may still read is never written: the slot's bytes change
//!   only at the slot's next submit, after its packet left. `set_regions` rewrites the kept map
//!   in place, so the next frame has the new regions and no frame, packet or header of the
//!   stream is touched.
//! - Steady state allocates nothing: the per-frame structs live on the stack and the packet
//!   borrows the locked buffer (PL-03, checked by the GPU allocation test).
//! - Thread: NVENC wants the sequence-header query on the thread that encodes, and the raw
//!   pointers make the session neither `Send` nor `Sync`, so it is created and used on the
//!   engine's video thread only.
//! - Typed refusals: a refused named level is `EncodeError::LevelRefused`, a rate control the
//!   session takes neither in the stream nor with a reset `EncodeError::RateChangeNeedsReopen`.

use std::ffi::c_void;

use bsp_model::control::{EncodeSupport, EncoderBackend};
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use super::choice::NvencChoice;
use super::event::CompletionEvent;
use super::inputs::Inputs;
use super::nvenc_sys::{
    NV_ENC_ERR_ENCODER_BUSY, NV_ENC_ERR_LOCK_BUSY, NV_ENC_LOCK_BITSTREAM_VER, NV_ENC_PIC_FLAG_EOS,
    NV_ENC_PIC_FLAG_FORCEIDR, NV_ENC_PIC_FLAG_OUTPUT_SPSPPS, NV_ENC_PIC_PARAMS_VER,
    NV_ENC_PIC_STRUCT_FRAME, NV_ENC_PIC_TYPE_IDR, NV_ENC_SUCCESS, NV_MAX_SEQ_HDR_LEN, Zeroable,
};
use super::nvenc_sys_config::NvEncPresetConfig;
use super::nvenc_sys_io::{LOCK_DO_NOT_WAIT, NvEncLockBitstream, NvEncPicParams};
use super::session::{Session, locked_data};
use super::{qp, setup};
use crate::config::{EncoderConfig, StreamLevel};
use crate::error::EncodeError;
use crate::packet::{DrainWait, EncodedPacket, InputId, KeyframeRequest, SubmitOutcome};
use crate::platform::encoder::{Backend, CompletionMode, RateChange};
use crate::regions::{MarkedRegion, RegionMap};
use crate::ring::SlotRing;

/// How long `finish` and teardown wait for NVENC to flush a frame (our own bound; a healthy
/// encode takes a few milliseconds).
const FLUSH_TIMEOUT_MS: u32 = 2_000;

/// One output slot: its bitstream buffer, its event and the frame in it while in flight.
struct Slot {
    bitstream: *mut c_void,
    event: Option<CompletionEvent>,
    input: InputId,
    pts: Timestamp,
    /// The QP delta map of the frame in the slot (module doc, Sharper regions).
    qp_deltas: Vec<i8>,
}

/// The codecs the GPU of `device` encodes, and which of them in 10-bit, as NVENC reports them
/// (`setup`, Which codecs). It opens an encode session and closes it without initializing an
/// encoder.
pub(in crate::platform) fn support(device: &ID3D11Device) -> Result<EncodeSupport, EncodeError> {
    setup::support(&Session::open(device)?)
}

/// An NVENC encoder on one D3D11 device.
pub(in crate::platform) struct NvencSession {
    // Field order is drop order: the session is destroyed first (after `Drop` released its
    // resources), then the events, textures and the device it used are released.
    session: Session,
    slots: Vec<Slot>,
    ring: SlotRing,
    inputs: Inputs,
    eos_event: Option<CompletionEvent>,
    config: EncoderConfig,
    /// The NVENC config the session runs with, for a reconfigure.
    preset: Box<NvEncPresetConfig>,
    support: setup::Support,
    /// The map of the regions in force; `None` when NVENC did not open for one.
    qp_map: Option<RegionMap>,
    mode: CompletionMode,
    frame_index: u32,
    flushed: bool,
    _device: ID3D11Device,
}

impl Backend for NvencSession {
    /// Opens a session on `device` for `config` (validated by the facade); checks the codec, the
    /// size and (for P010) 10-bit support first, each with its own error.
    fn open(device: &ID3D11Device, config: EncoderConfig) -> Result<Self, EncodeError> {
        Self::open_as(device, config, NvencChoice::OURS)
    }

    fn config(&self) -> &EncoderConfig {
        &self.config
    }

    fn completion_mode(&self) -> CompletionMode {
        self.mode
    }

    /// `NV_ENC_CAPS_WIDTH_MAX` and `_HEIGHT_MAX` of the session's codec.
    fn max_size(&self) -> FrameSize {
        self.support.max_size
    }

    /// NVENC is asked to take the change in the stream first and with a reset of its rate
    /// control second; when it takes neither, the session goes on with the rate control it had.
    /// A bitrate above what the open's level and tier allow is such a refusal ("Invalid Level"):
    /// it needs another sequence header, which only a new session gets. \[measured\] The refused
    /// reset still makes the next frame a keyframe.
    fn set_rate_control(&mut self, rate_control: RateControl) -> Result<RateChange, EncodeError> {
        let config = EncoderConfig { rate_control, ..self.config };
        let before = self.preset.preset_cfg.rc_params;
        let (session, preset, support) = (&self.session, &mut *self.preset, self.support);
        let change = match setup::reconfigure_rate(session, &config, preset, support, false) {
            Ok(()) => RateChange::InStream,
            Err(refused) => {
                tracing::warn!(
                    %refused,
                    "NVENC did not take the rate control in the stream; resetting its rate control"
                );
                if let Err(error) = setup::reconfigure_rate(session, &config, preset, support, true)
                {
                    preset.preset_cfg.rc_params = before;
                    let detail = error.to_string();
                    return Err(EncodeError::RateChangeNeedsReopen {
                        backend: EncoderBackend::Nvenc,
                        detail,
                    });
                }
                RateChange::WithKeyframe
            }
        };
        self.config = config;
        Ok(change)
    }

    /// `false` for a codec or GPU whose NVENC refused the open with a QP delta map.
    fn takes_regions(&self) -> bool {
        self.qp_map.is_some()
    }

    /// Rewrites the kept map (module doc, Sharper regions); NVENC is not called.
    fn set_regions(&mut self, regions: SharpRegions) {
        self.config.regions = regions;
        self.set_marked(qp::deltas(self.config.codec, &regions));
    }

    fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    fn in_flight(&self) -> usize {
        self.ring.len()
    }

    fn input_busy(&self, input: InputId) -> bool {
        self.inputs.busy(input)
    }

    fn register(&mut self, texture: &ID3D11Texture2D) -> Result<InputId, EncodeError> {
        self.inputs.register(&self.session, texture)
    }

    /// NVENC's map waits for the graphics work already submitted on the texture.
    fn submit(
        &mut self,
        input: InputId,
        pts: Timestamp,
        keyframe: KeyframeRequest,
    ) -> Result<SubmitOutcome, EncodeError> {
        let Some(slot_index) = self.ring.next_free() else {
            return Ok(SubmitOutcome::Busy);
        };
        let mapped = self.inputs.acquire(&self.session, input)?;
        // The ring hands out indices below its capacity, which is the number of slots.
        let slot = &mut self.slots[slot_index];
        let mut params = NvEncPicParams::zeroed();
        params.version = NV_ENC_PIC_PARAMS_VER;
        params.input_width = self.config.width;
        params.input_height = self.config.height;
        params.frame_idx = self.frame_index;
        params.input_buffer = mapped;
        params.output_bitstream = slot.bitstream;
        params.completion_event =
            slot.event.as_ref().map_or(std::ptr::null_mut(), CompletionEvent::as_raw);
        params.buffer_fmt = self.inputs.buffer_format();
        params.picture_struct = NV_ENC_PIC_STRUCT_FRAME;
        if let Some(map) = self.qp_map.as_ref() {
            // Every frame carries the map, a map of zeros too (module doc, Sharper regions).
            // The slot is free, so NVENC reads its bytes no more; they have the map's length.
            slot.qp_deltas.copy_from_slice(map.values());
            params.qp_delta_map = slot.qp_deltas.as_mut_ptr();
            params.qp_delta_map_size = u32::try_from(slot.qp_deltas.len()).unwrap_or(0);
        }
        if keyframe == KeyframeRequest::Force {
            params.encode_pic_flags = NV_ENC_PIC_FLAG_FORCEIDR | NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
        }
        let status = self.session.encode_picture(&mut params);
        if status == NV_ENC_SUCCESS {
            slot.input = input;
            slot.pts = pts;
            self.ring.push();
            self.frame_index = self.frame_index.wrapping_add(1);
            return Ok(SubmitOutcome::Submitted);
        }
        // Not taken: busy is back-pressure, anything else (need-more-input included, which only
        // B-frames cause) is a failure.
        self.inputs.release(&self.session, input)?;
        if status == NV_ENC_ERR_ENCODER_BUSY {
            return Ok(SubmitOutcome::Busy);
        }
        Err(self.session.error("nvEncEncodePicture", status))
    }

    fn drain(
        &mut self,
        wait: DrainWait,
        mut f: impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError> {
        let mut wait_ms = match wait {
            DrainWait::Never => 0,
            DrainWait::Oldest(span) => span_millis(span),
        };
        let mut drained = 0;
        while let Some(slot_index) = self.ring.oldest() {
            if !self.emit(slot_index, wait_ms, &mut f)? {
                break;
            }
            wait_ms = 0;
            drained += 1;
        }
        Ok(drained)
    }

    /// Flushes NVENC (end of stream) first.
    fn finish(mut self, mut f: impl FnMut(EncodedPacket<'_>)) -> Result<usize, EncodeError> {
        self.flush()?;
        let mut drained = 0;
        while let Some(slot_index) = self.ring.oldest() {
            if !self.emit(slot_index, FLUSH_TIMEOUT_MS, &mut f)? {
                return Err(EncodeError::Timeout { millis: FLUSH_TIMEOUT_MS });
            }
            drained += 1;
        }
        Ok(drained)
    }

    fn abandon(mut self) {
        self.flushed = true;
    }

    /// NVENC wants this query on the thread that encodes.
    fn sequence_header(&self) -> Result<Vec<u8>, EncodeError> {
        let mut buffer = [0_u8; NV_MAX_SEQ_HDR_LEN];
        let len = self.session.sequence_params(&mut buffer)?;
        Ok(buffer.get(..len).unwrap_or(&buffer).to_vec())
    }
}

impl NvencSession {
    /// [`Backend::open`] with a preset of the caller's choice; the recorder opens
    /// [`NvencChoice::OURS`].
    pub(in crate::platform) fn open_as(
        device: &ID3D11Device,
        config: EncoderConfig,
        choice: NvencChoice,
    ) -> Result<Self, EncodeError> {
        let (session, support, preset, with_map) = Self::open_session(device, &config, choice)?;
        let qp_map = with_map.then(|| {
            let mut map = qp::map(config.codec, FrameSize::new(config.width, config.height));
            map.fill(qp::deltas(config.codec, &config.regions));
            map
        });
        let mode =
            if support.async_encode { CompletionMode::Events } else { CompletionMode::Blocking };
        let mut encoder = Self {
            session,
            slots: Vec::with_capacity(config.queue_depth),
            ring: SlotRing::new(config.queue_depth),
            inputs: Inputs::new(&config),
            eos_event: None,
            config,
            preset,
            support,
            qp_map,
            mode,
            frame_index: 0,
            flushed: false,
            _device: device.clone(),
        };
        encoder.create_slots()?;
        encoder.keep_level()?;
        let rc = &encoder.preset.preset_cfg.rc_params;
        tracing::info!(
            "NVENC opened {} at {}x{}, {:?}, P{}, multi pass {}, rate control flags {:#x}",
            config.codec.label(),
            config.width,
            config.height,
            config.rate_control,
            choice.preset,
            rc.multi_pass,
            rc.flags
        );
        Ok(encoder)
    }

    /// An initialized session for `config`: opened for a QP delta map, or, where NVENC refuses
    /// that, a second session without one (`false`), which records as before the regions
    /// existed. A refusal of the config's named level ([`refuses_level`]) goes to the caller as
    /// `LevelRefused`: a session without the map would be refused the same way, and the caller
    /// decides whether to open at NVENC's own level (module doc, Level).
    fn open_session(
        device: &ID3D11Device,
        config: &EncoderConfig,
        choice: NvencChoice,
    ) -> Result<(Session, setup::Support, Box<NvEncPresetConfig>, bool), EncodeError> {
        let session = Session::open(device)?;
        let support = setup::check_support(&session, config, choice)?;
        let mut preset = setup::encode_config(&session, config, choice)?;
        let Err(refused) = setup::initialize(&session, config, &mut preset, support) else {
            return Ok((session, support, preset, choice.qp_map));
        };
        if config.level.is_some() && refuses_level(&refused) {
            let detail = refused.to_string();
            return Err(EncodeError::LevelRefused { backend: EncoderBackend::Nvenc, detail });
        }
        tracing::warn!(%refused, "NVENC did not open with a QP delta map; opening without one");
        drop(session);
        let session = Session::open(device)?;
        let without_map = NvencChoice { qp_map: false, ..choice };
        let mut preset = setup::encode_config(&session, config, without_map)?;
        setup::initialize(&session, config, &mut preset, support)?;
        Ok((session, support, preset, false))
    }

    /// Writes rectangles with values of the caller's choice into the session's map: what
    /// `set_regions` does with the steps' deltas, open for a measurement of other ones. The
    /// config's regions stay as they are.
    pub(in crate::platform) fn set_marked(&mut self, regions: impl Iterator<Item = MarkedRegion>) {
        if let Some(map) = self.qp_map.as_mut() {
            map.fill(regions);
        }
    }

    fn create_slots(&mut self) -> Result<(), EncodeError> {
        let map_len = self.qp_map.as_ref().map_or(0, |map| map.values().len());
        for _ in 0..self.config.queue_depth {
            let event = self.new_event()?;
            let bitstream = self.session.create_bitstream_buffer()?;
            self.slots.push(Slot {
                bitstream,
                event,
                input: InputId::new(0),
                pts: Timestamp::default(),
                qp_deltas: vec![0; map_len],
            });
        }
        self.eos_event = self.new_event()?;
        Ok(())
    }

    /// Makes the level and tier of the open, the config's or NVENC's choice, the session's own:
    /// every reconfigure hands them in again, so the sequence header stays (`super::setup`, Rate
    /// control in the session, Level).
    fn keep_level(&mut self) -> Result<(), EncodeError> {
        let codec = self.config.codec;
        let level = StreamLevel::of_header(codec, &self.sequence_header()?)?;
        setup::keep_level(&mut self.preset.preset_cfg, codec, level);
        Ok(())
    }

    /// A registered completion event in asynchronous mode, none in synchronous mode.
    fn new_event(&self) -> Result<Option<CompletionEvent>, EncodeError> {
        if self.mode == CompletionMode::Blocking {
            return Ok(None);
        }
        let event = CompletionEvent::new()?;
        self.session.register_async_event(&event)?;
        Ok(Some(event))
    }

    /// Locks the slot's output when it is finished (waiting up to `wait_ms`), hands its packet to
    /// `f`, unlocks it and frees the slot and its input. `false` when it is not finished.
    fn emit(
        &mut self,
        slot_index: usize,
        wait_ms: u32,
        f: &mut impl FnMut(EncodedPacket<'_>),
    ) -> Result<bool, EncodeError> {
        let slot = &self.slots[slot_index];
        let (bitstream, input, pts) = (slot.bitstream, slot.input, slot.pts);
        let mut lock = NvEncLockBitstream::zeroed();
        lock.version = NV_ENC_LOCK_BITSTREAM_VER;
        lock.output_bitstream = bitstream;
        match &slot.event {
            Some(event) => {
                if !event.wait(wait_ms)? {
                    return Ok(false);
                }
            }
            None if wait_ms == 0 => lock.flags = LOCK_DO_NOT_WAIT,
            None => {}
        }
        let status = self.session.lock_bitstream(&mut lock);
        if status == NV_ENC_ERR_LOCK_BUSY && lock.flags & LOCK_DO_NOT_WAIT != 0 {
            return Ok(false);
        }
        self.session.check("nvEncLockBitstream", status)?;
        f(EncodedPacket {
            data: locked_data(&lock),
            pts,
            keyframe: lock.picture_type == NV_ENC_PIC_TYPE_IDR,
            input,
        });
        self.session.unlock_bitstream(bitstream)?;
        self.ring.pop();
        self.inputs.release(&self.session, input)?;
        Ok(true)
    }

    /// Sends NVENC's end-of-stream picture, once, and waits until NVENC finished every frame in
    /// flight; their outputs wait in the slots until `emit` locks them.
    fn flush(&mut self) -> Result<(), EncodeError> {
        if self.flushed {
            return Ok(());
        }
        self.flushed = true;
        let mut params = NvEncPicParams::zeroed();
        params.version = NV_ENC_PIC_PARAMS_VER;
        params.encode_pic_flags = NV_ENC_PIC_FLAG_EOS;
        params.completion_event =
            self.eos_event.as_ref().map_or(std::ptr::null_mut(), CompletionEvent::as_raw);
        let status = self.session.encode_picture(&mut params);
        self.session.check("nvEncEncodePicture (end of stream)", status)?;
        // Synchronous mode has no event; its blocking locks wait instead.
        match &self.eos_event {
            Some(event) if !event.wait(FLUSH_TIMEOUT_MS)? => {
                Err(EncodeError::Timeout { millis: FLUSH_TIMEOUT_MS })
            }
            _ => Ok(()),
        }
    }

    /// Flushes, then releases every NVENC resource of the session in the reverse order of
    /// creation. Every step runs; the first error is returned.
    fn teardown(&mut self) -> Result<(), EncodeError> {
        let mut first = self.flush();
        let mut keep = |result: Result<(), EncodeError>| {
            if first.is_ok() {
                first = result;
            }
        };
        self.inputs.unregister_all(&self.session, &mut keep);
        for slot in &self.slots {
            keep(self.session.destroy_bitstream_buffer(slot.bitstream));
            if let Some(event) = &slot.event {
                keep(self.session.unregister_async_event(event));
            }
        }
        if let Some(event) = &self.eos_event {
            keep(self.session.unregister_async_event(event));
        }
        first
    }
}

impl Drop for NvencSession {
    fn drop(&mut self) {
        if let Err(error) = self.teardown() {
            tracing::warn!(%error, "NVENC teardown failed; the driver frees the rest with the process");
        }
    }
}

/// Whether `error` is NVENC's refusal of a named level for the config's size, frame rate and
/// bitrate: its initialize answers `NV_ENC_ERR_INVALID_PARAM` ("Invalid Level.") \[measured for
/// AV1, HEVC and H.264 on an RTX 5090, driver 32.0.16.2101: the GPU test
/// `an_open_at_an_earlier_opens_level_repeats_its_header`\]. Every other failure is another
/// cause.
fn refuses_level(error: &EncodeError) -> bool {
    matches!(
        error,
        EncodeError::Backend { call: "nvEncInitializeEncoder", status, .. }
            if status.name == "NV_ENC_ERR_INVALID_PARAM"
    )
}

/// Whole milliseconds of a wait, clamped to `0..=u32::MAX`.
fn span_millis(span: TimeSpan) -> u32 {
    u32::try_from(span.as_millis().max(0)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::nvenc::status::named;

    #[test]
    fn only_an_invalid_parameter_at_the_initialize_is_a_refused_level() {
        let nvenc = |call, code| EncodeError::Backend {
            backend: EncoderBackend::Nvenc,
            call,
            status: named(code),
            detail: String::new(),
        };
        // 8 is NV_ENC_ERR_INVALID_PARAM, 4 NV_ENC_ERR_INVALID_DEVICE, 10 NV_ENC_ERR_OUT_OF_MEMORY.
        assert!(refuses_level(&nvenc("nvEncInitializeEncoder", 8)));
        assert!(!refuses_level(&nvenc("nvEncInitializeEncoder", 4)));
        assert!(!refuses_level(&nvenc("nvEncInitializeEncoder", 10)));
        assert!(!refuses_level(&nvenc("nvEncReconfigureEncoder", 8)));
        assert!(!refuses_level(&EncodeError::Timeout { millis: 2_000 }));
    }
}
