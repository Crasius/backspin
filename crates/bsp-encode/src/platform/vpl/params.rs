//! The parameters of a oneVPL encoder, pure: what an open,
//! a capability query and a live change hand the runtime, built from an `EncoderConfig` without
//! a GPU, so the mapping is tested as it is.
//!
//! - **Stream shape**. `GopPicSize` = the GOP length, `GopRefDist` 1 (no
//!   B-frames), `GopOptFlag` closed and strict, `IdrInterval` 0 for H.264 and AV1 and 1 for HEVC:
//!   the header's wording for "every I-frame is an IDR" differs by codec (H.264 0, HEVC 1; AV1
//!   is not named, \[untested\] it follows H.264's). `AsyncDepth` 1 whatever the queue depth:
//!   above 1 the GPU runtime holds the first frame back with `MFX_ERR_MORE_DATA` and
//!   hands each packet out one submit late (vpl-gpu-rt counts `AsyncDepth > 1` into its task
//!   queue for H.264, HEVC and AV1); at 1 every submit answers with its own frame's sync point.
//!   A frame the runtime cannot take yet answers `MFX_WRN_DEVICE_BUSY`, which is `Busy`; how
//!   many frames it takes in flight at 1 is \[untested\] on an Intel GPU. For H.264 and
//!   HEVC `mfxExtCodingOption` turns off the AUD, the picture timing SEI and the NAL HRD (so the
//!   header does not carry the bitrate); for AV1 `mfxExtAV1BitstreamParam` turns off the IVF
//!   headers (its default is on). Whether the headers repeat on every key frame is not
//!   documented: the shaper (`crate::shape`) sees to it.
//! - **Input.** NV12 or P010 (with `Shift` 1: the samples sit in the high bits of a D3D11 P010
//!   texture), 4:2:0, progressive, the picture size aligned to 16 with the crop at the real size,
//!   `IOPattern` = input in video memory.
//! - **Profile and level.** High for H.264, Main or Main 10 by the format for HEVC, Main for AV1.
//!   A named level becomes `CodecLevel` ([`codec_level`]): H.264's `level_idc` as it is,
//!   HEVC's `general_level_idc` divided by three with the high-tier bit, AV1's `seq_level_idx` as
//!   the header's major and minor digits.
//! - **Rate control.** Constant bitrate: `MFX_RATECONTROL_CBR` with `TargetKbps` = `MaxKbps` = the
//!   bitrate and a buffer of one second, all divided by `BRCParamMultiplier`, the smallest
//!   multiplier that brings the bitrate into the 16-bit field. Constant quality:
//!   `MFX_RATECONTROL_CQP` with `QPI` = `QPP` = `QPB` = the setting (AV1: four times, at most
//!   255, our own mapping, as AMF's).
//! - **Colour.** `mfxExtVideoSignalInfo` with the description NVENC's backend writes: BT.709 for
//!   NV12, BT.2020 with PQ for P010, limited range.
//! - **Preset.** Target usage balanced; low power left to the runtime.
//! - **Regions.** `mfxExtEncoderROI` in QP-delta mode ([`Params::with_regions`]).
//! - **Reset.** `mfxExtEncoderResetOption` with `StartNewSequence` off or on
//!   ([`Params::with_reset`]). A new constant bitrate keeps the open's `BRCParamMultiplier`,
//!   `BufferSizeInKB` and `InitialDelayInKB` ([`Params::keep_buffer`]): vpl-gpu-rt's `Reset`
//!   refuses any change of the buffer under CBR for H.264, HEVC and AV1, so a buffer scaled with
//!   the bitrate made every live change a reopen instead of a change in the stream. A bitrate that
//!   does not fit under the open's multiplier is a reopen.

use bsp_model::clip::VideoCodec;
use bsp_sdk::vpl::vpl_sys::{
    ExtAv1BitstreamParam, ExtBuffer, ExtCodingOption, ExtEncoderResetOption, ExtEncoderRoi,
    ExtVideoSignalInfo, MAX_ROI, MFX_CHROMAFORMAT_YUV420, MFX_CODEC_AV1, MFX_CODEC_AVC,
    MFX_CODEC_HEVC, MFX_CODINGOPTION_OFF, MFX_CODINGOPTION_ON, MFX_EXTBUFF_AV1_BITSTREAM_PARAM,
    MFX_EXTBUFF_CODING_OPTION, MFX_EXTBUFF_ENCODER_RESET_OPTION, MFX_EXTBUFF_VIDEO_SIGNAL_INFO,
    MFX_FOURCC_NV12, MFX_FOURCC_P010, MFX_GOP_CLOSED, MFX_GOP_STRICT,
    MFX_IOPATTERN_IN_VIDEO_MEMORY, MFX_PICSTRUCT_PROGRESSIVE, MFX_PROFILE_AV1_MAIN,
    MFX_PROFILE_AVC_HIGH, MFX_PROFILE_HEVC_MAIN, MFX_PROFILE_HEVC_MAIN10, MFX_RATECONTROL_CBR,
    MFX_RATECONTROL_CQP, MFX_TARGETUSAGE_BALANCED, MFX_TIER_HEVC_HIGH, RoiRect, VideoParam,
};

