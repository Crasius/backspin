//! AMF's encoder components, their property names and the enum values bsp-encode sets, from the
//! vendored `components/VideoEncoderVCE.h` (H.264), `VideoEncoderHEVC.h`, `VideoEncoderAV1.h`
//! and `ColorSpace.h`. Every name and value keeps its C macro's name, so the layout test checks
//! each one against the fixture; [`Codec`] gathers them per codec for the setup (`bsp-encode`'s).
//!
//! - **Static** properties (usage, profile, level, rate control method, GOP, header insertion,
//!   colour, query timeout) "must be defined before the `Init()` function is called"; **dynamic**
//!   ones (bitrates, VBV size, quantisers) are applied "before the next `Submit()` call";
//!   **per-submission** ones (AUD, forced picture type, header insertion, region map) are set on
//!   the input surface \[docs: `amf/doc/AMF_Video_Encode_API.md` and its HEVC and AV1 siblings\].
//! - **Capabilities** are read from the component's `AMFCaps`; a codec may lack one (AV1 has no
//!   region and no query-timeout capability), and a runtime may lack one a header names
//!   (`HevcMaxTier` on runtime 1.4.37): either counts as "no".

use bsp_model::clip::VideoCodec;
use windows::core::{PCWSTR, w};

// H.264 (`VideoEncoderVCE.h`).
pub const AMF_VIDEO_ENCODER_VCE_AVC: PCWSTR = w!("AMFVideoEncoderVCE_AVC");
pub const AMF_VIDEO_ENCODER_USAGE: PCWSTR = w!("Usage");
pub const AMF_VIDEO_ENCODER_PROFILE: PCWSTR = w!("Profile");
pub const AMF_VIDEO_ENCODER_PROFILE_LEVEL: PCWSTR = w!("ProfileLevel");
pub const AMF_VIDEO_ENCODER_QUALITY_PRESET: PCWSTR = w!("QualityPreset");
pub const AMF_VIDEO_ENCODER_PRE_ANALYSIS_ENABLE: PCWSTR = w!("EnablePreAnalysis");
pub const AMF_VIDEO_ENCODER_FRAMESIZE: PCWSTR = w!("FrameSize");
pub const AMF_VIDEO_ENCODER_FRAMERATE: PCWSTR = w!("FrameRate");
pub const AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD: PCWSTR = w!("RateControlMethod");
pub const AMF_VIDEO_ENCODER_TARGET_BITRATE: PCWSTR = w!("TargetBitrate");
pub const AMF_VIDEO_ENCODER_PEAK_BITRATE: PCWSTR = w!("PeakBitrate");
pub const AMF_VIDEO_ENCODER_VBV_BUFFER_SIZE: PCWSTR = w!("VBVBufferSize");
pub const AMF_VIDEO_ENCODER_ENFORCE_HRD: PCWSTR = w!("EnforceHRD");
pub const AMF_VIDEO_ENCODER_FILLER_DATA_ENABLE: PCWSTR = w!("FillerDataEnable");
pub const AMF_VIDEO_ENCODER_QP_I: PCWSTR = w!("QPI");
pub const AMF_VIDEO_ENCODER_QP_P: PCWSTR = w!("QPP");
pub const AMF_VIDEO_ENCODER_B_PIC_PATTERN: PCWSTR = w!("BPicturesPattern");
pub const AMF_VIDEO_ENCODER_IDR_PERIOD: PCWSTR = w!("IDRPeriod");
pub const AMF_VIDEO_ENCODER_HEADER_INSERTION_SPACING: PCWSTR = w!("HeaderInsertionSpacing");
pub const AMF_VIDEO_ENCODER_QUERY_TIMEOUT: PCWSTR = w!("QueryTimeout");
pub const AMF_VIDEO_ENCODER_EXTRADATA: PCWSTR = w!("ExtraData");
pub const AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE: PCWSTR = w!("OutputDataType");
pub const AMF_VIDEO_ENCODER_INSERT_AUD: PCWSTR = w!("InsertAUD");
pub const AMF_VIDEO_ENCODER_FORCE_PICTURE_TYPE: PCWSTR = w!("ForcePictureType");
pub const AMF_VIDEO_ENCODER_INSERT_SPS: PCWSTR = w!("InsertSPS");
pub const AMF_VIDEO_ENCODER_INSERT_PPS: PCWSTR = w!("InsertPPS");
pub const AMF_VIDEO_ENCODER_ROI_DATA: PCWSTR = w!("ROIData");
pub const AMF_VIDEO_ENCODER_OUTPUT_COLOR_PROFILE: PCWSTR = w!("OutColorProfile");
pub const AMF_VIDEO_ENCODER_OUTPUT_TRANSFER_CHARACTERISTIC: PCWSTR = w!("OutColorTransferChar");
pub const AMF_VIDEO_ENCODER_OUTPUT_COLOR_PRIMARIES: PCWSTR = w!("OutColorPrimaries");
pub const AMF_VIDEO_ENCODER_INPUT_COLOR_PROFILE: PCWSTR = w!("InColorProfile");
pub const AMF_VIDEO_ENCODER_INPUT_TRANSFER_CHARACTERISTIC: PCWSTR = w!("InColorTransferChar");
pub const AMF_VIDEO_ENCODER_INPUT_COLOR_PRIMARIES: PCWSTR = w!("InColorPrimaries");
pub const AMF_VIDEO_ENCODER_CAP_ROI: PCWSTR = w!("ROIMap");
pub const AMF_VIDEO_ENCODER_CAP_QUERY_TIMEOUT_SUPPORT: PCWSTR = w!("QueryTimeoutSupport");

