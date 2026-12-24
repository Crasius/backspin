//! The AMF backend of `crate::Encoder`: one AMF encoder component for H.264, HEVC or
//! AV1 on the caller's D3D11 device, fed with registered NV12 or P010 textures and drained in
//! submit order.
//!
//! - **Inputs** (PL-06). `register` keeps the texture; `submit` wraps it with
//!   `CreateSurfaceFromDX11Native`, so the encoder reads the capture's own texture, sets the
//!   pts and the per-frame properties on that surface and submits it. The surface is released
//!   after the submit; the component holds its own reference while it encodes. \[measured\]
//!   zero copy works on a Radeon iGPU.
//! - **Busy** (PL-02). A full ring of output slots (the queue depth) or `AMF_INPUT_FULL` is
//!   `SubmitOutcome::Busy`; an input is busy from its submit until its packet has been handed
//!   out (no B-frames: one in, one out, in order).
//! - **Output** (PL-01). `QueryOutput` waits inside the runtime for at most the query timeout
//!   fixed at open (`super::setup`, Output wait): `CompletionMode::Timed`. `DrainWait::Oldest` is
//!   one query, `DrainWait::Never` hands out nothing, because the session cannot look without
//!   waiting. The packet borrows the AMF buffer during the callback; whether it is a key frame
//!   is the output's picture or frame type.
//! - **Per frame.** Every H.264 and HEVC surface carries `INSERT_AUD` = false: \[measured\]
//!   without it every access unit starts with an AUD, although the header
//!   calls false the default. A forced key frame is the forced picture type IDR (AV1: frame type
//!   key) with the header flags on that surface; \[measured\] it restarts the GOP.
//! - **Regions** (`super::roi`). Where the codec's `CAP_ROI` is set and the session
//!   records a bitrate, every in-flight slot has a linear GRAY32 surface in host memory made at
//!   open, as AMD's `SimpleROI` sample makes it. The frames carry their slot's map from the
//!   session's first marked region on, and then always, a map of zeros once the regions are
//!   gone; a session that never marks one submits none. \[measured, runtime 1.5.2 on an RX 9000,
//!   `recorder.log`\] With a map of zeros made by `AllocSurface` on every frame, `SubmitInput`
//!   answered `AMF_FAIL` for H.264 and HEVC, while a constant quality, which takes no map,
//!   recorded. \[measured\] The first map on a running HEVC session can force
//!   an IDR. The map of the regions in force is kept once; a
//!   slot's surface is rewritten at its next submit when the regions changed since it was last
//!   written, after its packet left, so a map the encoder may still read is never written. The
//!   runtime moves a submitted map out of host memory: \[measured\] a write into the plane of a
//!   map submitted before crashed the region-change test with an access violation, and with the
//!   conversion back to host memory before a rewrite it passes; the next submit uploads it again.
//!   - A constant quality takes no map: \[measured, tests/amf/regions.rs\] the importance map
//!     left HEVC in CQP unchanged on a Radeon iGPU (the same PSNR inside and outside the
//!     region), and its first frame switched on `cu_qp_delta` in the in-band picture parameter
//!     set, which then differed from the header of the open. `takes_regions` is false in that
//!     mode (a mode without a gain takes no regions).
//! - **Header.** The session's header is the component's `EXTRADATA`, except H.264's before
//!   the first packet: \[measured, runtime 1.4.37 on a Radeon iGPU\] H.264's `EXTRADATA`
//!   lacks the VUI (sample aspect ratio, BT.709 colour, timing) until the first frame is encoded,
//!   while every in-band SPS carries it, so a container would hold other parameter sets than the
//!   stream. The open therefore encodes one frame on a second component with the same
//!   properties and keeps that one's header until the session's own first packet left; from
//!   then on `EXTRADATA` is read (it follows a live bitrate change, as the in-band sets do).
//! - **Steady state allocates nothing of ours** (PL-03): the per-frame values live on the stack
//!   and the packet borrows the runtime's buffer. The runtime's own objects (the surface over a
//!   texture, the output buffer) come from its heap.
//! - **Teardown.** `finish` drains the component and hands out what was in flight; `abandon` and
//!   drop terminate it without a drain. The field order releases the component, the region maps
//!   and the textures before the context, and the context before the runtime.

