//! The open of one stream on a started session (module doc of `super`, The open).
//!
//! - **The parameters** start from the stream's own record (codec, size, chroma, bit depth), then
//!   `MFXVideoDECODE_DecodeHeader` reads the decoder header (AV1's config OBUs, the parameter
//!   sets of HEVC and H.264) into them; a stream without a header keeps the record's. The output
//!   is ours in either case: system memory, `AsyncDepth` 1, NV12 for 8-bit and P010 for 10-bit
//!   4:2:0, AYUV and Y410 for 4:4:4.
//! - **The query.** `MFXVideoDECODE_Query` takes the parameters when it answers no error (a
//!   warning counts, `MFX_WRN_PARTIAL_ACCELERATION` does not: that is the CPU) and keeps the codec
//!   and the format. A no is told apart by asking again: the stream in 8-bit 4:2:0 at its size,
//!   then at [`PROBE`] size. Not at 8-bit 4:2:0 and not at the probe size is `Codec`; only at the
//!   probe size is `Size`; at 8-bit 4:2:0 but not in 8-bit 4:4:4 is `FullChroma`; else
//!   `BitDepth`.
//! - **The init** (`MFXVideoDECODE_Init`) failing is `Failed`; answered with partial
//!   acceleration it is the refusal of the codec, and the decoder is closed again.

use bsp_model::clip::VideoCodec;
use bsp_sdk::vpl::vpl_sys::{
    Bitstream, FrameInfo, InfoMfx, MFX_BITSTREAM_COMPLETE_FRAME, MFX_CHROMAFORMAT_YUV420,
    MFX_CHROMAFORMAT_YUV444, MFX_CODEC_AV1, MFX_CODEC_AVC, MFX_CODEC_HEVC, MFX_ERR_NONE,
    MFX_ERR_UNSUPPORTED, MFX_FOURCC_AYUV, MFX_FOURCC_NV12, MFX_FOURCC_P010, MFX_FOURCC_Y410,
    MFX_IOPATTERN_OUT_SYSTEM_MEMORY, MFX_PICSTRUCT_PROGRESSIVE, MFX_WRN_PARTIAL_ACCELERATION,
    VideoParam,
};

use super::runtime::{Runtime, failed};
use crate::error::{DecodeError, Refusal};

/// The size a refusal and the 4:4:4 answer are asked at (our own choice, as bsp-encode's probe).
pub(super) const PROBE: (u32, u32) = (1280, 720);

/// The clip's video as the open needs to know it, from the record of its sample entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stream {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    /// 4:4:4: a chroma sample per pixel; 4:2:0 otherwise.
    pub full_chroma: bool,
}

impl Stream {
    fn refused(&self, why: Refusal) -> DecodeError {
        let Self { codec, full_chroma, bit_depth, .. } = *self;
        DecodeError::Refused { codec, full_chroma, bit_depth, why }
    }
}

/// oneVPL's name for a codec.
const fn mfx_codec(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::Av1 => MFX_CODEC_AV1,
        VideoCodec::Hevc => MFX_CODEC_HEVC,
        VideoCodec::H264 => MFX_CODEC_AVC,
    }
}

/// The output format of a stream (module doc, The parameters): the fourcc and the chroma format.
pub(super) const fn format(full_chroma: bool, bit_depth: u8) -> (u32, u16) {
    match (full_chroma, bit_depth > 8) {
        (false, false) => (MFX_FOURCC_NV12, MFX_CHROMAFORMAT_YUV420),
        (false, true) => (MFX_FOURCC_P010, MFX_CHROMAFORMAT_YUV420),
        (true, false) => (MFX_FOURCC_AYUV, MFX_CHROMAFORMAT_YUV444),
        (true, true) => (MFX_FOURCC_Y410, MFX_CHROMAFORMAT_YUV444),
    }
}

/// A size in 16s, as the runtime's surfaces are laid out.
fn aligned(size: u32) -> u16 {
    u16::try_from(size.div_ceil(16) * 16).unwrap_or(u16::MAX)
}

/// Puts our output on `video` (module doc, The parameters).
fn with_output(video: &mut VideoParam, full_chroma: bool, bit_depth: u8) {
    let (fourcc, chroma_format) = format(full_chroma, bit_depth);
    let info = &mut video.mfx.frame_info;
    info.fourcc = fourcc;
    info.chroma_format = chroma_format;
    info.bit_depth_luma = u16::from(bit_depth);
    info.bit_depth_chroma = u16::from(bit_depth);
    // P010 in system memory holds its samples in the high bits.
    info.shift = u16::from(fourcc == MFX_FOURCC_P010);
    video.io_pattern = MFX_IOPATTERN_OUT_SYSTEM_MEMORY;
    video.async_depth = 1;
}