pub const AMF_VIDEO_ENCODER_USAGE_TRANSCODING: i64 = 0;
pub const AMF_VIDEO_ENCODER_PROFILE_HIGH: i64 = 100;
pub const AMF_VIDEO_ENCODER_QUALITY_PRESET_BALANCED: i64 = 0;
pub const AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CBR: i64 = 1;
pub const AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CONSTANT_QP: i64 = 0;
pub const AMF_VIDEO_ENCODER_PICTURE_TYPE_IDR: i64 = 2;
pub const AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE_IDR: i64 = 0;

// HEVC (`VideoEncoderHEVC.h`).
pub const AMF_VIDEO_ENCODER_HEVC: PCWSTR = w!("AMFVideoEncoderHW_HEVC");
pub const AMF_VIDEO_ENCODER_HEVC_USAGE: PCWSTR = w!("HevcUsage");
pub const AMF_VIDEO_ENCODER_HEVC_PROFILE: PCWSTR = w!("HevcProfile");
pub const AMF_VIDEO_ENCODER_HEVC_PROFILE_LEVEL: PCWSTR = w!("HevcProfileLevel");
pub const AMF_VIDEO_ENCODER_HEVC_TIER: PCWSTR = w!("HevcTier");
pub const AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET: PCWSTR = w!("HevcQualityPreset");
pub const AMF_VIDEO_ENCODER_HEVC_PRE_ANALYSIS_ENABLE: PCWSTR = w!("HevcEnablePreAnalysis");
pub const AMF_VIDEO_ENCODER_HEVC_COLOR_BIT_DEPTH: PCWSTR = w!("HevcColorBitDepth");
pub const AMF_VIDEO_ENCODER_HEVC_FRAMESIZE: PCWSTR = w!("HevcFrameSize");
pub const AMF_VIDEO_ENCODER_HEVC_FRAMERATE: PCWSTR = w!("HevcFrameRate");
pub const AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD: PCWSTR = w!("HevcRateControlMethod");
pub const AMF_VIDEO_ENCODER_HEVC_TARGET_BITRATE: PCWSTR = w!("HevcTargetBitrate");
pub const AMF_VIDEO_ENCODER_HEVC_PEAK_BITRATE: PCWSTR = w!("HevcPeakBitrate");
pub const AMF_VIDEO_ENCODER_HEVC_VBV_BUFFER_SIZE: PCWSTR = w!("HevcVBVBufferSize");
pub const AMF_VIDEO_ENCODER_HEVC_ENFORCE_HRD: PCWSTR = w!("HevcEnforceHRD");
pub const AMF_VIDEO_ENCODER_HEVC_FILLER_DATA_ENABLE: PCWSTR = w!("HevcFillerDataEnable");
pub const AMF_VIDEO_ENCODER_HEVC_QP_I: PCWSTR = w!("HevcQP_I");
pub const AMF_VIDEO_ENCODER_HEVC_QP_P: PCWSTR = w!("HevcQP_P");
pub const AMF_VIDEO_ENCODER_HEVC_GOP_SIZE: PCWSTR = w!("HevcGOPSize");
pub const AMF_VIDEO_ENCODER_HEVC_NUM_GOPS_PER_IDR: PCWSTR = w!("HevcGOPSPerIDR");
pub const AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE: PCWSTR = w!("HevcHeaderInsertionMode");
pub const AMF_VIDEO_ENCODER_HEVC_QUERY_TIMEOUT: PCWSTR = w!("HevcQueryTimeout");
pub const AMF_VIDEO_ENCODER_HEVC_EXTRADATA: PCWSTR = w!("HevcExtraData");
pub const AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE: PCWSTR = w!("HevcOutputDataType");
pub const AMF_VIDEO_ENCODER_HEVC_INSERT_AUD: PCWSTR = w!("HevcInsertAUD");
pub const AMF_VIDEO_ENCODER_HEVC_FORCE_PICTURE_TYPE: PCWSTR = w!("HevcForcePictureType");
pub const AMF_VIDEO_ENCODER_HEVC_INSERT_HEADER: PCWSTR = w!("HevcInsertHeader");
pub const AMF_VIDEO_ENCODER_HEVC_ROI_DATA: PCWSTR = w!("HevcROIData");
pub const AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PROFILE: PCWSTR = w!("HevcOutColorProfile");
pub const AMF_VIDEO_ENCODER_HEVC_OUTPUT_TRANSFER_CHARACTERISTIC: PCWSTR =
    w!("HevcOutColorTransferChar");
