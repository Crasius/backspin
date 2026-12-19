//! Opening an encoder: what the GPU must support, and the NVENC configuration bsp-encode asks for.
//!
//! Preset and tuning: `NV_ENC_PRESET_P4_GUID` with `NV_ENC_TUNING_INFO_HIGH_QUALITY`, for every
//! codec.
//! - A recording is latency tolerant: a packet only has to reach the replay ring within the
//!   queue depth. The low-latency tunings trade quality for single-frame VBV (an IDR frame may
//!   only spend a few frames' worth of bits, `lowDelayKeyFrameScale`), which starves exactly the
//!   once-a-second keyframes every clip starts on.
//! - High-quality tuning's own latency sources, B-frames and lookahead, are switched off below
//!   (`frameIntervalP` 1, `useBFramesAsRef` disabled, lookahead depth 0), so a frame leaves the
//!   encoder about one encode time after it went in, and inputs come back in submit order.
//! - P4 is the middle of NVENC's seven presets (P1 fastest, P7 best quality). The encoder shares
//!   the GPU with the game, so the choice is checked by the engine's game-impact numbers (PL-07),
//!   not by quality alone; another preset is a one-line change here.
//!
//! The rest is the recorder's stream shape, the same for the three codecs: closed GOP of one
//! second, the IDR period equal to it, the headers a decoder starts with on every keyframe (AV1's
//! sequence header with `repeatSeqHdr`, the parameter sets of HEVC and H.264 with `repeatSPSPPS`),
//! rate control from the settings, colour description from the input format.
//! - AV1: main profile, low-overhead OBUs (not Annex B).
//! - HEVC: Main for NV12, Main 10 for P010, the format range extensions profile
//!   (`NV_ENC_HEVC_PROFILE_FREXT_GUID`, in the stream "Main 4:4:4") for AYUV; an Annex B byte
//!   stream.
//! - H.264: High, 8-bit only. \[docs: `nvEncodeAPI.h`\] NVENC has a High 10 profile and reports
//!   10-bit H.264 per GPU; Backspin does not open it (our own rule: H.264 is the codec that
//!   plays everywhere, and High 10 plays almost nowhere), so P010 with H.264 is refused here.
//! - Neither byte stream carries access unit delimiters, buffering period or picture timing SEI
//!   or filler data: an MP4 sample needs none of them, and the timing SEI would put the rate
//!   control's buffer into the parameter sets (hypothetical reference decoder parameters), which a
//!   live rate change must not rewrite.
//!
//! Which codecs a GPU encodes ([`support`]): `nvEncGetEncodeGUIDs` lists them, and
//! `NV_ENC_CAPS_SUPPORT_10BIT_ENCODE` says per codec whether it takes 10-bit input, both asked
//! of an open session that is never initialized. \[measured on an RTX 5090, driver
//! 32.0.16.2101\] the list names H.264, HEVC and AV1; HEVC and AV1 take 10-bit and frames up to
//! 8192 x 8192, H.264 frames up to 4096 x 4096. \[docs: NVIDIA's Video
//! Encode and Decode Support Matrix\] older GPUs lack AV1, and some lack HEVC; which generation
//! lacks what is NVIDIA's table to state, not ours: the query is the contract.
//!
//! 4:4:4: `NV_ENC_CAPS_SUPPORT_YUV444_ENCODE` says per codec whether the encoder takes
//! a chroma sample per pixel; [`support`] reports it beside the codec's depths, and an open with
//! AYUV input asks for `chromaFormatIDC` 3. \[measured on an RTX 5090, driver 32.0.16.2101\]
//! the cap is set for HEVC and H.264 and not for AV1 (\[docs\] `nvEncodeAPI.h`:
//! AV1 4:4:4 input is "currently not supported"). Backspin opens 4:4:4 for HEVC only: it is
//! the one codec whose 4:4:4 the GPU also decodes, so AYUV with
//! another codec is refused here whatever the cap says. The input is a `DXGI_FORMAT_AYUV`
//! texture registered as `NV_ENC_BUFFER_FORMAT_AYUV`, which bsp-gpu's conversion writes; a BGRA
//! texture registered as `NV_ENC_BUFFER_FORMAT_ARGB` opens too, and NVENC then converts with
//! the matrix and range of the VUI \[measured: flat red, green, blue and white decode within
//! one code value of BT.709 limited range\], at the same quality and a longer encode, so the
//! conversion stays ours. The colour description and
//! the range are those of NV12.
//!
//! Rate control in the session ([`reconfigure_rate`]): a new bitrate, a new constant-quality
//! level or the switch between the two goes into the running session with
//! `nvEncReconfigureEncoder`, which takes the initialize parameters of the open again with the
//! new rate control in their config and nothing else changed. \[docs\] NVENC's programming guide
//! (13.0, "Reconfigure API" and "Dynamic parameter change"): the rate control mode and the
//! average bitrate change on the fly; the GOP structure, the synchronous or asynchronous mode,
//! the bit depth and the chroma format do not, and a call that asks for one of those fails.
//! `resetEncoder` and `forceIDR` stay off unless the caller asks for the reset, so the stream
//! goes on without a keyframe: the header ties `resetEncoder` to an IDR frame, and the guide
//! leaves it to a client that wants the rate control's state reset.
//!
//! Level: unless the config names one, the open leaves the level and tier to NVENC, which
//! picks them from the size, the frame rate and the bitrate. Left to NVENC again in a
//! reconfigure, another bitrate gets another level or tier and with it another sequence header
//! in the running stream, which one MP4 track cannot take \[measured for AV1 on an RTX 5090,
//! driver 32.0.16.2101: 1920 x 1080 at 60 fps names level 4.1 main tier at 8 Mbit/s, 4.1 high at
//! 20, 5.1 high at 100; 2560 x 1440 at 144 fps names 5.2 main at 20 Mbit/s and 5.2 high at 100\].
//! So the encoder reads the level and tier of the open from its sequence header or its sequence
//! parameter set and hands them in with every reconfigure (`Encoder::keep_level`). \[measured for
//! AV1, same runs\] With them the header stays byte for byte; a lower bitrate, one the level still
//! allows and constant quality are taken in the stream; a bitrate above the level is refused with
//! `NV_ENC_ERR_INVALID_PARAM`, "Invalid Level.", in the stream and with the reset, and the
//! session encodes on at the rate it had (1080p60 opened at 8 Mbit/s takes 20 and refuses 100;
//! 1440p144 opened at 20 refuses 100). A stream that names a higher level than its bitrate
//! needs is valid: the level is an upper bound. HEVC has a level and a tier like AV1, H.264 a
//! level only; what each does at a rate change is in the GPU tests' report.
//! A new session that continues an earlier one's stream (the engine's encoder after a device
//! loss, or a game's replay buffer coming back to the capture) needs that header too,
//! and a fresh open picks from the bitrate in force, which a live change may have moved across
//! a tier: so the config can name the level and tier (`EncoderConfig::level`), read from the
//! earlier header, and the open applies them before the initialize as a reconfigure does. A
//! bitrate the named level does not allow is refused at the initialize with the same status
//! (`EncodeError::LevelRefused`, `super::encoder`).
//!
//! QP delta map (sharper regions): the session opens with
//! `NV_ENC_RC_PARAMS::qpMapMode` = `NV_ENC_QP_MAP_DELTA` whether or not the settings mark
//! regions, because the mode belongs to the open and the regions change in the running session.
//! \[measured on an RTX 5090, driver 32.0.16.2101, by the GPU test of the regions\] All
//! three codecs open with it under the constant bitrate and the constant quality the recorder
//! uses; a session in this mode whose frames carry no map takes the encode time of a session
//! without the mode in all three, and for AV1, the one compared, makes a stream of the same
//! size and quality. Where NVENC refuses the open, the encoder opens once more
//! without the mode and takes no regions (`Encoder::takes_regions`); no GPU tested refused, so
//! that path is \[untested\] on a real GPU.