/// The parameters of `codec` at `width` x `height` from the record alone.
fn record_params(
    codec: VideoCodec,
    (width, height): (u32, u32),
    full_chroma: bool,
    bit_depth: u8,
) -> VideoParam {
    let crop = |size: u32| u16::try_from(size).unwrap_or(u16::MAX);
    let frame_info = FrameInfo {
        width: aligned(width),
        height: aligned(height),
        crop_w: crop(width),
        crop_h: crop(height),
        pic_struct: MFX_PICSTRUCT_PROGRESSIVE,
        ..FrameInfo::default()
    };
    let mut video = VideoParam {
        mfx: InfoMfx { codec_id: mfx_codec(codec), frame_info, ..InfoMfx::default() },
        ..VideoParam::default()
    };
    with_output(&mut video, full_chroma, bit_depth);
    video
}

/// The stream's parameters: the record's, read over by `DecodeHeader` on `header` (module doc).
fn header_params(
    runtime: &Runtime,
    stream: &Stream,
    header: &[u8],
) -> Result<VideoParam, DecodeError> {
    let size = (stream.width, stream.height);
    let mut video = record_params(stream.codec, size, stream.full_chroma, stream.bit_depth);
    if header.is_empty() {
        return Ok(video);
    }
    let mut bytes = header.to_vec();
    let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut bitstream = Bitstream {
        encrypted_data: std::ptr::null_mut(),
        ext_param: std::ptr::null_mut(),
        num_ext_param: 0,
        reserved1: 0,
        codec_id: 0,
        decode_time_stamp: 0,
        time_stamp: 0,
        data: bytes.as_mut_ptr(),
        data_offset: 0,
        data_length: length,
        max_length: length,
        pic_struct: 0,
        frame_type: 0,
        data_flag: MFX_BITSTREAM_COMPLETE_FRAME,
        reserved2: 0,
    };
    // SAFETY: a live session; the bitstream points at `bytes`, which outlives the call, and the
    // parameters are a live local.
    let status = unsafe {
        (runtime.decode().decode_header)(runtime.session(), &raw mut bitstream, &raw mut video)
    };
    match status {
        status if status >= MFX_ERR_NONE => {
            with_output(&mut video, stream.full_chroma, stream.bit_depth);
            Ok(video)
        }
        MFX_ERR_UNSUPPORTED => Err(stream.refused(Refusal::Codec)),
        status => Err(failed("MFXVideoDECODE_DecodeHeader", status)),
    }
}

/// Whether the decoder takes `video` (module doc, The query).
fn accepts(runtime: &Runtime, video: &VideoParam) -> bool {
    let mut asked = *video;
    let mut answer = *video;
    // SAFETY: a live session; both parameter sets are live locals without extended buffers.
    let status =
        unsafe { (runtime.decode().query)(runtime.session(), &raw mut asked, &raw mut answer) };
    status >= MFX_ERR_NONE
        && status != MFX_WRN_PARTIAL_ACCELERATION
        && answer.mfx.codec_id == asked.mfx.codec_id
        && answer.mfx.frame_info.fourcc == asked.mfx.frame_info.fourcc
}

/// Whether the decoder takes `codec` at [`PROBE`] size in this chroma format and bit depth.
pub(super) fn accepts_at_probe(
    runtime: &Runtime,
    codec: VideoCodec,
    full_chroma: bool,
    bit_depth: u8,
) -> bool {
    accepts(runtime, &record_params(codec, PROBE, full_chroma, bit_depth))
}

/// Which part of `stream` the decoder does not take (module doc, The query).
fn refusal(runtime: &Runtime, stream: &Stream) -> Refusal {
    let size = (stream.width, stream.height);
    if !accepts(runtime, &record_params(stream.codec, size, false, 8)) {
        return if accepts_at_probe(runtime, stream.codec, false, 8) {
            Refusal::Size
        } else {
            Refusal::Codec
        };
    }
    if stream.full_chroma && !accepts(runtime, &record_params(stream.codec, size, true, 8)) {
        Refusal::FullChroma
    } else {
        Refusal::BitDepth
    }
}

/// Opens the decoder of `stream` on `runtime` and answers the parameters it was made with, or
/// why the GPU does not decode the stream (module doc).
pub(super) fn open(
    runtime: &mut Runtime,
    stream: &Stream,
    header: &[u8],
) -> Result<VideoParam, DecodeError> {
    let mut video = header_params(runtime, stream, header)?;
    if !accepts(runtime, &video) {
        let why = refusal(runtime, stream);
        tracing::info!(?why, ?stream, "decode: oneVPL does not take the video");
        return Err(stream.refused(why));
    }
    // SAFETY: a live session and live parameters without extended buffers.
    let status = unsafe { (runtime.decode().init)(runtime.session(), &raw mut video) };
    if status < MFX_ERR_NONE {
        return Err(failed("MFXVideoDECODE_Init", status));
    }
    runtime.set_decoding();
    if status == MFX_WRN_PARTIAL_ACCELERATION {
        tracing::warn!(?stream, "decode: oneVPL would decode partly on the CPU; refused");
        return Err(stream.refused(Refusal::Codec));
    }
    Ok(video)
}
