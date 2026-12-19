//! The oneVPL backend of `crate::Encoder`: one oneVPL encoder for H.264, HEVC or AV1 on
//! the caller's D3D11 device, fed with registered NV12 or P010 textures and drained in submit
//! order. \[untested\] as a whole on an Intel GPU; the tests run it against a fake runtime.
//!
//! - **Inputs** (PL-06; `super::allocator`). `register` keeps the texture and one frame surface
//!   whose `MemId` names it; the allocator's `GetHDL` hands the texture to the runtime.
//! - **Busy** (PL-02). A full ring of output slots (the queue depth) or `MFX_WRN_DEVICE_BUSY` is
//!   `SubmitOutcome::Busy`. An input is busy until its packet has been handed out and its
//!   surface's `Locked` count is zero.
//! - **Output** (PL-01). One `mfxBitstream` per slot, its buffer sized at open from the
//!   `BufferSizeInKB` that `GetVideoParam` reads back (one raw frame where it reads zero).
//!   `MFXVideoCORE_SyncOperation` takes the caller's wait: `CompletionMode::Waited`, so
//!   `DrainWait::Never` is a wait of zero and `DrainWait::Oldest(span)` a wait of the span for
//!   the oldest frame, zero for the ones after it. Every packet goes through the shaper
//!   (`crate::shape`): key frame from the bitstream, no AUD or filler, the header on every key
//!   frame. The open asks for `AsyncDepth` 1 (`super::params`), at which the runtime
//!   answers every submit with that frame's sync point; above 1 it would hold the first frame
//!   back with `MFX_ERR_MORE_DATA` and hand each packet out one submit late. A frame held back
//!   all the same is an error, never a slot without its packet.
//! - **Per frame.** A forced key frame is `mfxEncodeCtrl::FrameType` = I, IDR and reference. Where
//!   the codec takes regions, every frame carries the slot's `mfxExtEncoderROI` with the regions
//!   in force (none when there are more than the encoder takes, which cancels the open's).
//! - **Header.** H.264 and HEVC read their parameter sets with `GetVideoParam`
//!   (`mfxExtCodingOptionSPSPPS`, `mfxExtCodingOptionVPS`). AV1 has no such buffer: the open
//!   encodes one black frame of its own size from a texture it owns, takes the sequence header
//!   from that packet, drops the packet and starts the stream with a forced key frame (the
//!   shaper's black-frame rule). The session's header is the shaper's, which follows a key frame
//!   that carries other sets.
//! - **Level**. An `Init` that fails while a level is named, a level without a
//!   `CodecLevel`, and a `CodecLevel` that `GetVideoParam` reads back differently are
//!   `LevelRefused`.
//! - **Live change**. The frames in flight are waited for (they stay in their slots for
//!   the next drain), then `MFXVideoENCODE_Reset` with `StartNewSequence` off: `InStream`.
//!   A new bitrate keeps the open's buffer (`super::params`, Reset); one it cannot keep is
//!   `RateChangeNeedsReopen` without a call. Answered `MFX_ERR_INVALID_VIDEO_PARAM`: again with
//!   it on, `WithKeyframe`. Answered
//!   `MFX_ERR_INCOMPATIBLE_VIDEO_PARAM`, or any other refusal: `RateChangeNeedsReopen`, and the
//!   session goes on with the rate control it had.
//! - **Steady state allocates nothing of ours** (PL-03): the slots, their bitstreams and region
//!   lists, the kept regions and the shaper's buffers are made at open.
//! - **Teardown.** `finish` waits for every frame in flight and hands it out; `abandon` and drop
//!   close without waiting. The field order closes the runtime's session before the inputs, the
//!   slots and the allocator it reads go.