use std::ops::RangeInclusive;

use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, EncoderBackend, FullChroma, NativeRuntime};
use bsp_model::units::FrameSize;

use super::nvenc_sys::{
    Guid, NV_ENC_AV1_PROFILE_MAIN_GUID, NV_ENC_BFRAME_REF_MODE_DISABLED, NV_ENC_BIT_DEPTH_8,
    NV_ENC_BIT_DEPTH_10, NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT, NV_ENC_CAPS_HEIGHT_MAX,
    NV_ENC_CAPS_HEIGHT_MIN, NV_ENC_CAPS_SUPPORT_10BIT_ENCODE, NV_ENC_CAPS_SUPPORT_YUV444_ENCODE,
    NV_ENC_CAPS_WIDTH_MAX, NV_ENC_CAPS_WIDTH_MIN, NV_ENC_CODEC_AV1_GUID, NV_ENC_CODEC_H264_GUID,
    NV_ENC_CODEC_HEVC_GUID, NV_ENC_H264_PROFILE_HIGH_GUID, NV_ENC_HEVC_PROFILE_FREXT_GUID,
    NV_ENC_HEVC_PROFILE_MAIN_GUID, NV_ENC_HEVC_PROFILE_MAIN10_GUID, NV_ENC_INITIALIZE_PARAMS_VER,
    NV_ENC_LEVEL_AUTOSELECT, NV_ENC_LOOKAHEAD_LEVEL_0, NV_ENC_PARAMS_RC_CBR, NV_ENC_PARAMS_RC_VBR,
    NV_ENC_PRESET_P4_GUID, NV_ENC_QP_MAP_DELTA, NV_ENC_QP_MAP_DISABLED,
    NV_ENC_RECONFIGURE_PARAMS_VER, NV_ENC_TUNING_INFO_HIGH_QUALITY,
    NV_ENC_VUI_COLOR_PRIMARIES_BT709, NV_ENC_VUI_COLOR_PRIMARIES_BT2020,
    NV_ENC_VUI_MATRIX_COEFFS_BT709, NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL,
    NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709, NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE2084,
    NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED, Zeroable,
};
use super::nvenc_sys_config::{
    AV1_CHROMA_FORMAT_IDC_MASK, AV1_CHROMA_FORMAT_IDC_SHIFT, AV1_DISABLE_SEQ_HDR,
    AV1_ENABLE_INTRA_REFRESH, AV1_ENABLE_LTR, AV1_OUTPUT_ANNEXB_FORMAT, AV1_REPEAT_SEQ_HDR,
    BSP_ENABLE_EXT_LOOKAHEAD, BSP_ENABLE_LOOKAHEAD, H264_DISABLE_SPSPPS,
    H264_ENABLE_FILLER_DATA_INSERTION, H264_ENABLE_INTRA_REFRESH, H264_ENABLE_LTR,
    H264_ENABLE_TEMPORAL_SVC, H264_HIERARCHICAL_B_FRAMES, H264_HIERARCHICAL_P_FRAMES,
    H264_OUTPUT_AUD, H264_OUTPUT_BUFFERING_PERIOD_SEI, H264_OUTPUT_PICTURE_TIMING_SEI,
    H264_REPEAT_SPSPPS, HEVC_CHROMA_FORMAT_IDC_MASK, HEVC_CHROMA_FORMAT_IDC_SHIFT,
    HEVC_DISABLE_SPSPPS, HEVC_ENABLE_ALPHA_LAYER_ENCODING, HEVC_ENABLE_FILLER_DATA_INSERTION,
    HEVC_ENABLE_INTRA_REFRESH, HEVC_ENABLE_LTR, HEVC_ENABLE_TEMPORAL_SVC, HEVC_OUTPUT_AUD,
    HEVC_OUTPUT_BUFFERING_PERIOD_SEI, HEVC_OUTPUT_PICTURE_TIMING_SEI, HEVC_REPEAT_SPSPPS,
    NvEncConfig, NvEncConfigAv1, NvEncConfigH264, NvEncConfigHevc, NvEncConfigVui,
    NvEncInitializeParams, NvEncPresetConfig, NvEncRcParams, NvEncReconfigureParams,
    RECONFIGURE_FORCE_IDR, RECONFIGURE_RESET_ENCODER,
};
use super::session::Session;
use crate::config::{EncoderConfig, InputFormat, RatePlan, StreamLevel};
use crate::error::EncodeError;