use crate::config::{EncoderConfig, InputFormat, RatePlan, StreamLevel};

/// The highest AV1 quantiser index.
const AV1_Q_INDEX_MAX: u16 = 255;
/// `VideoFormat` "unspecified" (H.264 table E-2), as NVENC's backend writes it.
const VIDEO_FORMAT_UNSPECIFIED: u16 = 5;

/// One `mfxVideoParam` and the extended buffers it points at, boxed so the pointers stay valid
/// while the runtime reads them.
pub(super) struct Params {
    pub(super) video: VideoParam,
    list: [*mut ExtBuffer; 4],
    coding: ExtCodingOption,
    av1: ExtAv1BitstreamParam,
    signal: ExtVideoSignalInfo,
    reset: ExtEncoderResetOption,
    pub(super) roi: ExtEncoderRoi,
    codec: VideoCodec,
    with_roi: bool,
    with_reset: bool,
}

impl Params {
    /// The parameters of `config` (module doc). A named level that has no `CodecLevel` is left
    /// to the encoder; the open refuses it before ([`codec_level`]).
    pub(super) fn of(config: &EncoderConfig) -> Box<Self> {
        let mut params = Box::new(Self {
            video: VideoParam::default(),
            list: [std::ptr::null_mut(); 4],
            coding: coding_option(),
            av1: ExtAv1BitstreamParam {
                header: ExtBuffer::of::<ExtAv1BitstreamParam>(MFX_EXTBUFF_AV1_BITSTREAM_PARAM),
                write_ivf_headers: MFX_CODINGOPTION_OFF,
                reserved: [0; 31],
            },
            signal: signal_info(config.format),
            reset: ExtEncoderResetOption {
                header: ExtBuffer::of::<ExtEncoderResetOption>(MFX_EXTBUFF_ENCODER_RESET_OPTION),
                ..ExtEncoderResetOption::default()
            },
            roi: ExtEncoderRoi::qp_delta(),
            codec: config.codec,
            with_roi: false,
            with_reset: false,
        });
        params.video = video_param(config);
        params.link();
        params
    }

    /// Asks for `rects` as the regions, in QP-delta mode; more than [`MAX_ROI`] are cut. For a
    /// query, `count` without rectangles asks how many the encoder takes.
    pub(super) fn with_regions(&mut self, rects: &[RoiRect], count: usize) {
        let kept = rects.len().min(MAX_ROI);
        self.roi.roi[..kept].copy_from_slice(&rects[..kept]);
        self.roi.num_roi = u16::try_from(count.min(MAX_ROI)).unwrap_or(0);
        self.with_roi = true;
        self.link();
    }

    /// Keeps the buffer of the running constant-bitrate stream `open` (module doc, Reset), with
    /// the new bitrate under its multiplier. `false` when the new bitrate does not fit the 16-bit
    /// field under it, or either side is not constant bitrate.
    pub(super) fn keep_buffer(&mut self, open: RateBuffer) -> bool {
        let new = &mut self.video.mfx;
        if new.rate_control_method != MFX_RATECONTROL_CBR || !open.cbr {
            return false;
        }
        let kbps = u32::from(new.target_kbps_or_qpp) * u32::from(new.brc_param_multiplier.max(1));
        let Ok(per) = u16::try_from(kbps / u32::from(open.multiplier.max(1))) else {
            return false;
        };
        new.brc_param_multiplier = open.multiplier;
        (new.target_kbps_or_qpp, new.max_kbps_or_qpb) = (per.max(1), per.max(1));
        new.buffer_size_in_kb = open.buffer_kb;
        new.initial_delay_or_qpi = open.initial_delay_kb;
        true
    }

