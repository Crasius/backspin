//! One clip's NVDEC session: the parser, the decoder, and the copy of each shown frame into the
//! clip's frame pool.
//!
//! - **Parser.** NVIDIA's parser splits the samples into pictures and calls back on the calling
//!   thread inside `cuvidParseVideoData`: the sequence callback (format known), the decode
//!   callback (a picture to decode) and the display callback (a picture to show, in display
//!   order). The callbacks only record; their state is a heap [`State`] whose address the parser
//!   holds, touched by nobody else while a parse runs.
//! - **No display delay** (`ulMaxDisplayDelay` 0): a picture is handed out as soon as the parser
//!   knows it is shown, so the frame of a sample is out when its send returns, and nothing waits
//!   inside the parser for a drain.
//! - **Map, copy, unmap at once.** After each parse every wanted picture the display callback named is
//!   mapped (`cuvidMapVideoFrame64` waits for its decode), copied on our stream into a pool buffer
//!   and unmapped before the next parse: the parser may reuse a surface only once its frame is
//!   unmapped \[docs: NVDEC programming guide, "the decoding thread must ensure to not reuse the
//!   corresponding decode picture buffer ... until its entry is consumed and freed by mapping
//!   thread"\]. The UI never holds an NVDEC surface, so the surface count stays the minimum. An
//!   unwanted picture (`crate::decoder`, Asked before it is copied) is not mapped: nothing waits
//!   for its decode.
//! - **Surfaces:** the sequence's `min_num_decode_surfaces` plus [`SURFACE_MARGIN`]; the decoder
//!   made at open has [`OPEN_SURFACES`] (an AV1 sequence's 8 references, the picture in decode and
//!   the margin) and is made again only when a sequence needs more or another shape.
//! - **Flush** (a seek): the parser is made again and primed with the config OBUs, as `FFmpeg`'s
//!   `cuviddec` flushes; the decoder and the pool stay. A fresh parser holds no reference of the
//!   old position, which `CUVID_PKT_DISCONTINUITY` would leave to the parser's own judgement.
//! - **Errors:** a failed call in a callback is kept and returned by the send that ran it.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Arc;

use super::context::{Context, CudaError, Current, check};
use super::cuda_sys::{
    CU_MEMORYTYPE_DEVICE, CU_STREAM_NON_BLOCKING, CuDevicePtr, CuStream, CudaMemcpy2d,
};
use super::cuvid_sys::{
    CUDA_VIDEO_CHROMA_FORMAT_444, CUDA_VIDEO_CODEC_AV1, CUDA_VIDEO_CREATE_PREFER_CUVID,
    CUDA_VIDEO_DEINTERLACE_MODE_WEAVE, CUVID_PKT_ENDOFPICTURE, CUVID_PKT_TIMESTAMP, CuVideoDecoder,
    CuVideoFormat, CuVideoFormatEx, CuVideoParser, CuvidDecodeCreateInfo, CuvidParserDispInfo,
    CuvidParserParams, CuvidPicParams, CuvidProcParams, CuvidSourceDataPacket, RAW_SEQHDR_CAPACITY,
    ShortRect, Zeroable,
};
use super::frame::{GpuFrame, Layout, Pool};
use super::{OpenError, Stream, chroma_format, surface_format};
use crate::decoder::{EVERY, Wanted};

/// Surfaces above the sequence's minimum. Our budget: the parser's own lead.
const SURFACE_MARGIN: u32 = 2;
/// Surfaces of the decoder made at open (module doc).
const OPEN_SURFACES: u32 = 8 + 1 + SURFACE_MARGIN + 1;

/// The shape a decoder is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    /// `cudaVideoCodec`.
    codec: u32,
    coded: (u32, u32),
    display: (u32, u32),
    bit_depth: u8,
    /// 4:4:4: the decoder maps planar frames with a chroma sample per pixel, never a
    /// 4:2:0 picture of the stream.
    full_chroma: bool,
}

impl Shape {
    /// NVDEC's output size: the display size rounded up to even, as 4:2:0 needs. The planes of
    /// a mapped surface lie this many rows apart (`copy_planes`).
    fn target(&self) -> (u32, u32) {
        ((self.display.0 + 1) & !1, (self.display.1 + 1) & !1)
    }

    fn layout(&self) -> Layout {
        let size = |value: u32| usize::try_from(value).unwrap_or(0);
        Layout {
            width: size(self.display.0),
            height: size(self.display.1),
            bit_depth: self.bit_depth,
            full_chroma: self.full_chroma,
        }
    }
}