/// `chromaFormatIDC` for 4:2:0.
const CHROMA_FORMAT_420: u32 = 1;
/// `chromaFormatIDC` for 4:4:4.
const CHROMA_FORMAT_444: u32 = 3;

/// The `chromaFormatIDC` of an input format.
const fn chroma_format(format: InputFormat) -> u32 {
    if format.is_full_chroma() { CHROMA_FORMAT_444 } else { CHROMA_FORMAT_420 }
}
/// `colorRange` and `videoFullRangeFlag` 0: studio swing (limited range), what the NV12 and
/// P010 conversions write.
const COLOR_RANGE_LIMITED: u32 = 0;

/// What the session's GPU offers beyond the checked minimum.
#[derive(Clone, Copy, Debug)]
pub(super) struct Support {
    /// `NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT`: completion events instead of blocking locks.
    pub(super) async_encode: bool,
    /// `NV_ENC_CAPS_WIDTH_MAX` and `NV_ENC_CAPS_HEIGHT_MAX` for the config's codec.
    pub(super) max_size: FrameSize,
}

/// NVENC's GUID of a codec.
fn codec_guid(codec: VideoCodec) -> Guid {
    match codec {
        VideoCodec::Av1 => NV_ENC_CODEC_AV1_GUID,
        VideoCodec::Hevc => NV_ENC_CODEC_HEVC_GUID,
        VideoCodec::H264 => NV_ENC_CODEC_H264_GUID,
    }
}