pub const AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PRIMARIES: PCWSTR = w!("HevcOutColorPrimaries");
pub const AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PROFILE: PCWSTR = w!("HevcInColorProfile");
pub const AMF_VIDEO_ENCODER_HEVC_INPUT_TRANSFER_CHARACTERISTIC: PCWSTR =
    w!("HevcInColorTransferChar");
pub const AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PRIMARIES: PCWSTR = w!("HevcInColorPrimaries");
pub const AMF_VIDEO_ENCODER_HEVC_CAP_ROI: PCWSTR = w!("HevcROIMap");
pub const AMF_VIDEO_ENCODER_HEVC_CAP_QUERY_TIMEOUT_SUPPORT: PCWSTR = w!("HevcQueryTimeoutSupport");

pub const AMF_VIDEO_ENCODER_HEVC_USAGE_TRANSCODING: i64 = 0;
pub const AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN: i64 = 1;
pub const AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN_10: i64 = 2;
pub const AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_BALANCED: i64 = 5;
pub const AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CBR: i64 = 3;
pub const AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CONSTANT_QP: i64 = 0;
pub const AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE_IDR_ALIGNED: i64 = 2;
pub const AMF_VIDEO_ENCODER_HEVC_PICTURE_TYPE_IDR: i64 = 2;
pub const AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE_IDR: i64 = 0;