/// A `CUvideodecoder` and what it was made for.
struct Session {
    raw: CuVideoDecoder,
    shape: Shape,
    surfaces: u32,
}

impl Session {
    /// Makes a decoder; the context must be current.
    fn create(current: &Current<'_>, shape: Shape, surfaces: u32) -> Result<Self, CudaError> {
        let short = |value: u32| i16::try_from(value).unwrap_or(i16::MAX);
        let (target_width, target_height) = shape.target();
        let mut info = CuvidDecodeCreateInfo::zeroed();
        info.width = shape.coded.0;
        info.height = shape.coded.1;
        info.max_width = shape.coded.0;
        info.max_height = shape.coded.1;
        info.num_decode_surfaces = surfaces;
        info.codec_type = shape.codec;
        info.chroma_format = chroma_format(shape.full_chroma);
        info.creation_flags = CUDA_VIDEO_CREATE_PREFER_CUVID;
        info.bit_depth_minus8 = u32::from(shape.bit_depth.saturating_sub(8));
        info.display_area = ShortRect {
            left: 0,
            top: 0,
            right: short(shape.display.0),
            bottom: short(shape.display.1),
        };
        info.output_format = surface_format(shape.full_chroma, shape.bit_depth);
        info.deinterlace_mode = CUDA_VIDEO_DEINTERLACE_MODE_WEAVE;
        info.target_width = target_width;
        info.target_height = target_height;
        // One frame is mapped at a time (module doc).
        info.num_output_surfaces = 1;
        let mut raw = std::ptr::null_mut();
        // SAFETY: both pointers are live locals; the context is current (`current`). The decoder
        // is destroyed once in `Session::destroy`.
        let status = unsafe { (current.api().create_decoder)(&raw mut raw, &raw mut info) };
        check("cuvidCreateDecoder", status)?;
        Ok(Self { raw, shape, surfaces })
    }

    fn fits(&self, shape: Shape, surfaces: u32) -> bool {
        self.shape == shape && surfaces <= self.surfaces
    }

    /// Destroys the decoder; the context must be current.
    fn destroy(self, current: &Current<'_>) {
        // SAFETY: `raw` is a live decoder, destroyed once (`self` is moved), with no frame mapped.
        let status = unsafe { (current.api().destroy_decoder)(self.raw) };
        if let Err(error) = check("cuvidDestroyDecoder", status) {
            tracing::warn!(%error, "decode: NVDEC decoder not destroyed");
        }
    }
}

/// What the parser's callbacks share with the decoder (module doc, Parser).
struct State {
    context: Arc<Context>,
    session: Option<Session>,
    pool: Arc<Pool>,
    pool_frames: usize,
    /// Pictures the display callback named since the last parse: surface and timestamp.
    shown: Vec<(i32, i64)>,
    error: Option<CudaError>,
}

impl State {
    /// The sequence callback: keeps the decoder when it fits, makes it again otherwise. Answers
    /// the surface count (more than 1 overrides the parser's), or 0 to stop the parse.
    fn sequence(&mut self, format: &CuVideoFormat) -> i32 {
        let area = &format.display_area;
        let side = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
        let shape = Shape {
            codec: format.codec,
            coded: (format.coded_width, format.coded_height),
            display: (side(area.left, area.right), side(area.top, area.bottom)),
            bit_depth: 8 + format.bit_depth_luma_minus8,
            full_chroma: format.chroma_format == CUDA_VIDEO_CHROMA_FORMAT_444,
        };
        let surfaces = u32::from(format.min_num_decode_surfaces) + SURFACE_MARGIN;
        if let Some(session) = &self.session
            && session.fits(shape, surfaces)
        {
            return i32::try_from(session.surfaces).unwrap_or(0);
        }
        let context = Arc::clone(&self.context);
        let current = match context.current() {
            Ok(current) => current,
            Err(error) => return self.fail(error),
        };
        if let Some(old) = self.session.take() {
            old.destroy(&current);
        }
        let surfaces = surfaces.max(OPEN_SURFACES);
        tracing::info!(?shape, surfaces, "decode: NVDEC decoder made for the sequence");
        match Session::create(&current, shape, surfaces) {
            Ok(session) => {
                if self.pool.layout() != shape.layout() {
                    self.pool =
                        Pool::new(Arc::clone(&self.context), shape.layout(), self.pool_frames);
                }
                self.session = Some(session);
                i32::try_from(surfaces).unwrap_or(0)
            }
            Err(error) => self.fail(error),
        }
    }