/// The profile bsp-encode opens a codec with (module doc).
fn profile_guid(config: &EncoderConfig) -> Guid {
    match (config.codec, config.format) {
        (VideoCodec::Av1, _) => NV_ENC_AV1_PROFILE_MAIN_GUID,
        (VideoCodec::Hevc, InputFormat::Nv12) => NV_ENC_HEVC_PROFILE_MAIN_GUID,
        (VideoCodec::Hevc, InputFormat::P010) => NV_ENC_HEVC_PROFILE_MAIN10_GUID,
        (VideoCodec::Hevc, InputFormat::Ayuv) => NV_ENC_HEVC_PROFILE_FREXT_GUID,
        (VideoCodec::H264, _) => NV_ENC_H264_PROFILE_HIGH_GUID,
    }
}

/// One `NV_ENC_CAPS_*` value of `codec` as an unsigned number (a negative one reads 0).
fn cap(session: &Session, codec: VideoCodec, id: u32) -> Result<u32, EncodeError> {
    let value = session.caps(codec_guid(codec), id)?;
    Ok(u32::try_from(value).unwrap_or(0))
}

/// What one codec's entry in the GUID list and its 10-bit cap come to (module doc, Which
/// codecs): H.264 never counts as 10-bit.
pub(super) fn codec_support(codec: VideoCodec, listed: bool, ten_bit_cap: u32) -> CodecSupport {
    match (listed, codec, ten_bit_cap) {
        (false, _, _) => CodecSupport::No,
        (true, VideoCodec::H264, _) | (true, _, 0) => CodecSupport::EightBit,
        (true, _, _) => CodecSupport::TenBit,
    }
}

/// What a codec's support and its `NV_ENC_CAPS_SUPPORT_YUV444_ENCODE` come to for 4:4:4
/// (module doc, 4:4:4): the codec's own depths where the cap is set, nothing otherwise.
pub(super) fn full_chroma_support(codec: CodecSupport, yuv444_cap: u32) -> CodecSupport {
    if yuv444_cap == 0 { CodecSupport::No } else { codec }
}

/// The codecs the session's GPU encodes, and which of them in 4:4:4 (module doc, Which codecs
/// and 4:4:4).
pub(super) fn support(session: &Session) -> Result<EncodeSupport, EncodeError> {
    let guids = session.encode_guids()?;
    let of = |codec: VideoCodec| -> Result<(CodecSupport, CodecSupport), EncodeError> {
        let listed = guids.contains(&codec_guid(codec));
        if !listed {
            return Ok((CodecSupport::No, CodecSupport::No));
        }
        let ten_bit = cap(session, codec, NV_ENC_CAPS_SUPPORT_10BIT_ENCODE)?;
        let support = codec_support(codec, listed, ten_bit);
        let yuv444 = cap(session, codec, NV_ENC_CAPS_SUPPORT_YUV444_ENCODE)?;
        Ok((support, full_chroma_support(support, yuv444)))
    };
    let (av1, hevc, h264) = (of(VideoCodec::Av1)?, of(VideoCodec::Hevc)?, of(VideoCodec::H264)?);
    let support = EncodeSupport {
        av1: av1.0,
        hevc: hevc.0,
        h264: h264.0,
        full_chroma: FullChroma { av1: av1.1, hevc: hevc.1, h264: h264.1 },
        backend: EncoderBackend::Nvenc,
        native: NativeRuntime::Used,
        regions: false,
    };
    // Every codec NVENC offers opens with a QP delta map here (module doc, QP delta map); the
    // open without one is the session's own fallback, which the query cannot foresee.
    Ok(EncodeSupport { regions: support.offered().next().is_some(), ..support })
}

/// Fails with a typed error unless the session can encode `config` in its codec.
pub(super) fn check_support(
    session: &Session,
    config: &EncoderConfig,
) -> Result<Support, EncodeError> {
    let codec = config.codec;
    if !session.encode_guids()?.contains(&codec_guid(codec)) {
        return Err(EncodeError::CodecUnsupported(codec));
    }
    let cap = |id| cap(session, codec, id);
    let widths: RangeInclusive<u32> = cap(NV_ENC_CAPS_WIDTH_MIN)?..=cap(NV_ENC_CAPS_WIDTH_MAX)?;
    let heights: RangeInclusive<u32> = cap(NV_ENC_CAPS_HEIGHT_MIN)?..=cap(NV_ENC_CAPS_HEIGHT_MAX)?;
    if !widths.contains(&config.width) || !heights.contains(&config.height) {
        return Err(EncodeError::SizeUnsupported {
            codec,
            width: config.width,
            height: config.height,
            min_width: *widths.start(),
            min_height: *heights.start(),
            max_width: *widths.end(),
            max_height: *heights.end(),
        });
    }
    if config.format == InputFormat::P010
        && codec_support(codec, true, cap(NV_ENC_CAPS_SUPPORT_10BIT_ENCODE)?)
            != CodecSupport::TenBit
    {
        return Err(EncodeError::TenBitUnsupported(codec));
    }
    if config.format.is_full_chroma()
        && (codec != VideoCodec::Hevc || cap(NV_ENC_CAPS_SUPPORT_YUV444_ENCODE)? == 0)
    {
        return Err(EncodeError::FullChromaUnsupported(codec));
    }
    Ok(Support {
        async_encode: cap(NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT)? != 0,
        max_size: FrameSize::new(*widths.end(), *heights.end()),
    })
}