use bsp_model::clip::VideoCodec;
use bsp_model::control::EncoderBackend;
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;
use bsp_sdk::amf::amf_sys::{
    AMF_EOF, AMF_INPUT_FULL, AMF_MEMORY_HOST, AMF_NEED_MORE_INPUT, AMF_OK, AMF_REPEAT, AmfVariant,
};
use bsp_sdk::amf::library::AmfLibrary;
use bsp_sdk::amf::object::{AmfComponent, AmfContext, AmfData, AmfSurface};
use bsp_sdk::amf::props::{self, Codec};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};

use super::{roi, setup};
use crate::config::{EncoderConfig, InputFormat, RatePlan, StreamLevel};
use crate::error::EncodeError;
use crate::packet::{DrainWait, EncodedPacket, InputId, KeyframeRequest, SubmitOutcome};
use crate::platform::encoder::{Backend, CompletionMode, RateChange};
use crate::regions::{MarkedRegion, RegionMap};
use crate::ring::SlotRing;

/// How long `finish` waits for the drained frames (our own bound, as NVENC's flush).
const FLUSH_TIMEOUT_MS: i64 = 2_000;

/// One output slot: the frame in it while in flight and its region map.
struct Slot {
    input: InputId,
    pts: Timestamp,
    /// The slot's importance map; `None` when the codec takes no regions.
    roi: Option<AmfSurface>,
    /// The generation of the kept map last written into `roi`.
    roi_written: Option<u64>,
}

/// A registered texture and the frames of it in flight.
struct Input {
    texture: ID3D11Texture2D,
    in_flight: u32,
}

/// An AMF encoder on one D3D11 device.
pub(in crate::platform) struct AmfSession {
    // Field order is drop order (module doc, Teardown).
    component: AmfComponent,
    slots: Vec<Slot>,
    inputs: Vec<Input>,
    context: AmfContext,
    library: AmfLibrary,
    _device: ID3D11Device,
    ring: SlotRing,
    config: EncoderConfig,
    codec: &'static Codec,
    caps: setup::Capabilities,
    /// The map of the regions in force and its generation; `None` without `CAP_ROI`.
    roi_map: Option<(RegionMap, u64)>,
    /// The frames carry their map: a region was marked in this session (module doc, Regions).
    roi_attached: bool,
    /// H.264's header as the stream carries it, until the first packet left (module doc,
    /// Header).
    opening_header: Option<Vec<u8>>,
}

impl Backend for AmfSession {
    fn open(device: &ID3D11Device, config: EncoderConfig) -> Result<Self, EncodeError> {
        let library =
            AmfLibrary::load().map_err(|e| EncodeError::runtime(EncoderBackend::Amf, e))?;
        let context = AmfContext::on(&library, device)
            .map_err(|(call, status)| setup::failed(call, status, "the GPU"))?;
        let component = setup::component(&library, &context, config.codec)?;
        let codec = props::of(config.codec);
        let caps = setup::capabilities(&component, codec)?;
        setup::check(&caps, &config)?;
        let opening_header = match config.codec {
            VideoCodec::H264 => Some(Self::primed_header(&library, &context, codec, &config)?),
            VideoCodec::Hevc | VideoCodec::Av1 => None,
        };
        Self::initialize(&component, &library, codec, &config)?;
        if !caps.query_timeout {
            tracing::warn!(
                "AMF {} does not report a query timeout for {}; a drain may hand out nothing \
                 without waiting",
                library.version,
                config.codec.label()
            );
        }
        let by_bitrate = matches!(config.rate_plan(), RatePlan::Cbr { .. });
        let roi_map = (caps.roi && by_bitrate).then(|| {
            let mut map = roi::map(config.codec, FrameSize::new(config.width, config.height));
            map.fill(roi::importances(&config.regions));
            (map, 0)
        });
        let roi_attached = roi_map.as_ref().is_some_and(|(map, _)| roi::marks(map));
        let mut session = Self {
            component,
            slots: Vec::with_capacity(config.queue_depth),
            inputs: Vec::new(),
            context,
            library,
            _device: device.clone(),
            ring: SlotRing::new(config.queue_depth),
            config,
            codec,
            caps,
            roi_map,
            roi_attached,
            opening_header,
        };
        session.create_slots()?;
        session.check_level()?;
        tracing::info!(
            "AMF {} opened {} at {}x{}, {:?}, regions {}",
            session.library.version,
            config.codec.label(),
            config.width,
            config.height,
            config.rate_control,
            session.roi_map.is_some()
        );
        Ok(session)
    }