use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncoderBackend};
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;
use bsp_sdk::vpl::library::VplLibrary;
use bsp_sdk::vpl::status::named;
use bsp_sdk::vpl::vpl_sys::{
    ExtBuffer, ExtCodingOptionSpsPps, ExtCodingOptionVps, FrameInfo, MFX_ERR_INVALID_VIDEO_PARAM,
    MFX_ERR_MORE_DATA, MFX_ERR_NONE, MFX_EXTBUFF_CODING_OPTION_SPSPPS,
    MFX_EXTBUFF_CODING_OPTION_VPS, MFX_WRN_DEVICE_BUSY, MFX_WRN_IN_EXECUTION, SyncPoint,
    VideoParam,
};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};

use super::super::adapter::Adapter;
use super::allocator::{Allocator, Registered, black_texture};
use super::params::{Params, RateBuffer, codec_level};
use super::setup::{self, Capabilities, Runtime, check, failed};
use super::slot::{Input, Regions, Slot, bitstream_bytes, delta, prepare, raw_frame_bytes};
use crate::config::{EncoderConfig, InputFormat, RatePlan};
use crate::error::EncodeError;
use crate::packet::{DrainWait, EncodedPacket, InputId, KeyframeRequest, SubmitOutcome};
use crate::platform::encoder::{Backend, CompletionMode, RateChange};
use crate::regions::{MarkedRegion, marked};
use crate::ring::SlotRing;
use crate::shape::Shaper;

/// How long `finish`, a live change and the open's black frame wait for a frame (our own bound,
/// as NVENC's flush).
pub(super) const FLUSH_TIMEOUT_MS: u32 = 2_000;
/// Room for each parameter set `GetVideoParam` writes (our own bound, far above a real one).
const SET_BYTES: usize = 1024;

/// A oneVPL encoder on one D3D11 device.
pub(in crate::platform) struct VplSession {
    // Field order is drop order (module doc, Teardown).
    runtime: Runtime,
    /// The allocator the runtime calls; set at open, read only by the runtime.
    _allocator: Allocator,
    inputs: Vec<Input>,
    /// The texture of the open's black frame (AV1), which the runtime may still name.
    black: Option<Box<Registered>>,
    slots: Vec<Slot>,
    _device: ID3D11Device,
    ring: SlotRing,
    frame_info: FrameInfo,
    config: EncoderConfig,
    caps: Capabilities,
    /// The rate buffer `GetVideoParam` read back at open, which a live bitrate keeps.
    buffer: RateBuffer,
    regions: Regions,
    shaper: Shaper,
    /// The next frame is a key frame whatever the caller asks (after the black frame).
    force_key: bool,
    /// `Init` succeeded, so drop closes the encoder.
    encoding: bool,
}

impl Backend for VplSession {
    fn open(device: &ID3D11Device, config: EncoderConfig) -> Result<Self, EncodeError> {
        let adapter = Adapter::of(device)?;
        let library = VplLibrary::load(adapter.device)
            .map_err(|e| EncodeError::runtime(EncoderBackend::Vpl, e))?;
        Self::open_on(library, device, adapter.index, config)
    }

    fn config(&self) -> &EncoderConfig {
        &self.config
    }

    fn completion_mode(&self) -> CompletionMode {
        CompletionMode::Waited
    }

    fn max_size(&self) -> FrameSize {
        self.caps.max_size
    }

    /// Waits for the frames in flight, then `Reset` (module doc, Live change).
    fn set_rate_control(&mut self, rate_control: RateControl) -> Result<RateChange, EncodeError> {
        let config = EncoderConfig { rate_control, ..self.config };
        self.settle()?;
        let needs_reopen = |status| EncodeError::RateChangeNeedsReopen {
            backend: EncoderBackend::Vpl,
            detail: format!("MFXVideoENCODE_Reset answered {}", named(status)),
        };
        let mut params = self.params_of(&config);
        let both_cbr = matches!(config.rate_plan(), RatePlan::Cbr { .. }) && self.buffer.is_cbr();
        if both_cbr && !params.keep_buffer(self.buffer) {
            return Err(EncodeError::RateChangeNeedsReopen {
                backend: EncoderBackend::Vpl,
                detail: String::from("the bitrate does not fit the open's buffer"),
            });
        }
        params.with_reset(false);
        let change = match self.reset(&mut params) {
            status if status >= MFX_ERR_NONE => RateChange::InStream,
            MFX_ERR_INVALID_VIDEO_PARAM => {
                params.with_reset(true);
                match self.reset(&mut params) {
                    status if status >= MFX_ERR_NONE => RateChange::WithKeyframe,
                    status => return Err(needs_reopen(status)),
                }
            }
            status => return Err(needs_reopen(status)),
        };
        self.config = config;
        Ok(change)
    }