/// The driver's P4 high-quality config with bsp-encode's settings applied. `qp_map` opens the
/// session for a QP delta map with its frames (module doc, QP delta map).
pub(super) fn encode_config(
    session: &Session,
    config: &EncoderConfig,
    qp_map: bool,
) -> Result<Box<NvEncPresetConfig>, EncodeError> {
    let mut preset = session.preset_config(
        codec_guid(config.codec),
        NV_ENC_PRESET_P4_GUID,
        NV_ENC_TUNING_INFO_HIGH_QUALITY,
    )?;
    let nv = &mut preset.preset_cfg;
    nv.profile_guid = profile_guid(config);
    nv.gop_length = config.gop_length();
    // IPP...: no B-frames, so no reordering and no frame waits for a later one.
    nv.frame_interval_p = 1;
    apply_rate_control(&mut nv.rc_params, config.rate_plan());
    nv.rc_params.qp_map_mode = if qp_map { NV_ENC_QP_MAP_DELTA } else { NV_ENC_QP_MAP_DISABLED };
    match config.codec {
        VideoCodec::Av1 => apply_av1(nv.av1_mut(), config),
        VideoCodec::Hevc => apply_hevc(nv.hevc_mut(), config),
        VideoCodec::H264 => apply_h264(nv.h264_mut(), config),
    }
    if let Some(level) = config.level {
        keep_level(nv, config.codec, level);
    }
    Ok(preset)
}

/// Makes `level`, named by the config or read from the stream the session opened with, the
/// session's own (module doc, Level). H.264 has no tier.
pub(super) fn keep_level(nv: &mut NvEncConfig, codec: VideoCodec, level: StreamLevel) {
    let StreamLevel { level, tier } = level;
    match codec {
        VideoCodec::Av1 => {
            let av1 = nv.av1_mut();
            av1.level = level;
            av1.tier = tier;
        }
        VideoCodec::Hevc => {
            let hevc = nv.hevc_mut();
            hevc.level = level;
            hevc.tier = tier;
        }
        VideoCodec::H264 => nv.h264_mut().level = level,
    }
}

/// `nvEncInitializeEncoder` with `preset`'s config.
pub(super) fn initialize(
    session: &Session,
    config: &EncoderConfig,
    preset: &mut NvEncPresetConfig,
    support: Support,
) -> Result<(), EncodeError> {
    session.initialize(&mut initialize_params(config, preset, support))
}

/// `nvEncReconfigureEncoder` of the running session to `config`'s rate control (module doc, Rate
/// control in the session). `preset` is the config the session was opened with; it takes the new
/// rate control and stays the session's config. `reset` also resets the rate control's state,
/// which makes the next frame an IDR keyframe.
pub(super) fn reconfigure_rate(
    session: &Session,
    config: &EncoderConfig,
    preset: &mut NvEncPresetConfig,
    support: Support,
    reset: bool,
) -> Result<(), EncodeError> {
    apply_rate_control(&mut preset.preset_cfg.rc_params, config.rate_plan());
    let mut params = NvEncReconfigureParams::zeroed();
    params.version = NV_ENC_RECONFIGURE_PARAMS_VER;
    params.re_init_encode_params = initialize_params(config, preset, support);
    if reset {
        params.flags = RECONFIGURE_RESET_ENCODER | RECONFIGURE_FORCE_IDR;
    }
    session.reconfigure(&mut params)
}