// AV1 (`VideoEncoderAV1.h`).
pub const AMF_VIDEO_ENCODER_AV1: PCWSTR = w!("AMFVideoEncoderHW_AV1");
pub const AMF_VIDEO_ENCODER_AV1_USAGE: PCWSTR = w!("Av1Usage");
pub const AMF_VIDEO_ENCODER_AV1_PROFILE: PCWSTR = w!("Av1Profile");
pub const AMF_VIDEO_ENCODER_AV1_LEVEL: PCWSTR = w!("Av1Level");
pub const AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET: PCWSTR = w!("Av1QualityPreset");
pub const AMF_VIDEO_ENCODER_AV1_PRE_ANALYSIS_ENABLE: PCWSTR = w!("Av1EnablePreAnalysis");
pub const AMF_VIDEO_ENCODER_AV1_COLOR_BIT_DEPTH: PCWSTR = w!("Av1ColorBitDepth");
pub const AMF_VIDEO_ENCODER_AV1_FRAMESIZE: PCWSTR = w!("Av1FrameSize");
pub const AMF_VIDEO_ENCODER_AV1_FRAMERATE: PCWSTR = w!("Av1FrameRate");
pub const AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD: PCWSTR = w!("Av1RateControlMethod");
pub const AMF_VIDEO_ENCODER_AV1_TARGET_BITRATE: PCWSTR = w!("Av1TargetBitrate");
pub const AMF_VIDEO_ENCODER_AV1_PEAK_BITRATE: PCWSTR = w!("Av1PeakBitrate");
pub const AMF_VIDEO_ENCODER_AV1_VBV_BUFFER_SIZE: PCWSTR = w!("Av1VBVBufferSize");
pub const AMF_VIDEO_ENCODER_AV1_ENFORCE_HRD: PCWSTR = w!("Av1EnforceHRD");
pub const AMF_VIDEO_ENCODER_AV1_FILLER_DATA: PCWSTR = w!("Av1FillerData");
pub const AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTRA: PCWSTR = w!("Av1QIndex_Intra");
pub const AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTER: PCWSTR = w!("Av1QIndex_Inter");
pub const AMF_VIDEO_ENCODER_AV1_B_PIC_PATTERN: PCWSTR = w!("Av1BPicturesPattern");
pub const AMF_VIDEO_ENCODER_AV1_GOP_SIZE: PCWSTR = w!("Av1GOPSize");
pub const AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE: PCWSTR = w!("Av1HeaderInsertionMode");
pub const AMF_VIDEO_ENCODER_AV1_QUERY_TIMEOUT: PCWSTR = w!("Av1QueryTimeout");
pub const AMF_VIDEO_ENCODER_AV1_EXTRA_DATA: PCWSTR = w!("Av1ExtraData");
pub const AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE: PCWSTR = w!("Av1OutputFrameType");
pub const AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE: PCWSTR = w!("Av1ForceFrameType");
pub const AMF_VIDEO_ENCODER_AV1_FORCE_INSERT_SEQUENCE_HEADER: PCWSTR =
    w!("Av1ForceInsertSequenceHeader");
pub const AMF_VIDEO_ENCODER_AV1_ROI_DATA: PCWSTR = w!("Av1ROIData");
pub const AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PROFILE: PCWSTR = w!("Av1OutputColorProfile");
pub const AMF_VIDEO_ENCODER_AV1_OUTPUT_TRANSFER_CHARACTERISTIC: PCWSTR =
    w!("Av1OutputColorTransferChar");
pub const AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PRIMARIES: PCWSTR = w!("Av1OutputColorPrimaries");
pub const AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PROFILE: PCWSTR = w!("Av1InputColorProfile");
pub const AMF_VIDEO_ENCODER_AV1_INPUT_TRANSFER_CHARACTERISTIC: PCWSTR =
    w!("Av1InputColorTransferChar");
pub const AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PRIMARIES: PCWSTR = w!("Av1InputColorPrimaries");
pub const AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE: PCWSTR = w!("Av1AlignmentMode");
pub const AMF_VIDEO_ENCODER_AV1_CAP_WIDTH_ALIGNMENT_FACTOR: PCWSTR = w!("Av1WidthAlignmentFactor");
pub const AMF_VIDEO_ENCODER_AV1_CAP_HEIGHT_ALIGNMENT_FACTOR: PCWSTR =
    w!("Av1HeightAlignmentFactor");

pub const AMF_VIDEO_ENCODER_AV1_USAGE_TRANSCODING: i64 = 0;
pub const AMF_VIDEO_ENCODER_AV1_PROFILE_MAIN: i64 = 1;
pub const AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_BALANCED: i64 = 70;
pub const AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CBR: i64 = 3;
pub const AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CONSTANT_QP: i64 = 0;
pub const AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE_KEY_FRAME_ALIGNED: i64 = 2;
pub const AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE_NO_RESTRICTIONS: i64 = 3;
pub const AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE_KEY: i64 = 1;
pub const AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE_KEY: i64 = 0;

// Colour (`ColorSpace.h`): the same code points as the VUI and AV1's colour config.
pub const AMF_VIDEO_CONVERTER_COLOR_PROFILE_709: i64 = 1;
pub const AMF_VIDEO_CONVERTER_COLOR_PROFILE_2020: i64 = 2;
pub const AMF_COLOR_PRIMARIES_BT709: i64 = 1;
pub const AMF_COLOR_PRIMARIES_BT2020: i64 = 9;
pub const AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709: i64 = 1;
pub const AMF_COLOR_TRANSFER_CHARACTERISTIC_SMPTE2084: i64 = 16;
pub const AMF_COLOR_BIT_DEPTH_8: i64 = 8;
pub const AMF_COLOR_BIT_DEPTH_10: i64 = 10;