    fn decode(&mut self, params: *mut CuvidPicParams) -> i32 {
        let Some(session) = &self.session else {
            return 0;
        };
        let Ok(current) = self.context.current() else {
            return 0;
        };
        // SAFETY: `params` is the parser's picture, valid for this callback; the decoder is live
        // and the context current.
        let status = unsafe { (current.api().decode_picture)(session.raw, params) };
        drop(current);
        match check("cuvidDecodePicture", status) {
            Ok(()) => 1,
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, error: CudaError) -> i32 {
        self.error.get_or_insert(error);
        0
    }
}

unsafe extern "system" fn on_sequence(user: *mut c_void, format: *mut CuVideoFormat) -> i32 {
    // SAFETY: `user` is the decoder's `State`, which nothing else touches during a parse (module
    // doc, Parser).
    let state = unsafe { &mut *user.cast::<State>() };
    // SAFETY: the parser passes its format, valid for this callback.
    let Some(format) = (unsafe { format.as_ref() }) else {
        return 0;
    };
    state.sequence(format)
}

unsafe extern "system" fn on_decode(user: *mut c_void, params: *mut CuvidPicParams) -> i32 {
    // SAFETY: as in `on_sequence`.
    let state = unsafe { &mut *user.cast::<State>() };
    state.decode(params)
}

unsafe extern "system" fn on_display(user: *mut c_void, info: *mut CuvidParserDispInfo) -> i32 {
    // SAFETY: as in `on_sequence`.
    let state = unsafe { &mut *user.cast::<State>() };
    // SAFETY: the parser passes its display info, valid for this callback; null at the stream's
    // end.
    if let Some(info) = unsafe { info.as_ref() } {
        state.shown.push((info.picture_index, info.timestamp));
    }
    1
}

/// One clip's NVDEC decoder (module doc).
pub(crate) struct NvDecoder {
    context: Arc<Context>,
    parser: CuVideoParser,
    /// Owned; freed in `drop` after the parser that points at it.
    state: *mut State,
    /// `cudaVideoCodec` of the clip.
    codec: u32,
    /// AV1's sequence header for the parser's system layer; it points into this box.
    ext: Box<CuVideoFormatEx>,
    stream: CuStream,
    /// The frames that came out, the unwanted ones without a picture.
    ready: VecDeque<(i64, Option<GpuFrame>)>,
}

// SAFETY: the decoder lives on the decode thread; it moves there once, and its raw handles and
// state are only used through `&mut self` (module doc of `context`, Threads).
unsafe impl Send for NvDecoder {}

impl NvDecoder {
    /// Makes the decoder for `stream` with a pool of `pool_frames`, and the parser, which holds the
    /// config OBUs as its sequence header; the first send follows a [`NvDecoder::prime`]. The caller
    /// checked the decoder's caps.
    pub(crate) fn open(
        context: Arc<Context>,
        stream: &Stream,
        config: &[u8],
        pool_frames: usize,
    ) -> Result<Self, OpenError> {
        let codec = super::cuvid_codec(stream.codec);
        let shape = Shape {
            codec,
            coded: (stream.width, stream.height),
            display: (stream.width, stream.height),
            bit_depth: stream.bit_depth,
            full_chroma: stream.full_chroma,
        };
        let mut ext = Box::new(CuVideoFormatEx::zeroed());
        // HEVC and H.264 carry their parameter sets to the parser as data ([`NvDecoder::prime`]).
        if codec == CUDA_VIDEO_CODEC_AV1 && config.len() <= RAW_SEQHDR_CAPACITY {
            ext.format.codec = CUDA_VIDEO_CODEC_AV1;
            ext.raw_seqhdr_data[..config.len()].copy_from_slice(config);
            ext.format.seqhdr_data_length = u32::try_from(config.len()).unwrap_or(0);
        }
        let current = context.current().map_err(OpenError::Cuda)?;
        let session = Session::create(&current, shape, OPEN_SURFACES).map_err(OpenError::Cuda)?;
        let mut stream_handle = std::ptr::null_mut();
        // SAFETY: the pointer is a live local; the context is current; destroyed once in `drop`.
        let status = unsafe {
            (current.api().stream_create)(&raw mut stream_handle, CU_STREAM_NON_BLOCKING)
        };
        if let Err(error) = check("cuStreamCreate", status) {
            session.destroy(&current);
            return Err(OpenError::Cuda(error));
        }
        drop(current);
        let state = Box::into_raw(Box::new(State {
            pool: Pool::new(Arc::clone(&context), shape.layout(), pool_frames),
            context: Arc::clone(&context),
            session: Some(session),
            pool_frames,
            shown: Vec::with_capacity(4),
            error: None,
        }));
        let mut decoder = Self {
            context,
            parser: std::ptr::null_mut(),
            state,
            codec,
            ext,
            stream: stream_handle,
            ready: VecDeque::with_capacity(4),
        };
        decoder.new_parser().map_err(OpenError::Cuda)?;
        Ok(decoder)
    }