/// The initialize parameters of `config`, pointing at `preset`'s config: what the session opens
/// with and what a reconfigure hands in again. `preset` must live until the call that takes them
/// returns.
fn initialize_params(
    config: &EncoderConfig,
    preset: &mut NvEncPresetConfig,
    support: Support,
) -> NvEncInitializeParams {
    let mut params = NvEncInitializeParams::zeroed();
    params.version = NV_ENC_INITIALIZE_PARAMS_VER;
    params.encode_guid = codec_guid(config.codec);
    params.preset_guid = NV_ENC_PRESET_P4_GUID;
    params.tuning_info = NV_ENC_TUNING_INFO_HIGH_QUALITY;
    params.encode_width = config.width;
    params.encode_height = config.height;
    params.dar_width = config.width;
    params.dar_height = config.height;
    params.frame_rate_num = config.frame_rate.num;
    params.frame_rate_den = config.frame_rate.den;
    params.enable_encode_async = u32::from(support.async_encode);
    // NVENC decides the picture types: IDR at each GOP start, P otherwise.
    params.enable_ptd = 1;
    params.encode_config = &raw mut preset.preset_cfg;
    params
}

fn apply_rate_control(rc: &mut NvEncRcParams, plan: RatePlan) {
    rc.flags &= !(BSP_ENABLE_LOOKAHEAD | BSP_ENABLE_EXT_LOOKAHEAD);
    rc.lookahead_depth = 0;
    rc.lookahead_level = NV_ENC_LOOKAHEAD_LEVEL_0;
    match plan {
        RatePlan::Cbr { bits_per_second } => {
            rc.rate_control_mode = NV_ENC_PARAMS_RC_CBR;
            rc.average_bit_rate = bits_per_second;
            rc.max_bit_rate = bits_per_second;
            // A session that ran constant quality before keeps no target of it.
            rc.target_quality = 0;
            rc.target_quality_lsb = 0;
        }
        RatePlan::ConstantQuality { target, max_bits_per_second } => {
            // VBR without a target bitrate is NVENC's constant-quality mode. Its maximum is
            // named: left at 0, the driver held HEVC at 32 Mbit/s and AV1 and H.264 at about
            // 120 whatever the level \[measured on an RTX 5090, driver 32.0.16.2101\].
            rc.rate_control_mode = NV_ENC_PARAMS_RC_VBR;
            rc.average_bit_rate = 0;
            rc.max_bit_rate = max_bits_per_second;
            rc.target_quality = target;
            rc.target_quality_lsb = 0;
        }
    }
}

/// The bit depth and the colour description of an input format: the bit depth, then the colour
/// primaries, the transfer characteristics and the matrix coefficients (the same code points
/// in AV1's sequence header and in the VUI of HEVC and H.264).
fn colour(format: InputFormat) -> (u32, u32, u32, u32) {
    match format {
        InputFormat::Nv12 | InputFormat::Ayuv => (
            NV_ENC_BIT_DEPTH_8,
            NV_ENC_VUI_COLOR_PRIMARIES_BT709,
            NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709,
            NV_ENC_VUI_MATRIX_COEFFS_BT709,
        ),
        InputFormat::P010 => (
            NV_ENC_BIT_DEPTH_10,
            NV_ENC_VUI_COLOR_PRIMARIES_BT2020,
            NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE2084,
            NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL,
        ),
    }
}

fn apply_av1(av1: &mut NvEncConfigAv1, config: &EncoderConfig) {
    av1.idr_period = config.gop_length();
    let cleared = AV1_OUTPUT_ANNEXB_FORMAT
        | AV1_DISABLE_SEQ_HDR
        | AV1_ENABLE_INTRA_REFRESH
        | AV1_ENABLE_LTR
        | AV1_CHROMA_FORMAT_IDC_MASK;
    av1.flags = (av1.flags & !cleared)
        | AV1_REPEAT_SEQ_HDR
        | (CHROMA_FORMAT_420 << AV1_CHROMA_FORMAT_IDC_SHIFT);
    av1.use_b_frames_as_ref = NV_ENC_BFRAME_REF_MODE_DISABLED;
    let (bit_depth, primaries, transfer, matrix) = colour(config.format);
    av1.input_bit_depth = bit_depth;
    av1.output_bit_depth = bit_depth;
    av1.color_primaries = primaries;
    av1.transfer_characteristics = transfer;
    av1.matrix_coefficients = matrix;
    av1.color_range = COLOR_RANGE_LIMITED;
}