    /// Adds the reset option: a new coded sequence (`start_new`) or the current one going on.
    pub(super) fn with_reset(&mut self, start_new: bool) {
        self.reset.start_new_sequence =
            if start_new { MFX_CODINGOPTION_ON } else { MFX_CODINGOPTION_OFF };
        self.with_reset = true;
        self.link();
    }

    /// Points `video` at the buffers this codec and these options attach.
    fn link(&mut self) {
        let mut list: [*mut ExtBuffer; 4] = [std::ptr::null_mut(); 4];
        let mut count = 0;
        let mut add = |buffer: *mut ExtBuffer| {
            if let Some(slot) = list.get_mut(count) {
                *slot = buffer;
                count += 1;
            }
        };
        match self.codec {
            VideoCodec::Av1 => add((&raw mut self.av1).cast()),
            VideoCodec::Hevc | VideoCodec::H264 => add((&raw mut self.coding).cast()),
        }
        add((&raw mut self.signal).cast());
        if self.with_roi {
            add((&raw mut self.roi).cast());
        }
        if self.with_reset {
            add((&raw mut self.reset).cast());
        }
        self.list = list;
        self.video.ext_param = self.list.as_mut_ptr();
        self.video.num_ext_param = u16::try_from(count).unwrap_or(0);
    }
}

/// The buffer of a running constant-bitrate stream as `GetVideoParam` read it back at open:
/// what a live bitrate keeps ([`Params::keep_buffer`]).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RateBuffer {
    cbr: bool,
    multiplier: u16,
    buffer_kb: u16,
    initial_delay_kb: u16,
}

impl RateBuffer {
    pub(super) fn of(readback: &VideoParam) -> Self {
        let mfx = &readback.mfx;
        Self {
            cbr: mfx.rate_control_method == MFX_RATECONTROL_CBR,
            multiplier: mfx.brc_param_multiplier,
            buffer_kb: mfx.buffer_size_in_kb,
            initial_delay_kb: mfx.initial_delay_or_qpi,
        }
    }

    /// Whether the open's stream runs at a constant bitrate.
    pub(super) const fn is_cbr(self) -> bool {
        self.cbr
    }
}

/// `mfxExtCodingOption` with the AUD, the picture timing SEI and the NAL HRD off.
fn coding_option() -> ExtCodingOption {
    ExtCodingOption {
        header: ExtBuffer::of::<ExtCodingOption>(MFX_EXTBUFF_CODING_OPTION),
        before_hrd: [0; 13],
        nal_hrd_conformance: MFX_CODINGOPTION_OFF,
        before_aud: [0; 10],
        au_delimiter: MFX_CODINGOPTION_OFF,
        end_of_stream: 0,
        pic_timing_sei: MFX_CODINGOPTION_OFF,
        vui_nal_hrd_parameters: MFX_CODINGOPTION_OFF,
    }
}

/// The colour description of an input format (module doc, Colour): primaries, transfer and
/// matrix as H.273 code points.
fn signal_info(format: InputFormat) -> ExtVideoSignalInfo {
    let (primaries, transfer, matrix) = match format {
        InputFormat::P010 => (9, 16, 9),
        InputFormat::Nv12 | InputFormat::Ayuv => (1, 1, 1),
    };
    ExtVideoSignalInfo {
        header: ExtBuffer::of::<ExtVideoSignalInfo>(MFX_EXTBUFF_VIDEO_SIGNAL_INFO),
        video_format: VIDEO_FORMAT_UNSPECIFIED,
        video_full_range: 0,
        colour_description_present: 1,
        colour_primaries: primaries,
        transfer_characteristics: transfer,
        matrix_coefficients: matrix,
    }
}