    fn config(&self) -> &EncoderConfig {
        &self.config
    }

    fn completion_mode(&self) -> CompletionMode {
        CompletionMode::Timed
    }

    fn max_size(&self) -> FrameSize {
        self.caps.max_size()
    }

    /// A new bitrate or quality level is a dynamic property (`super::setup`, Live change); the
    /// switch between the two is `RateChangeNeedsReopen`. Where the runtime refuses a value,
    /// the values of before are set again and the session goes on with them.
    fn set_rate_control(&mut self, rate_control: RateControl) -> Result<RateChange, EncodeError> {
        let config = EncoderConfig { rate_control, ..self.config };
        let (before, after) = (self.config.rate_plan(), config.rate_plan());
        let same_method = matches!(
            (before, after),
            (RatePlan::Cbr { .. }, RatePlan::Cbr { .. })
                | (RatePlan::ConstantQuality { .. }, RatePlan::ConstantQuality { .. })
        );
        let needs_reopen = |detail: String| EncodeError::RateChangeNeedsReopen {
            backend: EncoderBackend::Amf,
            detail,
        };
        if !same_method {
            return Err(needs_reopen(String::from(
                "the rate control method is a static property of an AMF encoder",
            )));
        }
        let codec = config.codec;
        let list = setup::rate_properties(self.codec, codec, after, Some(before));
        if let Err(error) = setup::apply(&self.component, &list, self.library.version) {
            let back = setup::rate_properties(self.codec, codec, before, Some(after));
            if let Err(restore) = setup::apply(&self.component, &back, self.library.version) {
                tracing::warn!(%restore, "AMF did not take the rate control of before again");
            }
            return Err(needs_reopen(error.to_string()));
        }
        self.config = config;
        Ok(RateChange::InStream)
    }

    fn takes_regions(&self) -> bool {
        self.roi_map.is_some()
    }

    /// Rewrites the kept map (module doc, Regions); AMF is not called.
    fn set_regions(&mut self, regions: SharpRegions) {
        self.config.regions = regions;
        self.set_marked(roi::importances(&regions));
    }

    fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    fn in_flight(&self) -> usize {
        self.ring.len()
    }

    fn input_busy(&self, input: InputId) -> bool {
        self.inputs.get(input.index()).is_some_and(|i| i.in_flight > 0)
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
        self.inputs.push(Input { texture: texture.clone(), in_flight: 0 });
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
        let texture =
            &self.inputs.get(input.index()).ok_or(EncodeError::UnknownInput(input))?.texture;
        let surface = self.context.wrap(texture).map_err(|s| {
            setup::failed("AMFContext::CreateSurfaceFromDX11Native", s, "the input")
        })?;
        surface.set_pts(pts.as_hns());
        self.frame_properties(&surface, slot_index, keyframe)?;
        match self.component.submit(&surface) {
            AMF_OK | AMF_NEED_MORE_INPUT => {}
            AMF_INPUT_FULL => return Ok(SubmitOutcome::Busy),
            status => return Err(setup::failed("AMFComponent::SubmitInput", status, "a frame")),
        }
        // The ring hands out indices below its capacity, which is the number of slots.
        let slot = &mut self.slots[slot_index];
        slot.input = input;
        slot.pts = pts;
        self.ring.push();
        if let Some(entry) = self.inputs.get_mut(input.index()) {
            entry.in_flight += 1;
        }
        Ok(SubmitOutcome::Submitted)
    }