fn apply_hevc(hevc: &mut NvEncConfigHevc, config: &EncoderConfig) {
    hevc.level = NV_ENC_LEVEL_AUTOSELECT;
    hevc.idr_period = config.gop_length();
    let cleared = HEVC_OUTPUT_BUFFERING_PERIOD_SEI
        | HEVC_OUTPUT_PICTURE_TIMING_SEI
        | HEVC_OUTPUT_AUD
        | HEVC_ENABLE_LTR
        | HEVC_DISABLE_SPSPPS
        | HEVC_ENABLE_INTRA_REFRESH
        | HEVC_ENABLE_FILLER_DATA_INSERTION
        | HEVC_ENABLE_ALPHA_LAYER_ENCODING
        | HEVC_ENABLE_TEMPORAL_SVC
        | HEVC_CHROMA_FORMAT_IDC_MASK;
    hevc.flags = (hevc.flags & !cleared)
        | HEVC_REPEAT_SPSPPS
        | (chroma_format(config.format) << HEVC_CHROMA_FORMAT_IDC_SHIFT);
    // One slice per picture: `sliceMode` 0 with no CTU count.
    hevc.slice_mode = 0;
    hevc.slice_mode_data = 0;
    hevc.use_b_frames_as_ref = NV_ENC_BFRAME_REF_MODE_DISABLED;
    let (bit_depth, primaries, transfer, matrix) = colour(config.format);
    hevc.input_bit_depth = bit_depth;
    hevc.output_bit_depth = bit_depth;
    apply_vui(&mut hevc.vui, primaries, transfer, matrix);
}

fn apply_h264(h264: &mut NvEncConfigH264, config: &EncoderConfig) {
    h264.level = NV_ENC_LEVEL_AUTOSELECT;
    h264.idr_period = config.gop_length();
    let cleared = H264_ENABLE_TEMPORAL_SVC
        | H264_HIERARCHICAL_P_FRAMES
        | H264_HIERARCHICAL_B_FRAMES
        | H264_OUTPUT_BUFFERING_PERIOD_SEI
        | H264_OUTPUT_PICTURE_TIMING_SEI
        | H264_OUTPUT_AUD
        | H264_DISABLE_SPSPPS
        | H264_ENABLE_INTRA_REFRESH
        | H264_ENABLE_LTR
        | H264_ENABLE_FILLER_DATA_INSERTION;
    h264.flags = (h264.flags & !cleared) | H264_REPEAT_SPSPPS;
    // One slice per picture: `sliceMode` 0 with no macroblock count.
    h264.slice_mode = 0;
    h264.slice_mode_data = 0;
    h264.chroma_format_idc = CHROMA_FORMAT_420;
    h264.use_b_frames_as_ref = NV_ENC_BFRAME_REF_MODE_DISABLED;
    // 8-bit only (module doc); `check_support` refused P010 before.
    let (_, primaries, transfer, matrix) = colour(InputFormat::Nv12);
    h264.input_bit_depth = NV_ENC_BIT_DEPTH_8;
    h264.output_bit_depth = NV_ENC_BIT_DEPTH_8;
    apply_vui(&mut h264.vui, primaries, transfer, matrix);
}