/// One codec's component and the names and values its setup uses (module doc).
#[derive(Clone, Copy)]
pub struct Codec {
    pub component: PCWSTR,
    pub usage: (PCWSTR, i64),
    pub profile: PCWSTR,
    /// H.264's `level_idc`, HEVC's `general_level_idc`, AV1's `seq_level_idx`.
    pub level: PCWSTR,
    /// HEVC only: AV1 has no tier property, H.264 no tier.
    pub tier: Option<PCWSTR>,
    pub quality_preset: (PCWSTR, i64),
    pub pre_analysis: PCWSTR,
    /// HEVC and AV1; H.264 records 8-bit only.
    pub bit_depth: Option<PCWSTR>,
    pub frame_size: PCWSTR,
    pub frame_rate: PCWSTR,
    pub rate_control: PCWSTR,
    pub cbr: i64,
    pub constant_qp: i64,
    pub target_bitrate: PCWSTR,
    pub peak_bitrate: PCWSTR,
    pub vbv_buffer_size: PCWSTR,
    pub enforce_hrd: PCWSTR,
    pub filler_data: PCWSTR,
    /// The quantiser of intra and of inter frames: QP for H.264 and HEVC, AV1's quantiser index.
    pub quantisers: [PCWSTR; 2],
    pub b_pictures: Option<PCWSTR>,
    /// H.264's IDR period, the GOP size of HEVC and AV1.
    pub gop: PCWSTR,
    pub gops_per_idr: Option<PCWSTR>,
    /// H.264's header insertion spacing, in frames.
    pub header_spacing: Option<PCWSTR>,
    /// The header insertion mode of HEVC and AV1, and the value that aligns it to key frames.
    pub header_mode: Option<(PCWSTR, i64)>,
    pub query_timeout: PCWSTR,
    pub extradata: PCWSTR,
    /// The packet's picture or frame type, and the value of a key frame.
    pub output_type: (PCWSTR, i64),
    pub insert_aud: Option<PCWSTR>,
    /// The forced picture or frame type, and the value of a key frame.
    pub force_type: (PCWSTR, i64),
    /// The flags that put the headers on a forced key frame.
    pub insert_headers: &'static [PCWSTR],
    pub roi: PCWSTR,
    /// Output colour profile, transfer characteristic and primaries.
    pub output_colour: [PCWSTR; 3],
    /// Input colour profile, transfer characteristic and primaries.
    pub input_colour: [PCWSTR; 3],
    pub cap_roi: Option<PCWSTR>,
    pub cap_query_timeout: Option<PCWSTR>,
    /// AV1's alignment mode, and the value that takes every size.
    pub alignment_mode: Option<(PCWSTR, i64)>,
    /// AV1's width and height alignment factors.
    pub cap_alignment: Option<[PCWSTR; 2]>,
}