/// The `mfxVideoParam` of `config` without its extended buffers (module doc).
fn video_param(config: &EncoderConfig) -> VideoParam {
    let to_u16 = |value: u32| u16::try_from(value).unwrap_or(u16::MAX);
    let ten_bit = config.format == InputFormat::P010;
    let mut video = VideoParam {
        async_depth: 1,
        io_pattern: MFX_IOPATTERN_IN_VIDEO_MEMORY,
        ..VideoParam::default()
    };
    let mfx = &mut video.mfx;
    let (codec_id, profile, idr_interval) = match (config.codec, ten_bit) {
        (VideoCodec::H264, _) => (MFX_CODEC_AVC, MFX_PROFILE_AVC_HIGH, 0),
        (VideoCodec::Hevc, false) => (MFX_CODEC_HEVC, MFX_PROFILE_HEVC_MAIN, 1),
        (VideoCodec::Hevc, true) => (MFX_CODEC_HEVC, MFX_PROFILE_HEVC_MAIN10, 1),
        (VideoCodec::Av1, _) => (MFX_CODEC_AV1, MFX_PROFILE_AV1_MAIN, 0),
    };
    mfx.codec_id = codec_id;
    mfx.codec_profile = profile;
    mfx.codec_level = config.level.and_then(|level| codec_level(config.codec, level)).unwrap_or(0);
    mfx.target_usage = MFX_TARGETUSAGE_BALANCED;
    mfx.gop_pic_size = to_u16(config.gop_length());
    mfx.gop_ref_dist = 1;
    mfx.gop_opt_flag = MFX_GOP_CLOSED | MFX_GOP_STRICT;
    mfx.idr_interval = idr_interval;
    let info = &mut mfx.frame_info;
    (info.fourcc, info.bit_depth_luma, info.shift) =
        if ten_bit { (MFX_FOURCC_P010, 10, 1) } else { (MFX_FOURCC_NV12, 8, 0) };
    info.bit_depth_chroma = info.bit_depth_luma;
    info.chroma_format = MFX_CHROMAFORMAT_YUV420;
    info.pic_struct = MFX_PICSTRUCT_PROGRESSIVE;
    info.width = to_u16(config.width.next_multiple_of(16));
    info.height = to_u16(config.height.next_multiple_of(16));
    info.crop_w = to_u16(config.width);
    info.crop_h = to_u16(config.height);
    info.frame_rate_ext_n = config.frame_rate.num;
    info.frame_rate_ext_d = config.frame_rate.den;
    rate(&mut video, config.codec, config.rate_plan());
    video
}

/// The rate control fields of `plan` (module doc, Rate control).
fn rate(video: &mut VideoParam, codec: VideoCodec, plan: RatePlan) {
    let mfx = &mut video.mfx;
    match plan {
        RatePlan::Cbr { bits_per_second } => {
            let kbps = (bits_per_second / 1000).max(1);
            let multiplier = kbps.div_ceil(u32::from(u16::MAX)).max(1);
            let per = |value: u32| u16::try_from(value / multiplier).unwrap_or(u16::MAX).max(1);
            mfx.rate_control_method = MFX_RATECONTROL_CBR;
            mfx.brc_param_multiplier = u16::try_from(multiplier).unwrap_or(u16::MAX);
            mfx.target_kbps_or_qpp = per(kbps);
            mfx.max_kbps_or_qpb = per(kbps);
            mfx.buffer_size_in_kb = per(kbps / 8);
            mfx.initial_delay_or_qpi = 0;
        }
        RatePlan::ConstantQuality { target, .. } => {
            let quantiser = quantiser(codec, target);
            mfx.rate_control_method = MFX_RATECONTROL_CQP;
            mfx.brc_param_multiplier = 0;
            mfx.buffer_size_in_kb = 0;
            mfx.initial_delay_or_qpi = quantiser;
            mfx.target_kbps_or_qpp = quantiser;
            mfx.max_kbps_or_qpb = quantiser;
        }
    }
}

/// The quantiser of a quality level (module doc, Rate control).
pub(super) fn quantiser(codec: VideoCodec, target: u8) -> u16 {
    let target = u16::from(target);
    match codec {
        VideoCodec::Av1 => (4 * target).min(AV1_Q_INDEX_MAX),
        VideoCodec::Hevc | VideoCodec::H264 => target,
    }
}