    fn state(&mut self) -> &mut State {
        // SAFETY: `state` is the live box made in `open`; `&mut self` makes this the only access.
        unsafe { &mut *self.state }
    }

    fn new_parser(&mut self) -> Result<(), CudaError> {
        let surfaces =
            self.state().session.as_ref().map_or(OPEN_SURFACES, |session| session.surfaces);
        let mut params = CuvidParserParams::zeroed();
        params.codec_type = self.codec;
        params.max_num_decode_surfaces = surfaces;
        params.max_display_delay = 0;
        params.user_data = self.state.cast();
        params.sequence_callback = Some(on_sequence);
        params.decode_picture = Some(on_decode);
        params.display_picture = Some(on_display);
        if self.ext.format.seqhdr_data_length > 0 {
            params.ext_video_info = &raw mut *self.ext;
        }
        let current = self.context.current()?;
        let mut parser = std::ptr::null_mut();
        // SAFETY: the pointers are live: a local, the params, the state box and the ext box, both
        // of which outlive the parser (`drop`). The parser is destroyed once.
        let status =
            unsafe { (current.api().create_video_parser)(&raw mut parser, &raw mut params) };
        check("cuvidCreateVideoParser", status)?;
        self.parser = parser;
        Ok(())
    }

    fn destroy_parser(&mut self, current: &Current<'_>) {
        if self.parser.is_null() {
            return;
        }
        // SAFETY: a live parser, destroyed once (the field is cleared).
        let status = unsafe { (current.api().destroy_video_parser)(self.parser) };
        self.parser = std::ptr::null_mut();
        if let Err(error) = check("cuvidDestroyVideoParser", status) {
            tracing::warn!(%error, "decode: NVDEC parser not destroyed");
        }
    }

    /// Sends the config OBUs, or the parameter sets of HEVC or H.264 as an Annex B byte stream,
    /// without a timestamp: they make no picture.
    pub(crate) fn prime(&mut self, config: &[u8]) -> Result<(), CudaError> {
        self.parse(config, (0, 0), EVERY)
    }

    /// Sends one sample as the parser reads its codec (AV1's OBUs, an Annex B byte stream for
    /// HEVC and H.264), whose frame comes out with `pts` from [`NvDecoder::receive`].
    /// The frames that come out are copied when they are `wanted`.
    pub(crate) fn send(
        &mut self,
        sample: &[u8],
        pts: i64,
        wanted: Wanted<'_>,
    ) -> Result<(), CudaError> {
        self.parse(sample, (CUVID_PKT_TIMESTAMP | CUVID_PKT_ENDOFPICTURE, pts), wanted)
    }

    /// The pts of the next frame that came out, and the frame when it was wanted.
    pub(crate) fn receive(&mut self) -> Option<(i64, Option<GpuFrame>)> {
        self.ready.pop_front()
    }

    /// Forgets everything in flight; the next send starts at a keyframe after [`NvDecoder::prime`]
    /// (module doc, Flush).
    pub(crate) fn flush(&mut self) -> Result<(), CudaError> {
        self.ready.clear();
        self.state().shown.clear();
        let context = Arc::clone(&self.context);
        let current = context.current()?;
        self.destroy_parser(&current);
        drop(current);
        self.new_parser()
    }

    fn parse(
        &mut self,
        data: &[u8],
        (flags, pts): (u32, i64),
        wanted: Wanted<'_>,
    ) -> Result<(), CudaError> {
        let mut packet = CuvidSourceDataPacket {
            flags,
            payload_size: u32::try_from(data.len()).unwrap_or(u32::MAX),
            payload: data.as_ptr(),
            timestamp: pts,
        };
        let context = Arc::clone(&self.context);
        let current = context.current()?;
        // SAFETY: the parser is live and the packet points at `data` for the call; the callbacks
        // run inside it on this thread with the state (module doc, Parser).
        let status = unsafe { (current.api().parse_video_data)(self.parser, &raw mut packet) };
        if let Some(error) = self.state().error.take() {
            self.state().shown.clear();
            return Err(error);
        }
        check("cuvidParseVideoData", status)?;
        self.collect(&current, wanted)
    }