    fn takes_regions(&self) -> bool {
        self.caps.regions > 0 && self.regions.count <= self.caps.regions
    }

    /// Rewrites the kept rectangles (module doc, Per frame); the runtime is not called.
    fn set_regions(&mut self, regions: SharpRegions) {
        self.config.regions = regions;
        self.set_marked(marked(&regions, delta));
    }

    fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    fn in_flight(&self) -> usize {
        self.ring.len()
    }

    fn input_busy(&self, input: InputId) -> bool {
        self.inputs.get(input.index()).is_some_and(|i| i.in_flight > 0 || i.entry.locked())
    }

    fn register(&mut self, texture: &ID3D11Texture2D) -> Result<InputId, EncodeError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a live texture; the call fills a plain struct.
        unsafe { texture.GetDesc(&raw mut desc) };
        let format = match self.config.format {
            InputFormat::P010 => DXGI_FORMAT_P010,
            InputFormat::Nv12 | InputFormat::Ayuv => DXGI_FORMAT_NV12,
        };
        if desc.Format != format
            || (desc.Width, desc.Height) != (self.config.width, self.config.height)
            || desc.SampleDesc.Count != 1
            || desc.ArraySize != 1
        {
            return Err(EncodeError::InputMismatch(format!(
                "a {}x{} {:?} texture for a {}x{} {:?} encoder",
                desc.Width,
                desc.Height,
                desc.Format,
                self.config.width,
                self.config.height,
                self.config.format
            )));
        }
        let index = u32::try_from(self.inputs.len())
            .map_err(|_| EncodeError::InvalidConfig("too many registered textures"))?;
        self.inputs.push(Input { entry: Registered::new(texture, self.frame_info), in_flight: 0 });
        Ok(InputId::new(index))
    }

    fn submit(
        &mut self,
        input: InputId,
        pts: Timestamp,
        keyframe: KeyframeRequest,
    ) -> Result<SubmitOutcome, EncodeError> {
        let Some(slot_index) = self.ring.next_free() else {
            return Ok(SubmitOutcome::Busy);
        };
        let entry = &self.inputs.get(input.index()).ok_or(EncodeError::UnknownInput(input))?.entry;
        entry.set_time_stamp(u64::try_from(pts.as_hns() / 1000).unwrap_or(0) * 9);
        let key = keyframe == KeyframeRequest::Force || self.force_key;
        let regions = match (self.caps.regions, self.takes_regions()) {
            (0, _) => None,
            (_, true) => Some(self.regions.kept()),
            (_, false) => Some(&[][..]),
        };
        // The ring hands out indices below its capacity, which is the number of slots.
        let slot = &mut self.slots[slot_index];
        let (ctrl, bitstream) = prepare(slot, key, regions);
        let mut sync: SyncPoint = std::ptr::null_mut();
        // SAFETY: a live session; the control, the surface and the bitstream are boxed and stay
        // put until the frame's packet left (the field order keeps them past the session).
        let status = unsafe {
            (self.runtime.api().encode_frame_async)(
                self.runtime.session(),
                ctrl,
                entry.surface(),
                bitstream,
                &raw mut sync,
            )
        };
        match status {
            MFX_WRN_DEVICE_BUSY => return Ok(SubmitOutcome::Busy),
            MFX_ERR_MORE_DATA => {
                return Err(failed("MFXVideoENCODE_EncodeFrameAsync", status, "a frame held back"));
            }
            status if status < MFX_ERR_NONE || sync.is_null() => {
                return Err(failed("MFXVideoENCODE_EncodeFrameAsync", status, "a frame"));
            }
            _ => {}
        }
        slot.input = input;
        slot.pts = pts;
        slot.sync = sync;
        self.ring.push();
        self.force_key = false;
        if let Some(entry) = self.inputs.get_mut(input.index()) {
            entry.in_flight += 1;
        }
        Ok(SubmitOutcome::Submitted)
    }

    /// The caller's wait for the oldest frame, none for the ones after it (module doc, Output).
    fn drain(
        &mut self,
        wait: DrainWait,
        mut f: impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError> {
        let wait_ms = match wait {
            DrainWait::Never => 0,
            DrainWait::Oldest(span) => {
                let millis = span.as_hns().max(0).saturating_add(9_999) / 10_000;
                u32::try_from(millis).unwrap_or(u32::MAX)
            }
        };
        self.drain_waiting(wait_ms, &mut f)
    }

    /// Waits for every frame in flight and hands it out.
    fn finish(self, mut f: impl FnMut(EncodedPacket<'_>)) -> Result<usize, EncodeError> {
        let mut session = self;
        let mut drained = 0;
        while session.ring.oldest().is_some() {
            match session.drain_waiting(FLUSH_TIMEOUT_MS, &mut f)? {
                0 => return Err(EncodeError::Timeout { millis: FLUSH_TIMEOUT_MS }),
                count => drained += count,
            }
        }
        Ok(drained)
    }

    /// Drop closes the encoder without waiting.
    fn abandon(self) {}

    fn sequence_header(&self) -> Result<Vec<u8>, EncodeError> {
        Ok(self.shaper.header().to_vec())
    }
}

impl VplSession {
    /// Opens a session of `config` on `device`, the adapter with DXGI index `index`, through
    /// `library` (module doc). The facade validated `config`.
    pub(super) fn open_on(
        library: VplLibrary,
        device: &ID3D11Device,
        index: u32,
        config: EncoderConfig,
    ) -> Result<Self, EncodeError> {
        let runtime = Runtime::start(library, device, index)?;
        let allocator = Allocator::new();
        // SAFETY: a live session and our allocator, which outlives it (the field order).
        let status =
            unsafe { (runtime.api().set_frame_allocator)(runtime.session(), allocator.as_ptr()) };
        check(status, "MFXVideoCORE_SetFrameAllocator", "our textures")?;
        let caps = setup::capabilities(&runtime, config.codec);
        check_config(&caps, &config)?;
        let mut session = Self {
            runtime,
            _allocator: allocator,
            inputs: Vec::new(),
            black: None,
            slots: Vec::with_capacity(config.queue_depth),
            _device: device.clone(),
            ring: SlotRing::new(config.queue_depth),
            frame_info: FrameInfo::default(),
            config,
            caps,
            buffer: RateBuffer::default(),
            regions: Regions::new(),
            shaper: Shaper::new(config.codec, &[], 0),
            force_key: false,
            encoding: false,
        };
        let size = FrameSize::new(config.width, config.height);
        session.regions.fill(marked(&config.regions, delta), size);
        let mut params = session.params_of(&config);
        session.frame_info = params.video.mfx.frame_info;
        session.initialize(&mut params)?;
        session.encoding = true;
        let (readback, header) = session.read_back()?;
        session.check_level(&readback)?;
        session.buffer = RateBuffer::of(&readback);
        let room = raw_frame_bytes(&config);
        let bytes = bitstream_bytes(&readback, room);
        session.slots.extend((0..config.queue_depth).map(|_| Slot::new(bytes)));
        session.shaper = Shaper::new(config.codec, &header, room);
        if config.codec == VideoCodec::Av1 {
            session.prime_av1(device, room)?;
        }
        tracing::info!(
            "oneVPL {}.{} opened {} at {}x{}, {:?}, regions {}",
            session.runtime.version.major,
            session.runtime.version.minor,
            config.codec.label(),
            config.width,
            config.height,
            config.rate_control,
            session.takes_regions()
        );
        Ok(session)
    }

    /// Writes rectangles with QP deltas of the caller's choice as the regions in force: what
    /// `set_regions` does with the steps' deltas, open for a measurement of other ones. The
    /// config's regions stay as they are.
    pub(in crate::platform) fn set_marked(&mut self, regions: impl Iterator<Item = MarkedRegion>) {
        let size = FrameSize::new(self.config.width, self.config.height);
        self.regions.fill(regions, size);
    }

    /// The parameters of `config` with the regions in force where the codec takes them.
    fn params_of(&self, config: &EncoderConfig) -> Box<Params> {
        let mut params = Params::of(config);
        if self.takes_regions() {
            params.with_regions(self.regions.kept(), self.regions.count);
        }
        params
    }

    /// `Init`; a failure while a level is named is `LevelRefused` (module doc, Level).
    fn initialize(&self, params: &mut Params) -> Result<(), EncodeError> {
        let level_refused =
            |detail: String| EncodeError::LevelRefused { backend: EncoderBackend::Vpl, detail };
        if let Some(level) = self.config.level
            && codec_level(self.config.codec, level).is_none()
        {
            return Err(level_refused(format!("oneVPL has no CodecLevel for {level:?}")));
        }
        // SAFETY: a live session; the parameters and their buffers are boxed and live.
        let status =
            unsafe { (self.runtime.api().init)(self.runtime.session(), &raw mut params.video) };
        if status < MFX_ERR_NONE {
            let error = failed("MFXVideoENCODE_Init", status, "the encoder");
            return Err(match self.config.level {
                Some(_) => level_refused(error.to_string()),
                None => error,
            });
        }
        if status > MFX_ERR_NONE {
            tracing::info!("oneVPL took the encoder's parameters with {}", named(status));
        }
        Ok(())
    }

    /// The parameters `GetVideoParam` reads back and the stream header it names (H.264 and HEVC;
    /// empty for AV1) (module doc, Header).
    fn read_back(&self) -> Result<(VideoParam, Vec<u8>), EncodeError> {
        let codec = self.config.codec;
        let mut sps = [0_u8; SET_BYTES];
        let mut pps = [0_u8; SET_BYTES];
        let mut vps = [0_u8; SET_BYTES];
        let set_size = u16::try_from(SET_BYTES).unwrap_or(u16::MAX);
        let mut sets = ExtCodingOptionSpsPps {
            header: ExtBuffer::of::<ExtCodingOptionSpsPps>(MFX_EXTBUFF_CODING_OPTION_SPSPPS),
            sps_buffer: sps.as_mut_ptr(),
            pps_buffer: pps.as_mut_ptr(),
            sps_buf_size: set_size,
            pps_buf_size: set_size,
            sps_id: 0,
            pps_id: 0,
        };
        let mut video_set = ExtCodingOptionVps {
            header: ExtBuffer::of::<ExtCodingOptionVps>(MFX_EXTBUFF_CODING_OPTION_VPS),
            vps_buffer: vps.as_mut_ptr(),
            vps_buf_size: set_size,
            vps_id: 0,
            reserved: [0; 6],
        };
        let mut list: [*mut ExtBuffer; 2] = [(&raw mut sets).cast(), (&raw mut video_set).cast()];
        let mut video = VideoParam {
            ext_param: list.as_mut_ptr(),
            num_ext_param: match codec {
                VideoCodec::H264 => 1,
                VideoCodec::Hevc => 2,
                VideoCodec::Av1 => 0,
            },
            ..VideoParam::default()
        };
        // SAFETY: a live session; the parameters, the buffers and the set arrays are locals that
        // outlive the call, each with its size.
        let status =
            unsafe { (self.runtime.api().get_video_param)(self.runtime.session(), &raw mut video) };
        check(status, "MFXVideoENCODE_GetVideoParam", "the stream header")?;
        video.ext_param = std::ptr::null_mut();
        video.num_ext_param = 0;
        if codec == VideoCodec::Av1 {
            return Ok((video, Vec::new()));
        }
        let part =
            |bytes: &[u8], size: u16| bytes.get(..usize::from(size)).unwrap_or_default().to_vec();
        let mut joined = Vec::with_capacity(3 * SET_BYTES);
        if codec == VideoCodec::Hevc {
            joined.extend(with_start_code(&part(&vps, video_set.vps_buf_size)));
        }
        joined.extend(with_start_code(&part(&sps, sets.sps_buf_size)));
        joined.extend(with_start_code(&part(&pps, sets.pps_buf_size)));
        let header = crate::shape::header_of(codec, &joined).ok_or_else(|| {
            EncodeError::Stream(String::from("GetVideoParam named no whole set of parameter sets"))
        })?;
        Ok((video, header))
    }

    /// A named level the encoder does not keep is refused (module doc, Level).
    fn check_level(&self, readback: &VideoParam) -> Result<(), EncodeError> {
        let Some(level) = self.config.level else {
            return Ok(());
        };
        let asked = codec_level(self.config.codec, level);
        let read = readback.mfx.codec_level;
        if asked == Some(read) {
            return Ok(());
        }
        Err(EncodeError::LevelRefused {
            backend: EncoderBackend::Vpl,
            detail: format!("the open asked for CodecLevel {asked:?} and the encoder runs {read}"),
        })
    }

    /// The black-frame rule (module doc, Header): one frame of a texture of our own, its
    /// sequence header kept, its packet dropped, and the next frame forced to a key frame.
    fn prime_av1(&mut self, device: &ID3D11Device, room: usize) -> Result<(), EncodeError> {
        let texture = black_texture(device, &self.config)?;
        let entry = Registered::new(&texture, self.frame_info);
        let slot = self.slots.first_mut().ok_or(EncodeError::InvalidConfig("no output slot"))?;
        let (ctrl, bitstream) = prepare(slot, true, None);
        let mut sync: SyncPoint = std::ptr::null_mut();
        // SAFETY: a live session; the control, the surface and the bitstream live until the
        // wait below has answered (the surface past it, in `black`).
        let status = unsafe {
            (self.runtime.api().encode_frame_async)(
                self.runtime.session(),
                ctrl,
                entry.surface(),
                bitstream,
                &raw mut sync,
            )
        };
        self.black = Some(entry);
        if status < MFX_ERR_NONE || sync.is_null() {
            return Err(failed("MFXVideoENCODE_EncodeFrameAsync", status, "the black frame"));
        }
        let status = self.sync(sync, FLUSH_TIMEOUT_MS);
        if status != MFX_ERR_NONE {
            return Err(failed("MFXVideoCORE_SyncOperation", status, "the black frame"));
        }
        let slot = self.slots.first_mut().ok_or(EncodeError::InvalidConfig("no output slot"))?;
        let header = crate::shape::header_of(VideoCodec::Av1, slot.packet()?).ok_or_else(|| {
            EncodeError::Stream(String::from("the black frame carries no sequence header"))
        })?;
        slot.clear();
        self.shaper = Shaper::new(VideoCodec::Av1, &header, room);
        self.force_key = true;
        Ok(())
    }

    /// `MFXVideoCORE_SyncOperation` on `sync` with a wait of `wait_ms`.
    fn sync(&self, sync: SyncPoint, wait_ms: u32) -> i32 {
        // SAFETY: a live session and a sync point it handed out for a frame not yet synced.
        unsafe { (self.runtime.api().sync_operation)(self.runtime.session(), sync, wait_ms) }
    }

    /// `MFXVideoENCODE_Reset` with `params`.
    fn reset(&self, params: &mut Params) -> i32 {
        // SAFETY: a live session; the parameters and their buffers are boxed and live.
        unsafe { (self.runtime.api().reset)(self.runtime.session(), &raw mut params.video) }
    }

    /// Waits for every frame in flight without handing it out (module doc, Live change).
    fn settle(&mut self) -> Result<(), EncodeError> {
        let capacity = self.ring.capacity().max(1);
        let head = self.ring.oldest().unwrap_or(0);
        for offset in 0..self.ring.len() {
            let index = (head + offset) % capacity;
            let (sync, done) = (self.slots[index].sync, self.slots[index].done);
            if done {
                continue;
            }
            match self.sync(sync, FLUSH_TIMEOUT_MS) {
                MFX_ERR_NONE => self.slots[index].done = true,
                MFX_WRN_IN_EXECUTION => {
                    return Err(EncodeError::Timeout { millis: FLUSH_TIMEOUT_MS });
                }
                status => return Err(failed("MFXVideoCORE_SyncOperation", status, "a frame")),
            }
        }
        Ok(())
    }

    /// Hands out the finished frames in submit order: the oldest waited for up to `wait_ms`,
    /// the others only when done.
    fn drain_waiting(
        &mut self,
        wait_ms: u32,
        f: &mut impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError> {
        let mut drained = 0;
        while let Some(index) = self.ring.oldest() {
            let wait = if drained == 0 { wait_ms } else { 0 };
            if !self.slots[index].done {
                match self.sync(self.slots[index].sync, wait) {
                    MFX_ERR_NONE => {}
                    MFX_WRN_IN_EXECUTION => break,
                    status => return Err(failed("MFXVideoCORE_SyncOperation", status, "a frame")),
                }
            }
            self.emit(index, f)?;
            drained += 1;
        }
        Ok(drained)
    }

    /// Hands the packet of slot `index`, the oldest, to `f` through the shaper and frees the
    /// slot and its input.
    fn emit(
        &mut self,
        index: usize,
        f: &mut impl FnMut(EncodedPacket<'_>),
    ) -> Result<(), EncodeError> {
        let slot = &self.slots[index];
        let (input, pts) = (slot.input, slot.pts);
        let shaped =
            self.shaper.shape(slot.packet()?).map_err(|e| EncodeError::Stream(e.to_string()))?;
        f(EncodedPacket { data: shaped.data, pts, keyframe: shaped.keyframe, input });
        self.slots[index].clear();
        self.ring.pop();
        if let Some(entry) = self.inputs.get_mut(input.index()) {
            entry.in_flight = entry.in_flight.saturating_sub(1);
        }
        Ok(())
    }
}

impl Drop for VplSession {
    fn drop(&mut self) {
        if !self.encoding {
            return;
        }
        // SAFETY: a live session; its encoder was initialised at open and is closed once, here.
        let status = unsafe { (self.runtime.api().close_encoder)(self.runtime.session()) };
        if status < MFX_ERR_NONE {
            tracing::warn!("MFXVideoENCODE_Close failed: {}", named(status));
        }
    }
}

/// Fails with a typed error unless the encoder can encode `config` (the facade checked the
/// rest). The encoder's least size is not asked; the error names 2 x 2.
fn check_config(caps: &Capabilities, config: &EncoderConfig) -> Result<(), EncodeError> {
    let codec = config.codec;
    if config.format.is_full_chroma() {
        return Err(EncodeError::FullChromaUnsupported(codec));
    }
    if caps.support == CodecSupport::No {
        return Err(EncodeError::CodecUnsupported(codec));
    }
    let max = caps.max_size;
    if config.width > max.width || config.height > max.height {
        return Err(EncodeError::SizeUnsupported {
            codec,
            width: config.width,
            height: config.height,
            min_width: 2,
            min_height: 2,
            max_width: max.width,
            max_height: max.height,
        });
    }
    if config.format == InputFormat::P010 && caps.support != CodecSupport::TenBit {
        return Err(EncodeError::TenBitUnsupported(codec));
    }
    Ok(())
}

/// `set` with a four-byte start code in front, unless it starts with one.
fn with_start_code(set: &[u8]) -> Vec<u8> {
    if set.is_empty() || set.starts_with(&[0, 0, 1]) || set.starts_with(&[0, 0, 0, 1]) {
        return set.to_vec();
    }
    [&[0, 0, 0, 1], set].concat()
}