/// The `CodecLevel` of a level as the stream's header names it (module doc, Profile and
/// level); `None` for a level the header's list does not have (AV1's "maximum", 31).
pub(super) fn codec_level(codec: VideoCodec, level: StreamLevel) -> Option<u16> {
    let number = u16::try_from(level.level).ok()?;
    match codec {
        VideoCodec::H264 => Some(number),
        VideoCodec::Hevc => {
            let tier = if level.tier == 1 { MFX_TIER_HEVC_HIGH } else { 0 };
            (number % 3 == 0 && number > 0).then_some((number / 3) | tier)
        }
        VideoCodec::Av1 => (number < 24).then_some((2 + number / 4) * 10 + number % 4),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::control::EncoderBackend;
    use bsp_model::settings::{RateControl, RecordingSettings};
    use bsp_model::units::{Bitrate, FrameRate};

    use super::*;

    fn config(codec: VideoCodec, format: InputFormat) -> EncoderConfig {
        let settings = RecordingSettings { codec, ..RecordingSettings::default() };
        EncoderConfig {
            format,
            ..EncoderConfig::from_settings(&settings, EncoderBackend::Vpl, 2560, 1440)
        }
    }

    /// The extended buffers `params` hands the runtime, by id.
    fn ids(params: &Params) -> Vec<u32> {
        let count = usize::from(params.video.num_ext_param);
        // SAFETY: `link` points `ext_param` at `count` live buffers of the boxed params.
        let list = unsafe { std::slice::from_raw_parts(params.video.ext_param, count) };
        // SAFETY: each entry points at a header inside the same box.
        list.iter().map(|&buffer| unsafe { (*buffer).buffer_id }).collect()
    }

    #[test]
    fn each_codec_gets_its_id_profile_idr_interval_and_its_buffers() {
        use bsp_sdk::vpl::vpl_sys::{MFX_EXTBUFF_ENCODER_RESET_OPTION, MFX_EXTBUFF_ENCODER_ROI};
        let cases = [
            (VideoCodec::H264, InputFormat::Nv12, MFX_CODEC_AVC, MFX_PROFILE_AVC_HIGH, 0),
            (VideoCodec::Hevc, InputFormat::Nv12, MFX_CODEC_HEVC, MFX_PROFILE_HEVC_MAIN, 1),
            (VideoCodec::Hevc, InputFormat::P010, MFX_CODEC_HEVC, MFX_PROFILE_HEVC_MAIN10, 1),
            (VideoCodec::Av1, InputFormat::P010, MFX_CODEC_AV1, MFX_PROFILE_AV1_MAIN, 0),
        ];
        for (codec, format, id, profile, idr) in cases {
            let mut params = Params::of(&config(codec, format));
            let mfx = params.video.mfx;
            assert_eq!((mfx.codec_id, mfx.codec_profile, mfx.idr_interval), (id, profile, idr));
            assert_eq!((mfx.gop_pic_size, mfx.gop_ref_dist, mfx.gop_opt_flag), (144, 1, 3));
            assert_eq!((params.video.async_depth, params.video.io_pattern), (1, 1));
            let first = match codec {
                VideoCodec::Av1 => MFX_EXTBUFF_AV1_BITSTREAM_PARAM,
                VideoCodec::Hevc | VideoCodec::H264 => MFX_EXTBUFF_CODING_OPTION,
            };
            assert_eq!(ids(&params), [first, MFX_EXTBUFF_VIDEO_SIGNAL_INFO]);
            params.with_regions(&[], 256);
            params.with_reset(false);
            assert_eq!(
                ids(&params),
                [
                    first,
                    MFX_EXTBUFF_VIDEO_SIGNAL_INFO,
                    MFX_EXTBUFF_ENCODER_ROI,
                    MFX_EXTBUFF_ENCODER_RESET_OPTION
                ]
            );
            assert_eq!(params.roi.num_roi, 256);
        }
    }

    #[test]
    fn aud_hrd_and_ivf_are_off() {
        let params = Params::of(&config(VideoCodec::H264, InputFormat::Nv12));
        let c = params.coding;
        let off = MFX_CODINGOPTION_OFF;
        assert_eq!(
            (c.au_delimiter, c.pic_timing_sei, c.nal_hrd_conformance, c.vui_nal_hrd_parameters),
            (off, off, off, off)
        );
        assert_eq!(params.av1.write_ivf_headers, off);
    }

    #[test]
    fn the_input_is_aligned_cropped_and_described() {
        let mut c = config(VideoCodec::Hevc, InputFormat::P010);
        (c.width, c.height) = (1918, 1078);
        c.frame_rate = FrameRate::new(60_000, 1001);
        let params = Params::of(&c);
        let info = params.video.mfx.frame_info;
        assert_eq!((info.width, info.height, info.crop_w, info.crop_h), (1920, 1088, 1918, 1078));
        assert_eq!(
            (info.fourcc, info.bit_depth_luma, info.bit_depth_chroma, info.shift),
            (MFX_FOURCC_P010, 10, 10, 1)
        );
        assert_eq!((info.frame_rate_ext_n, info.frame_rate_ext_d), (60_000, 1001));
        let s = params.signal;
        assert_eq!(
            (s.colour_primaries, s.transfer_characteristics, s.matrix_coefficients),
            (9, 16, 9)
        );
        assert_eq!(s.video_full_range, 0);
        let sdr = Params::of(&config(VideoCodec::H264, InputFormat::Nv12));
        assert_eq!(sdr.video.mfx.frame_info.fourcc, MFX_FOURCC_NV12);
        assert_eq!(sdr.signal.colour_primaries, 1);
    }

    #[test]
    fn a_bitrate_beyond_the_16_bit_field_takes_a_multiplier() {
        let mut c = config(VideoCodec::Av1, InputFormat::Nv12);
        c.rate_control = RateControl::Bitrate(Bitrate::from_bps(20_000_000));
        let mfx = Params::of(&c).video.mfx;
        assert_eq!(mfx.rate_control_method, MFX_RATECONTROL_CBR);
        assert_eq!(
            (mfx.brc_param_multiplier, mfx.target_kbps_or_qpp, mfx.max_kbps_or_qpb),
            (1, 20_000, 20_000)
        );
        assert_eq!(mfx.buffer_size_in_kb, 2_500);
        c.rate_control = RateControl::Bitrate(Bitrate::from_bps(200_000_000));
        let mfx = Params::of(&c).video.mfx;
        assert_eq!(
            (mfx.brc_param_multiplier, mfx.target_kbps_or_qpp, mfx.buffer_size_in_kb),
            (4, 50_000, 6_250)
        );
    }

    /// Regression: the buffer scaled with the new bitrate, and `Reset`
    /// refuses any change of it under CBR, so every live change reopened the encoder.
    #[test]
    fn a_live_bitrate_keeps_the_open_buffer_and_multiplier() {
        let mut c = config(VideoCodec::Hevc, InputFormat::Nv12);
        c.rate_control = RateControl::Bitrate(Bitrate::from_bps(100_000_000));
        let video = Params::of(&c).video;
        assert_eq!((video.mfx.brc_param_multiplier, video.mfx.buffer_size_in_kb), (2, 6_250));
        let open = RateBuffer::of(&video);
        c.rate_control = RateControl::Bitrate(Bitrate::from_bps(40_000_000));
        let mut live = Params::of(&c);
        assert!(live.keep_buffer(open));
        let mfx = live.video.mfx;
        assert_eq!(
            (mfx.brc_param_multiplier, mfx.target_kbps_or_qpp, mfx.max_kbps_or_qpb),
            (2, 20_000, 20_000)
        );
        assert_eq!(mfx.buffer_size_in_kb, 6_250, "the open's buffer");
        // Beyond the 16-bit field under the open's multiplier, or another method: a reopen.
        c.rate_control = RateControl::Bitrate(Bitrate::from_bps(200_000_000));
        assert!(!Params::of(&c).keep_buffer(open));
        c.rate_control = RateControl::Quality(20);
        assert!(!Params::of(&c).keep_buffer(open));
    }

    #[test]
    fn a_quality_level_is_a_fixed_quantiser() {
        let mut c = config(VideoCodec::Hevc, InputFormat::Nv12);
        c.rate_control = RateControl::Quality(23);
        let mfx = Params::of(&c).video.mfx;
        assert_eq!(mfx.rate_control_method, MFX_RATECONTROL_CQP);
        assert_eq!(
            (mfx.initial_delay_or_qpi, mfx.target_kbps_or_qpp, mfx.max_kbps_or_qpb),
            (23, 23, 23)
        );
        assert_eq!((quantiser(VideoCodec::Av1, 30), quantiser(VideoCodec::Av1, 63)), (120, 252));
        assert_eq!(quantiser(VideoCodec::H264, 51), 51);
    }

    #[test]
    fn a_named_level_becomes_the_headers_codec_level() {
        let level = |level, tier| StreamLevel { level, tier };
        assert_eq!(codec_level(VideoCodec::H264, level(51, 0)), Some(51));
        assert_eq!(codec_level(VideoCodec::Hevc, level(153, 0)), Some(51));
        assert_eq!(codec_level(VideoCodec::Hevc, level(123, 1)), Some(MFX_TIER_HEVC_HIGH + 41));
        assert_eq!(codec_level(VideoCodec::Hevc, level(124, 0)), None);
        assert_eq!(codec_level(VideoCodec::Av1, level(0, 0)), Some(20));
        assert_eq!(codec_level(VideoCodec::Av1, level(13, 0)), Some(51));
        assert_eq!(codec_level(VideoCodec::Av1, level(23, 1)), Some(73));
        assert_eq!(codec_level(VideoCodec::Av1, level(31, 0)), None);
        let mut c = config(VideoCodec::Av1, InputFormat::Nv12);
        c.level = Some(level(12, 0));
        assert_eq!(Params::of(&c).video.mfx.codec_level, 50);
    }
}