    /// Maps, copies and unmaps every wanted picture the parse showed (module doc).
    fn collect(&mut self, current: &Current<'_>, wanted: Wanted<'_>) -> Result<(), CudaError> {
        let shown = std::mem::take(&mut self.state().shown);
        let mut result = Ok(());
        for &(picture, pts) in &shown {
            if result.is_err() {
                break;
            }
            if wanted(pts) {
                result = self.copy_out(current, picture, pts);
            } else {
                self.ready.push_back((pts, None));
            }
        }
        // Keep the vector's capacity for the next parse.
        let mut shown = shown;
        shown.clear();
        self.state().shown = shown;
        result
    }

    fn copy_out(&mut self, current: &Current<'_>, picture: i32, pts: i64) -> Result<(), CudaError> {
        let stream = self.stream;
        let state = self.state();
        let Some(session) = &state.session else {
            return Ok(());
        };
        let Some(frame) = state.pool.take(current)? else {
            tracing::warn!(pts, "decode: NVDEC frame dropped, every frame buffer is out");
            return Ok(());
        };
        let raw = session.raw;
        let target_height = usize::try_from(session.shape.target().1).unwrap_or(0);
        let mut proc = CuvidProcParams::zeroed();
        proc.progressive_frame = 1;
        proc.output_stream = stream;
        let (mut mapped, mut pitch): (CuDevicePtr, u32) = (0, 0);
        // SAFETY: the decoder is live, `picture` came from its display callback in this parse, and
        // the pointers are live locals; the frame is unmapped below on every path.
        let status = unsafe {
            (current.api().map_video_frame)(
                raw,
                picture,
                &raw mut mapped,
                &raw mut pitch,
                &raw mut proc,
            )
        };
        check("cuvidMapVideoFrame64", status)?;
        let copied = copy_planes(current, stream, &frame, mapped, pitch as usize, target_height);
        // SAFETY: `mapped` is the frame mapped above, unmapped once, after the copy finished.
        let status = unsafe { (current.api().unmap_video_frame)(raw, mapped) };
        copied?;
        check("cuvidUnmapVideoFrame64", status)?;
        self.ready.push_back((pts, Some(frame)));
        Ok(())
    }
}

/// Copies the mapped surface's planes into `frame` and waits for the copy. The surface holds its
/// planes `target_height` rows apart: luma and interleaved chroma, or luma, U and V at 4:4:4
/// \[docs: `cuviddec.h`, `cudaVideoSurfaceFormat_YUV444`, "Planar YUV \[Y plane followed by U and
/// V planes\]"; NVIDIA's `NvDecoder.cpp` reads them at that distance\].
fn copy_planes(
    current: &Current<'_>,
    stream: CuStream,
    frame: &GpuFrame,
    mapped: CuDevicePtr,
    pitch: usize,
    target_height: usize,
) -> Result<(), CudaError> {
    let plane_bytes = u64::try_from(pitch * target_height).unwrap_or(0);
    for (source, plane) in (0_u64..).map(|index| mapped + index * plane_bytes).zip(frame.planes()) {
        let copy = CudaMemcpy2d {
            src_memory_type: CU_MEMORYTYPE_DEVICE,
            src_device: source,
            src_pitch: pitch,
            dst_memory_type: CU_MEMORYTYPE_DEVICE,
            dst_device: plane.pointer,
            dst_pitch: frame.pitch(),
            width_in_bytes: plane.row,
            height: plane.rows,
            ..CudaMemcpy2d::empty()
        };
        // SAFETY: both regions lie inside their allocations (the mapped surface holds the target
        // size, the pool buffer the layout); the struct is a live local.
        let status = unsafe { (current.api().memcpy_2d_async)(&raw const copy, stream) };
        check("cuMemcpy2DAsync", status)?;
    }
    // SAFETY: a live stream of this context.
    let status = unsafe { (current.api().stream_synchronize)(stream) };
    check("cuStreamSynchronize", status)
}

impl Drop for NvDecoder {
    fn drop(&mut self) {
        self.ready.clear();
        let context = Arc::clone(&self.context);
        match context.current() {
            Ok(current) => {
                self.destroy_parser(&current);
                if let Some(session) = self.state().session.take() {
                    session.destroy(&current);
                }
                // SAFETY: the stream made in `open`, destroyed once.
                let status = unsafe { (current.api().stream_destroy)(self.stream) };
                if let Err(error) = check("cuStreamDestroy", status) {
                    tracing::warn!(%error, "decode: CUDA stream not destroyed");
                }
            }
            Err(error) => tracing::warn!(%error, "decode: NVDEC objects not freed"),
        }
        // SAFETY: the box made in `open`; the parser that pointed at it is gone.
        drop(unsafe { Box::from_raw(self.state) });
    }
}