pub const H264: Codec = Codec {
    component: AMF_VIDEO_ENCODER_VCE_AVC,
    usage: (AMF_VIDEO_ENCODER_USAGE, AMF_VIDEO_ENCODER_USAGE_TRANSCODING),
    profile: AMF_VIDEO_ENCODER_PROFILE,
    level: AMF_VIDEO_ENCODER_PROFILE_LEVEL,
    tier: None,
    quality_preset: (AMF_VIDEO_ENCODER_QUALITY_PRESET, AMF_VIDEO_ENCODER_QUALITY_PRESET_BALANCED),
    pre_analysis: AMF_VIDEO_ENCODER_PRE_ANALYSIS_ENABLE,
    bit_depth: None,
    frame_size: AMF_VIDEO_ENCODER_FRAMESIZE,
    frame_rate: AMF_VIDEO_ENCODER_FRAMERATE,
    rate_control: AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD,
    cbr: AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CBR,
    constant_qp: AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CONSTANT_QP,
    target_bitrate: AMF_VIDEO_ENCODER_TARGET_BITRATE,
    peak_bitrate: AMF_VIDEO_ENCODER_PEAK_BITRATE,
    vbv_buffer_size: AMF_VIDEO_ENCODER_VBV_BUFFER_SIZE,
    enforce_hrd: AMF_VIDEO_ENCODER_ENFORCE_HRD,
    filler_data: AMF_VIDEO_ENCODER_FILLER_DATA_ENABLE,
    quantisers: [AMF_VIDEO_ENCODER_QP_I, AMF_VIDEO_ENCODER_QP_P],
    b_pictures: Some(AMF_VIDEO_ENCODER_B_PIC_PATTERN),
    gop: AMF_VIDEO_ENCODER_IDR_PERIOD,
    gops_per_idr: None,
    header_spacing: Some(AMF_VIDEO_ENCODER_HEADER_INSERTION_SPACING),
    header_mode: None,
    query_timeout: AMF_VIDEO_ENCODER_QUERY_TIMEOUT,
    extradata: AMF_VIDEO_ENCODER_EXTRADATA,
    output_type: (AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE, AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE_IDR),
    insert_aud: Some(AMF_VIDEO_ENCODER_INSERT_AUD),
    force_type: (AMF_VIDEO_ENCODER_FORCE_PICTURE_TYPE, AMF_VIDEO_ENCODER_PICTURE_TYPE_IDR),
    insert_headers: &[AMF_VIDEO_ENCODER_INSERT_SPS, AMF_VIDEO_ENCODER_INSERT_PPS],
    roi: AMF_VIDEO_ENCODER_ROI_DATA,
    output_colour: [
        AMF_VIDEO_ENCODER_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_OUTPUT_COLOR_PRIMARIES,
    ],
    input_colour: [
        AMF_VIDEO_ENCODER_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_INPUT_COLOR_PRIMARIES,
    ],
    cap_roi: Some(AMF_VIDEO_ENCODER_CAP_ROI),
    cap_query_timeout: Some(AMF_VIDEO_ENCODER_CAP_QUERY_TIMEOUT_SUPPORT),
    alignment_mode: None,
    cap_alignment: None,
};

pub const HEVC: Codec = Codec {
    component: AMF_VIDEO_ENCODER_HEVC,
    usage: (AMF_VIDEO_ENCODER_HEVC_USAGE, AMF_VIDEO_ENCODER_HEVC_USAGE_TRANSCODING),
    profile: AMF_VIDEO_ENCODER_HEVC_PROFILE,
    level: AMF_VIDEO_ENCODER_HEVC_PROFILE_LEVEL,
    tier: Some(AMF_VIDEO_ENCODER_HEVC_TIER),
    quality_preset: (
        AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET,
        AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_BALANCED,
    ),
    pre_analysis: AMF_VIDEO_ENCODER_HEVC_PRE_ANALYSIS_ENABLE,
    bit_depth: Some(AMF_VIDEO_ENCODER_HEVC_COLOR_BIT_DEPTH),
    frame_size: AMF_VIDEO_ENCODER_HEVC_FRAMESIZE,
    frame_rate: AMF_VIDEO_ENCODER_HEVC_FRAMERATE,
    rate_control: AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD,
    cbr: AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CBR,
    constant_qp: AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CONSTANT_QP,
    target_bitrate: AMF_VIDEO_ENCODER_HEVC_TARGET_BITRATE,
    peak_bitrate: AMF_VIDEO_ENCODER_HEVC_PEAK_BITRATE,
    vbv_buffer_size: AMF_VIDEO_ENCODER_HEVC_VBV_BUFFER_SIZE,
    enforce_hrd: AMF_VIDEO_ENCODER_HEVC_ENFORCE_HRD,
    filler_data: AMF_VIDEO_ENCODER_HEVC_FILLER_DATA_ENABLE,
    quantisers: [AMF_VIDEO_ENCODER_HEVC_QP_I, AMF_VIDEO_ENCODER_HEVC_QP_P],
    b_pictures: None,
    gop: AMF_VIDEO_ENCODER_HEVC_GOP_SIZE,
    gops_per_idr: Some(AMF_VIDEO_ENCODER_HEVC_NUM_GOPS_PER_IDR),
    header_spacing: None,
    header_mode: Some((
        AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE,
        AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE_IDR_ALIGNED,
    )),
    query_timeout: AMF_VIDEO_ENCODER_HEVC_QUERY_TIMEOUT,
    extradata: AMF_VIDEO_ENCODER_HEVC_EXTRADATA,
    output_type: (
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE_IDR,
    ),
    insert_aud: Some(AMF_VIDEO_ENCODER_HEVC_INSERT_AUD),
    force_type: (
        AMF_VIDEO_ENCODER_HEVC_FORCE_PICTURE_TYPE,
        AMF_VIDEO_ENCODER_HEVC_PICTURE_TYPE_IDR,
    ),
    insert_headers: &[AMF_VIDEO_ENCODER_HEVC_INSERT_HEADER],
    roi: AMF_VIDEO_ENCODER_HEVC_ROI_DATA,
    output_colour: [
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PRIMARIES,
    ],
    input_colour: [
        AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_HEVC_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PRIMARIES,
    ],
    cap_roi: Some(AMF_VIDEO_ENCODER_HEVC_CAP_ROI),
    cap_query_timeout: Some(AMF_VIDEO_ENCODER_HEVC_CAP_QUERY_TIMEOUT_SUPPORT),
    alignment_mode: None,
    cap_alignment: None,
};