/// The video signal description of HEVC's and H.264's parameter sets: limited range and the
/// colour description, so a player needs no guess.
fn apply_vui(vui: &mut NvEncConfigVui, primaries: u32, transfer: u32, matrix: u32) {
    vui.video_signal_type_present_flag = 1;
    vui.video_format = NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
    vui.video_full_range_flag = COLOR_RANGE_LIMITED;
    vui.colour_description_present_flag = 1;
    vui.colour_primaries = primaries;
    vui.transfer_characteristics = transfer;
    vui.colour_matrix = matrix;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guid_list_and_the_ten_bit_cap_map_to_a_codecs_support() {
        use CodecSupport::{EightBit, No, TenBit};
        use VideoCodec::{Av1, H264, Hevc};
        let cases = [
            (Av1, false, 1, No),
            (Av1, true, 0, EightBit),
            (Av1, true, 1, TenBit),
            (Hevc, true, 1, TenBit),
            (Hevc, true, 0, EightBit),
            (Hevc, false, 0, No),
            // H.264 stays 8-bit whatever the GPU reports (module doc).
            (H264, true, 1, EightBit),
            (H264, true, 0, EightBit),
            (H264, false, 1, No),
        ];
        for (codec, listed, cap, expected) in cases {
            assert_eq!(codec_support(codec, listed, cap), expected, "{codec:?} {listed} {cap}");
        }
    }

    #[test]
    fn each_codec_opens_with_its_own_guid_and_profile() {
        let guids = [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264].map(codec_guid);
        assert_eq!(guids, [NV_ENC_CODEC_AV1_GUID, NV_ENC_CODEC_HEVC_GUID, NV_ENC_CODEC_H264_GUID]);
        let config = |codec, format| EncoderConfig {
            codec,
            width: 1920,
            height: 1080,
            frame_rate: bsp_model::units::FrameRate::fps(60),
            rate_control: bsp_model::settings::RateControl::Quality(30),
            format,
            queue_depth: 2,
            regions: bsp_model::settings::SharpRegions::NONE,
            level: None,
            backend: bsp_model::control::EncoderBackend::Nvenc,
        };
        let profile = |codec, format| profile_guid(&config(codec, format));
        assert_eq!(profile(VideoCodec::Hevc, InputFormat::Nv12), NV_ENC_HEVC_PROFILE_MAIN_GUID);
        assert_eq!(profile(VideoCodec::Hevc, InputFormat::P010), NV_ENC_HEVC_PROFILE_MAIN10_GUID);
        assert_eq!(profile(VideoCodec::H264, InputFormat::Nv12), NV_ENC_H264_PROFILE_HIGH_GUID);
        assert_eq!(profile(VideoCodec::Av1, InputFormat::P010), NV_ENC_AV1_PROFILE_MAIN_GUID);
    }

    #[test]
    fn the_kept_level_lands_in_the_codecs_own_config() {
        let mut preset = NvEncPresetConfig::zeroed();
        keep_level(&mut preset.preset_cfg, VideoCodec::Hevc, StreamLevel { level: 153, tier: 1 });
        let hevc = *preset.preset_cfg.hevc_mut();
        assert_eq!((hevc.level, hevc.tier), (153, 1));
        let mut preset = NvEncPresetConfig::zeroed();
        keep_level(&mut preset.preset_cfg, VideoCodec::H264, StreamLevel { level: 51, tier: 0 });
        assert_eq!(preset.preset_cfg.h264_mut().level, 51);
        let mut preset = NvEncPresetConfig::zeroed();
        keep_level(&mut preset.preset_cfg, VideoCodec::Av1, StreamLevel { level: 13, tier: 1 });
        let av1 = *preset.preset_cfg.av1_mut();
        assert_eq!((av1.level, av1.tier), (13, 1));
    }

    #[test]
    fn hevc_and_h264_repeat_their_parameter_sets_and_write_no_timing_sei() {
        let config = EncoderConfig {
            codec: VideoCodec::Hevc,
            width: 1920,
            height: 1080,
            frame_rate: bsp_model::units::FrameRate::fps(60),
            rate_control: bsp_model::settings::RateControl::Quality(30),
            format: InputFormat::P010,
            queue_depth: 2,
            regions: bsp_model::settings::SharpRegions::NONE,
            level: None,
            backend: bsp_model::control::EncoderBackend::Nvenc,
        };
        let mut preset = NvEncPresetConfig::zeroed();
        let hevc = preset.preset_cfg.hevc_mut();
        hevc.flags = u32::MAX;
        apply_hevc(hevc, &config);
        assert_ne!(hevc.flags & HEVC_REPEAT_SPSPPS, 0);
        let off = HEVC_OUTPUT_AUD
            | HEVC_OUTPUT_BUFFERING_PERIOD_SEI
            | HEVC_OUTPUT_PICTURE_TIMING_SEI
            | HEVC_DISABLE_SPSPPS
            | HEVC_ENABLE_FILLER_DATA_INSERTION;
        assert_eq!(hevc.flags & off, 0);
        assert_eq!((hevc.flags & HEVC_CHROMA_FORMAT_IDC_MASK) >> HEVC_CHROMA_FORMAT_IDC_SHIFT, 1);
        assert_eq!((hevc.idr_period, hevc.input_bit_depth, hevc.output_bit_depth), (60, 10, 10));
        assert_eq!(
            (hevc.vui.colour_primaries, hevc.vui.transfer_characteristics, hevc.vui.colour_matrix),
            (9, 16, 9)
        );
        let mut preset = NvEncPresetConfig::zeroed();
        let h264 = preset.preset_cfg.h264_mut();
        h264.flags = u32::MAX;
        apply_h264(h264, &EncoderConfig { codec: VideoCodec::H264, ..config });
        assert_ne!(h264.flags & H264_REPEAT_SPSPPS, 0);
        let off = H264_OUTPUT_AUD
            | H264_OUTPUT_BUFFERING_PERIOD_SEI
            | H264_OUTPUT_PICTURE_TIMING_SEI
            | H264_DISABLE_SPSPPS
            | H264_ENABLE_FILLER_DATA_INSERTION;
        assert_eq!(h264.flags & off, 0);
        assert_eq!((h264.idr_period, h264.chroma_format_idc, h264.output_bit_depth), (60, 1, 8));
        assert_eq!(
            (h264.vui.video_signal_type_present_flag, h264.vui.colour_primaries),
            (1, NV_ENC_VUI_COLOR_PRIMARIES_BT709)
        );
    }
}