    /// One query for `Oldest`, none for `Never` (module doc, Output).
    fn drain(
        &mut self,
        wait: DrainWait,
        mut f: impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError> {
        if wait == DrainWait::Never || self.ring.oldest().is_none() {
            return Ok(0);
        }
        match self.component.query() {
            (AMF_OK, Some(data)) => self.emit(&data, &mut f).map(|()| 1),
            (AMF_OK | AMF_REPEAT | AMF_EOF, _) => Ok(0),
            (status, _) => Err(setup::failed("AMFComponent::QueryOutput", status, "a packet")),
        }
    }

    /// Drains the component (end of stream) and hands out every frame in flight.
    fn finish(self, mut f: impl FnMut(EncodedPacket<'_>)) -> Result<usize, EncodeError> {
        let mut session = self;
        session
            .component
            .drain()
            .map_err(|s| setup::failed("AMFComponent::Drain", s, "the end of the stream"))?;
        let wait_ms = setup::query_timeout_ms(&session.config);
        let mut idle_ms = 0;
        let mut drained = 0;
        while session.ring.oldest().is_some() {
            match session.component.query() {
                (AMF_OK, Some(data)) => {
                    session.emit(&data, &mut f)?;
                    drained += 1;
                    idle_ms = 0;
                }
                (AMF_EOF, _) => break,
                (AMF_OK | AMF_REPEAT, _) => {
                    idle_ms += wait_ms;
                    if idle_ms > FLUSH_TIMEOUT_MS {
                        return Err(EncodeError::Timeout {
                            millis: u32::try_from(FLUSH_TIMEOUT_MS).unwrap_or(u32::MAX),
                        });
                    }
                }
                (status, _) => {
                    return Err(setup::failed("AMFComponent::QueryOutput", status, "the drain"));
                }
            }
        }
        Ok(drained)
    }

    /// Drop terminates the component without a drain.
    fn abandon(self) {}

    fn sequence_header(&self) -> Result<Vec<u8>, EncodeError> {
        if let Some(header) = &self.opening_header {
            return Ok(header.clone());
        }
        setup::sequence_header(&self.component, self.config.codec)
    }
}

impl AmfSession {
    /// Sets the static properties and the named level, then `Init`. A failure while a level is
    /// named is `LevelRefused` (`super::setup`, Level).
    fn initialize(
        component: &AmfComponent,
        library: &AmfLibrary,
        codec: &Codec,
        config: &EncoderConfig,
    ) -> Result<(), EncodeError> {
        let runtime = library.version;
        setup::apply(component, &setup::static_properties(codec, config), runtime)?;
        let level_refused = |error: EncodeError| EncodeError::LevelRefused {
            backend: EncoderBackend::Amf,
            detail: error.to_string(),
        };
        if let Some(level) = config.level {
            setup::apply(component, &setup::level_properties(codec, level), runtime)
                .map_err(level_refused)?;
        }
        let (width, height) = (config.width, config.height);
        let to_i32 = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let format = setup::surface_format(config.format);
        component.init(format, to_i32(width), to_i32(height)).map_err(|status| {
            let error = setup::failed("AMFComponent::Init", status, "the encoder");
            if config.level.is_some() { level_refused(error) } else { error }
        })
    }

    /// The header a stream of `config` carries: one frame encoded on a component of its own,
    /// then its `EXTRADATA` (module doc, Header). The frame is an uninitialised host surface; only
    /// its header is kept.
    fn primed_header(
        library: &AmfLibrary,
        context: &AmfContext,
        codec: &Codec,
        config: &EncoderConfig,
    ) -> Result<Vec<u8>, EncodeError> {
        let what = "the header's frame";
        let probe = setup::component(library, context, config.codec)?;
        Self::initialize(&probe, library, codec, config)?;
        let to_i32 = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let format = setup::surface_format(config.format);
        let frame = context
            .host_surface(format, to_i32(config.width), to_i32(config.height))
            .map_err(|s| setup::failed("AMFContext::AllocSurface", s, what))?;
        match probe.submit(&frame) {
            AMF_OK | AMF_NEED_MORE_INPUT => {}
            status => return Err(setup::failed("AMFComponent::SubmitInput", status, what)),
        }
        probe.drain().map_err(|s| setup::failed("AMFComponent::Drain", s, what))?;
        let wait_ms = setup::query_timeout_ms(config);
        let mut idle_ms = 0;
        loop {
            match probe.query() {
                (AMF_OK, Some(_)) | (AMF_EOF, _) => break,
                (AMF_OK | AMF_REPEAT, _) => {
                    idle_ms += wait_ms;
                    if idle_ms > FLUSH_TIMEOUT_MS {
                        return Err(EncodeError::Timeout {
                            millis: u32::try_from(FLUSH_TIMEOUT_MS).unwrap_or(u32::MAX),
                        });
                    }
                }
                (status, _) => {
                    return Err(setup::failed("AMFComponent::QueryOutput", status, what));
                }
            }
        }
        setup::sequence_header(&probe, config.codec)
    }

    /// A named level the header does not carry is refused (`super::setup`, Level).
    fn check_level(&self) -> Result<(), EncodeError> {
        let Some(named) = self.config.level else {
            return Ok(());
        };
        let codec = self.config.codec;
        let header = StreamLevel::of_header(codec, &self.sequence_header()?)?;
        if setup::keeps_level(codec, named, header) {
            return Ok(());
        }
        Err(EncodeError::LevelRefused {
            backend: EncoderBackend::Amf,
            detail: format!("the open asked for {named:?} and its header names {header:?}"),
        })
    }

    fn create_slots(&mut self) -> Result<(), EncodeError> {
        let blocks = self.roi_map.as_ref().map(|(map, _)| {
            let rows = map.values().len().div_ceil(map.columns().max(1) as usize);
            (map.columns(), rows)
        });
        for _ in 0..self.config.queue_depth {
            let roi = match blocks {
                Some((columns, rows)) => Some(self.roi_surface(columns, rows)?),
                None => None,
            };
            self.slots.push(Slot {
                input: InputId::new(0),
                pts: Timestamp::default(),
                roi,
                roi_written: None,
            });
        }
        Ok(())
    }

    /// A host-memory GRAY32 surface of `columns` x `rows` entries whose rows hold them.
    fn roi_surface(&self, columns: u32, rows: usize) -> Result<AmfSurface, EncodeError> {
        let to_i32 = |value: usize| i32::try_from(value).unwrap_or(i32::MAX);
        let surface = self
            .context
            .region_map(to_i32(columns as usize), to_i32(rows))
            .map_err(|s| setup::failed("AMFContext1::AllocSurfaceEx", s, "a region map"))?;
        let fits = surface.plane().is_some_and(|(_, pitch)| pitch >= columns as usize * 4);
        if !fits {
            return Err(EncodeError::InvalidConfig("AMF made a region map without room for it"));
        }
        Ok(surface)
    }

    /// Writes rectangles with values of the caller's choice into the kept map: what
    /// `set_regions` does with the steps' importances, open for a measurement of other ones.
    /// The config's regions stay as they are.
    pub(in crate::platform) fn set_marked(&mut self, regions: impl Iterator<Item = MarkedRegion>) {
        if let Some((map, generation)) = self.roi_map.as_mut() {
            map.fill(regions);
            *generation += 1;
            self.roi_attached |= roi::marks(map);
        }
    }

    /// The per-frame properties of `surface` (module doc, Per frame and Regions).
    fn frame_properties(
        &mut self,
        surface: &AmfSurface,
        slot_index: usize,
        keyframe: KeyframeRequest,
    ) -> Result<(), EncodeError> {
        let runtime = self.library.version;
        let refused = |name, status| setup::refused(name, status, runtime);
        if let Some(aud) = self.codec.insert_aud {
            surface.set(aud, AmfVariant::boolean(false)).map_err(|s| refused(aud, s))?;
        }
        if keyframe == KeyframeRequest::Force {
            let (name, key) = self.codec.force_type;
            surface.set(name, AmfVariant::int(key)).map_err(|s| refused(name, s))?;
            for &flag in self.codec.insert_headers {
                surface.set(flag, AmfVariant::boolean(true)).map_err(|s| refused(flag, s))?;
            }
        }
        let Some((map, generation)) = self.roi_map.as_ref().filter(|_| self.roi_attached) else {
            return Ok(());
        };
        let slot = &mut self.slots[slot_index];
        let Some(roi) = slot.roi.as_ref() else {
            return Ok(());
        };
        if slot.roi_written != Some(*generation) {
            if roi.memory_type() != AMF_MEMORY_HOST {
                roi.convert(AMF_MEMORY_HOST)
                    .map_err(|s| setup::failed("AMFSurface::Convert", s, "a region map"))?;
            }
            write_map(roi, map);
            slot.roi_written = Some(*generation);
        }
        let name = self.codec.roi;
        surface.set(name, AmfVariant::interface(roi.as_interface())).map_err(|s| refused(name, s))
    }

    /// Hands the packet in `data` to `f` and frees the oldest slot and its input.
    fn emit(
        &mut self,
        data: &AmfData,
        f: &mut impl FnMut(EncodedPacket<'_>),
    ) -> Result<(), EncodeError> {
        let Some(slot_index) = self.ring.oldest() else {
            return Ok(());
        };
        let (input, pts) = (self.slots[slot_index].input, self.slots[slot_index].pts);
        let (name, key) = self.codec.output_type;
        let keyframe = data.int(name) == Some(key);
        let buffer = data
            .buffer()
            .map_err(|s| setup::failed("AMFData::QueryInterface (AMFBuffer)", s, "a packet"))?;
        f(EncodedPacket { data: buffer.bytes(), pts, keyframe, input });
        self.ring.pop();
        self.opening_header = None;
        if let Some(entry) = self.inputs.get_mut(input.index()) {
            entry.in_flight = entry.in_flight.saturating_sub(1);
        }
        Ok(())
    }
}

/// Copies `map` into the GRAY32 surface `roi`, one unsigned 32-bit importance per block; the
/// surface was checked to hold the map's rows (`AmfSession::roi_surface`).
fn write_map(roi: &AmfSurface, map: &RegionMap) {
    let Some((memory, pitch)) = roi.plane() else {
        return;
    };
    let columns = map.columns() as usize;
    for (row, values) in map.values().chunks(columns.max(1)).enumerate() {
        let start = memory.as_ptr().wrapping_add(row * pitch);
        // SAFETY: the plane holds a row of `columns` four-byte entries every `pitch` bytes for
        // every row of the map (`roi_surface`); the encoder reads no slot's map between the
        // slot's packet leaving and its next submit, which is when this runs.
        let line = unsafe { std::slice::from_raw_parts_mut(start, values.len() * 4) };
        for (entry, &value) in line.as_chunks_mut::<4>().0.iter_mut().zip(values) {
            *entry = u32::from(value.unsigned_abs()).to_ne_bytes();
        }
    }
}