pub const AV1: Codec = Codec {
    component: AMF_VIDEO_ENCODER_AV1,
    usage: (AMF_VIDEO_ENCODER_AV1_USAGE, AMF_VIDEO_ENCODER_AV1_USAGE_TRANSCODING),
    profile: AMF_VIDEO_ENCODER_AV1_PROFILE,
    level: AMF_VIDEO_ENCODER_AV1_LEVEL,
    tier: None,
    quality_preset: (
        AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET,
        AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_BALANCED,
    ),
    pre_analysis: AMF_VIDEO_ENCODER_AV1_PRE_ANALYSIS_ENABLE,
    bit_depth: Some(AMF_VIDEO_ENCODER_AV1_COLOR_BIT_DEPTH),
    frame_size: AMF_VIDEO_ENCODER_AV1_FRAMESIZE,
    frame_rate: AMF_VIDEO_ENCODER_AV1_FRAMERATE,
    rate_control: AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD,
    cbr: AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CBR,
    constant_qp: AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CONSTANT_QP,
    target_bitrate: AMF_VIDEO_ENCODER_AV1_TARGET_BITRATE,
    peak_bitrate: AMF_VIDEO_ENCODER_AV1_PEAK_BITRATE,
    vbv_buffer_size: AMF_VIDEO_ENCODER_AV1_VBV_BUFFER_SIZE,
    enforce_hrd: AMF_VIDEO_ENCODER_AV1_ENFORCE_HRD,
    filler_data: AMF_VIDEO_ENCODER_AV1_FILLER_DATA,
    quantisers: [AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTRA, AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTER],
    b_pictures: Some(AMF_VIDEO_ENCODER_AV1_B_PIC_PATTERN),
    gop: AMF_VIDEO_ENCODER_AV1_GOP_SIZE,
    gops_per_idr: None,
    header_spacing: None,
    header_mode: Some((
        AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE,
        AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE_KEY_FRAME_ALIGNED,
    )),
    query_timeout: AMF_VIDEO_ENCODER_AV1_QUERY_TIMEOUT,
    extradata: AMF_VIDEO_ENCODER_AV1_EXTRA_DATA,
    output_type: (
        AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE_KEY,
    ),
    insert_aud: None,
    force_type: (
        AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE,
        AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE_KEY,
    ),
    insert_headers: &[AMF_VIDEO_ENCODER_AV1_FORCE_INSERT_SEQUENCE_HEADER],
    roi: AMF_VIDEO_ENCODER_AV1_ROI_DATA,
    output_colour: [
        AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PRIMARIES,
    ],
    input_colour: [
        AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_AV1_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PRIMARIES,
    ],
    cap_roi: None,
    cap_query_timeout: None,
    alignment_mode: Some((
        AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE,
        AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE_NO_RESTRICTIONS,
    )),
    cap_alignment: Some([
        AMF_VIDEO_ENCODER_AV1_CAP_WIDTH_ALIGNMENT_FACTOR,
        AMF_VIDEO_ENCODER_AV1_CAP_HEIGHT_ALIGNMENT_FACTOR,
    ]),
};

/// The table of `codec`.
pub const fn of(codec: VideoCodec) -> &'static Codec {
    match codec {
        VideoCodec::Av1 => &AV1,
        VideoCodec::Hevc => &HEVC,
        VideoCodec::H264 => &H264,
    }
}
