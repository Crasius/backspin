//! Opening an AMF encoder: what the component can do ([`Capabilities`], [`support`]), the
//! properties bsp-encode sets ([`static_properties`], [`level_properties`]), the rate control in
//! the running session ([`rate_properties`]) and the stream header ([`sequence_header`]). What
//! this module does not set per open is `super::encoder`'s.
//!
//! - **Preset.** Usage transcoding with the balanced quality preset (our own choice, the middle
//!   as P4 is NVENC's), pre-analysis off: it would add latency and a lookahead.
//! - **Stream shape**. A closed GOP of one second with an IDR key frame at each
//!   start and the headers on every key frame: H.264 `IDR_PERIOD` and `HEADER_INSERTION_SPACING`
//!   = the GOP length ("To get SPS/PPS for every IDR, header insertion spacing has to be the same
//!   as IDR period"), HEVC `GOP_SIZE` with one GOP per IDR and IDR-aligned header insertion, AV1
//!   `GOP_SIZE` with key-frame-aligned header insertion. No B-pictures. The per-surface flags
//!   (no AUD, a forced key frame) are `super::encoder`'s. The profile is always set: High for
//!   H.264, Main or Main 10 by the format for HEVC, Main for AV1; \[measured\]
//!   the runtime does not derive it from the bit depth.
//! - **Rate control.** Constant bitrate: method CBR, target = peak = the bitrate, a VBV buffer
//!   of one second, HRD enforced, no filler data. Constant quality: a fixed quantiser, `QP_I` =
//!   `QP_P` = the setting for H.264 and HEVC; AV1's quantiser index is four times the setting,
//!   at most 255 (our own mapping of the setting's 1 to 63 onto AV1's 1 to 255). The
//!   quality-targeted VBR methods are not used: they need pre-analysis.
//! - **Live change**. The bitrates and the quantisers are dynamic properties: a new
//!   bitrate or a new quality level goes into the running session without a key frame
//!   (`RateChange::InStream`; \[measured\]). The method is static, so the
//!   switch between the two is `RateChangeNeedsReopen`.
//! - **Level**. A config that names a level sets `PROFILE_LEVEL` (H.264's
//!   `level_idc`), `HEVC_PROFILE_LEVEL` with `HEVC_TIER`, or `AV1_LEVEL` (its `seq_level_idx`;
//!   AV1 has no tier property). An open that fails while a level is named is `LevelRefused`, and
//!   so is one whose header names another level than the one asked for.
//! - **AV1's picture size.** AMD's hardware codes AV1 in steps of a width and a height, which its
//!   alignment capabilities name, and pads any other size with black that the sequence header
//!   counts as picture. The RX 9000 needs 8 x 2, the RX 7000 64 x 16 \[docs: AMD's answers in
//!   AMF issue 423\]. AV1 is offered up to steps of 8 x 2 ([`AV1_STEP`]), which the usual screen
//!   sizes keep; the engine floors any other width to it (`crate::width_step`). With 64 x 16 a
//!   1080p recording would carry two black rows, so such an encoder offers no AV1. The alignment
//!   mode is "no restrictions": the header's default takes multiples of 64 x 16 alone.
//! - **Colour.** The description of NVENC's backend: BT.709 for NV12, BT.2020 with PQ for P010,
//!   limited range (the colour profiles 709 and 2020 are studio range), as output and as input,
//!   so the encoder converts nothing.
//! - **Output wait.** `QUERY_TIMEOUT` is the frame period in whole milliseconds, at least one
//!   (our own bound); \[measured\] it is fixed at `Init`, so it is not changed
//!   later (`CompletionMode::Timed`).
//! - **Strict properties.** Every `SetProperty` result is checked: a property the runtime does
//!   not know fails the open with its name and the runtime's version, never a silent default.

use std::ops::RangeInclusive;

use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, EncoderBackend, FullChroma, NativeRuntime};
use bsp_model::units::FrameSize;
use bsp_sdk::amf::amf_sys::{
    AMF_CODEC_NOT_SUPPORTED, AMF_ENCODER_NOT_PRESENT, AMF_NOT_SUPPORTED, AMF_SURFACE_NV12,
    AMF_SURFACE_P010, AmfResult, AmfVariant,
};
use bsp_sdk::amf::library::{AmfLibrary, Version};
use bsp_sdk::amf::object::{AmfComponent, AmfContext};
use bsp_sdk::amf::props::{
    self, AMF_COLOR_BIT_DEPTH_8, AMF_COLOR_BIT_DEPTH_10, AMF_COLOR_PRIMARIES_BT709,
    AMF_COLOR_PRIMARIES_BT2020, AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709,
    AMF_COLOR_TRANSFER_CHARACTERISTIC_SMPTE2084, AMF_VIDEO_CONVERTER_COLOR_PROFILE_709,
    AMF_VIDEO_CONVERTER_COLOR_PROFILE_2020, AMF_VIDEO_ENCODER_AV1_PROFILE_MAIN,
    AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN, AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN_10,
    AMF_VIDEO_ENCODER_PROFILE_HIGH, Codec,
};
use bsp_sdk::amf::status::named;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::PCWSTR;

use crate::config::{EncoderConfig, InputFormat, RatePlan, StreamLevel};
use crate::error::EncodeError;
use crate::{nal, obu};

/// The steps of a width and a height AV1 is offered up to (module doc, AV1's picture size).
pub(crate) const AV1_STEP: [u32; 2] = [8, 2];
/// The highest AV1 quantiser index.
const AV1_Q_INDEX_MAX: i64 = 255;

/// What one codec's component reports before `Init`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Capabilities {
    pub(super) widths: RangeInclusive<u32>,
    pub(super) heights: RangeInclusive<u32>,
    /// The input takes P010.
    pub(super) p010: bool,
    /// `CAP_ROI`: the component takes an importance map.
    pub(super) roi: bool,
    /// `CAP_QUERY_TIMEOUT_SUPPORT`.
    pub(super) query_timeout: bool,
    /// The steps of the width and the height the encoder codes without padding: AV1's alignment
    /// factors, `None` where the runtime names none; 1 x 1 for the other codecs, which crop in
    /// the stream.
    pub(super) alignment: Option<[u32; 2]>,
}

impl Capabilities {
    /// What the codec's entry in `EncodeSupport` says: `No` for AV1 on an encoder that needs
    /// larger steps than [`AV1_STEP`], 8-bit only for H.264 (our own rule, as NVENC's), 10-bit
    /// where the input takes P010.
    pub(super) fn support(&self, codec: VideoCodec) -> CodecSupport {
        let steps_fit = self.alignment.is_some_and(|[width, height]| {
            AV1_STEP[0].is_multiple_of(width) && AV1_STEP[1].is_multiple_of(height)
        });
        match (codec, steps_fit, self.p010) {
            (_, false, _) => CodecSupport::No,
            (VideoCodec::H264, true, _) | (_, true, false) => CodecSupport::EightBit,
            (_, true, true) => CodecSupport::TenBit,
        }
    }

    pub(super) fn max_size(&self) -> FrameSize {
        FrameSize::new(*self.widths.end(), *self.heights.end())
    }
}

/// What a missing or odd capability value counts as (module doc of `props`): a flag is set only
/// where the runtime says so.
pub(super) fn flag(value: Option<i64>) -> bool {
    value.is_some_and(|value| value != 0)
}

/// Reads the capabilities of `component`, which is not initialised.
pub(super) fn capabilities(
    component: &AmfComponent,
    codec: &Codec,
) -> Result<Capabilities, EncodeError> {
    let caps = component.caps().map_err(|s| failed("AMFComponent::GetCaps", s, "the encoder"))?;
    let input = caps.input().map_err(|s| failed("AMFCaps::GetInputCaps", s, "the encoder"))?;
    let ([min_width, max_width], [min_height, max_height]) = input.sizes();
    let to_u32 = |value: i32| u32::try_from(value).unwrap_or(0);
    let cap = |name: Option<PCWSTR>| name.and_then(|name| caps.get(name)).and_then(|v| v.int());
    let step = |name| cap(Some(name)).and_then(|v| u32::try_from(v).ok()).filter(|&v| v > 0);
    let alignment = match codec.cap_alignment {
        Some([width, height]) => step(width).zip(step(height)).map(<[u32; 2]>::from),
        None => Some([1, 1]),
    };
    Ok(Capabilities {
        widths: to_u32(min_width)..=to_u32(max_width),
        heights: to_u32(min_height)..=to_u32(max_height),
        p010: input.takes(AMF_SURFACE_P010),
        roi: flag(cap(codec.cap_roi)),
        query_timeout: flag(cap(codec.cap_query_timeout)),
        alignment,
    })
}

/// The codecs the GPU of `device` encodes through AMF: one context,
/// one component per codec, no `Init`. A codec whose component the runtime does not create, or
/// whose caps it does not answer, is not offered; the other codecs keep their answers.
pub(in crate::platform) fn support(device: &ID3D11Device) -> Result<EncodeSupport, EncodeError> {
    let library = AmfLibrary::load().map_err(|e| EncodeError::runtime(EncoderBackend::Amf, e))?;
    let context =
        AmfContext::on(&library, device).map_err(|(call, s)| failed(call, s, "the GPU"))?;
    let mut answer = EncodeSupport {
        backend: EncoderBackend::Amf,
        native: NativeRuntime::Used,
        full_chroma: FullChroma::default(),
        regions: false,
        ..EncodeSupport::default()
    };
    for codec in EncodeSupport::PREFERENCE {
        let table = props::of(codec);
        let made = context.component(&library, table.component);
        let what = format!("AMF {} {}", library.version, codec.label());
        let Some(caps) = codec_caps(made, |component| capabilities(component, table), &what) else {
            continue;
        };
        let support = caps.support(codec);
        tracing::info!(
            "AMF {} {}: {support:?}, sizes {:?} x {:?}, regions {}, query timeout {}, size steps {:?}",
            library.version,
            codec.label(),
            caps.widths,
            caps.heights,
            caps.roi,
            caps.query_timeout,
            caps.alignment
        );
        match codec {
            VideoCodec::Av1 => answer.av1 = support,
            VideoCodec::Hevc => answer.hevc = support,
            VideoCodec::H264 => answer.h264 = support,
        }
        answer.regions |= support != CodecSupport::No && caps.roi;
    }
    Ok(answer)
}

/// The capabilities of one codec's component, `None` where the runtime made no component or
/// answered no caps for it (logged as `what`): one codec's failure drops only that codec.
fn codec_caps<C>(
    made: Result<C, AmfResult>,
    read: impl FnOnce(&C) -> Result<Capabilities, EncodeError>,
    what: &str,
) -> Option<Capabilities> {
    let component = match made {
        Ok(component) => component,
        Err(status) => {
            tracing::info!("{what}: no encoder here: {}", named(status));
            return None;
        }
    };
    match read(&component) {
        Ok(caps) => Some(caps),
        Err(error) => {
            tracing::warn!("{what}: not offered: {error}");
            None
        }
    }
}

/// The component of `config`'s codec on `context`; a codec the runtime has no encoder for is
/// `CodecUnsupported`.
pub(super) fn component(
    library: &AmfLibrary,
    context: &AmfContext,
    codec: VideoCodec,
) -> Result<AmfComponent, EncodeError> {
    context.component(library, props::of(codec).component).map_err(|status| match status {
        AMF_CODEC_NOT_SUPPORTED | AMF_NOT_SUPPORTED | AMF_ENCODER_NOT_PRESENT => {
            EncodeError::CodecUnsupported(codec)
        }
        _ => failed("AMFFactory::CreateComponent", status, codec.label()),
    })
}

/// Fails with a typed error unless the component can encode `config`.
pub(super) fn check(caps: &Capabilities, config: &EncoderConfig) -> Result<(), EncodeError> {
    let codec = config.codec;
    if config.format.is_full_chroma() {
        return Err(EncodeError::FullChromaUnsupported(codec));
    }
    if caps.support(codec) == CodecSupport::No {
        return Err(EncodeError::CodecUnsupported(codec));
    }
    if !caps.widths.contains(&config.width) || !caps.heights.contains(&config.height) {
        return Err(EncodeError::SizeUnsupported {
            codec,
            width: config.width,
            height: config.height,
            min_width: *caps.widths.start(),
            min_height: *caps.heights.start(),
            max_width: *caps.widths.end(),
            max_height: *caps.heights.end(),
        });
    }
    let [step_x, step_y] = AV1_STEP;
    let on_step = config.width.is_multiple_of(step_x) && config.height.is_multiple_of(step_y);
    if codec == VideoCodec::Av1 && !on_step {
        return Err(EncodeError::InvalidConfig(
            "AMD's AV1 encoder takes a width that is a multiple of 8 and an even height",
        ));
    }
    if config.format == InputFormat::P010 && caps.support(codec) != CodecSupport::TenBit {
        return Err(EncodeError::TenBitUnsupported(codec));
    }
    Ok(())
}

/// The surface format of an input format (`check` refused AYUV before).
pub(super) const fn surface_format(format: InputFormat) -> i32 {
    match format {
        InputFormat::P010 => AMF_SURFACE_P010,
        InputFormat::Nv12 | InputFormat::Ayuv => AMF_SURFACE_NV12,
    }
}

/// The frame period in whole milliseconds, at least one: the output wait (module doc).
pub(super) fn query_timeout_ms(config: &EncoderConfig) -> i64 {
    config.frame_rate.frame_duration().as_millis().max(1)
}

/// The property values of one open, in the order they are set (module doc). Pure, so the
/// mapping is checked without a GPU.
pub(super) fn static_properties(
    codec: &Codec,
    config: &EncoderConfig,
) -> Vec<(PCWSTR, AmfVariant)> {
    let int = AmfVariant::int;
    let gop = i64::from(config.gop_length());
    let ten_bit = config.format == InputFormat::P010;
    let profile = match (config.codec, ten_bit) {
        (VideoCodec::H264, _) => AMF_VIDEO_ENCODER_PROFILE_HIGH,
        (VideoCodec::Hevc, false) => AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN,
        (VideoCodec::Hevc, true) => AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN_10,
        (VideoCodec::Av1, _) => AMF_VIDEO_ENCODER_AV1_PROFILE_MAIN,
    };
    let mut list = vec![
        (codec.usage.0, int(codec.usage.1)),
        (codec.profile, int(profile)),
        (codec.quality_preset.0, int(codec.quality_preset.1)),
        (codec.pre_analysis, AmfVariant::boolean(false)),
    ];
    if let Some(bit_depth) = codec.bit_depth {
        let depth = if ten_bit { AMF_COLOR_BIT_DEPTH_10 } else { AMF_COLOR_BIT_DEPTH_8 };
        list.push((bit_depth, int(depth)));
    }
    let (width, height) = (config.width, config.height);
    list.push((
        codec.frame_size,
        AmfVariant::size(i32::try_from(width).unwrap_or(0), i32::try_from(height).unwrap_or(0)),
    ));
    if let Some((mode, any_size)) = codec.alignment_mode {
        list.push((mode, int(any_size)));
    }
    list.push((codec.frame_rate, AmfVariant::rate(config.frame_rate.num, config.frame_rate.den)));
    if let Some(b_pictures) = codec.b_pictures {
        list.push((b_pictures, int(0)));
    }
    list.push((codec.gop, int(gop)));
    if let Some(gops_per_idr) = codec.gops_per_idr {
        list.push((gops_per_idr, int(1)));
    }
    if let Some(spacing) = codec.header_spacing {
        list.push((spacing, int(gop)));
    }
    if let Some((mode, aligned)) = codec.header_mode {
        list.push((mode, int(aligned)));
    }
    let plan = config.rate_plan();
    let method = match plan {
        RatePlan::Cbr { .. } => codec.cbr,
        RatePlan::ConstantQuality { .. } => codec.constant_qp,
    };
    list.push((codec.rate_control, int(method)));
    if let RatePlan::Cbr { .. } = plan {
        list.push((codec.enforce_hrd, AmfVariant::boolean(true)));
    }
    list.push((codec.filler_data, AmfVariant::boolean(false)));
    list.extend(rate_properties(codec, config.codec, plan, None));
    let (profile, transfer, primaries) = colour(config.format);
    for names in [codec.output_colour, codec.input_colour] {
        list.extend([
            (names[0], int(profile)),
            (names[1], int(transfer)),
            (names[2], int(primaries)),
        ]);
    }
    list.push((codec.query_timeout, int(query_timeout_ms(config))));
    list
}

/// The level properties of a named level (module doc, Level).
pub(super) fn level_properties(codec: &Codec, level: StreamLevel) -> Vec<(PCWSTR, AmfVariant)> {
    let mut list = vec![(codec.level, AmfVariant::int(i64::from(level.level)))];
    if let Some(tier) = codec.tier {
        list.push((tier, AmfVariant::int(i64::from(level.tier))));
    }
    list
}

/// The dynamic properties of a rate plan, in an order the runtime takes from `before`: a peak
/// never below the target in between (module doc, Rate control).
pub(super) fn rate_properties(
    codec: &Codec,
    video: VideoCodec,
    plan: RatePlan,
    before: Option<RatePlan>,
) -> Vec<(PCWSTR, AmfVariant)> {
    match plan {
        RatePlan::Cbr { bits_per_second } => {
            let bits = AmfVariant::int(i64::from(bits_per_second));
            let lower = matches!(before, Some(RatePlan::Cbr { bits_per_second: old }) if old > bits_per_second);
            let (first, second) = if lower {
                (codec.target_bitrate, codec.peak_bitrate)
            } else {
                (codec.peak_bitrate, codec.target_bitrate)
            };
            vec![(first, bits), (second, bits), (codec.vbv_buffer_size, bits)]
        }
        RatePlan::ConstantQuality { target, .. } => {
            let quantiser = AmfVariant::int(quantiser(video, target));
            codec.quantisers.iter().map(|&name| (name, quantiser)).collect()
        }
    }
}

/// The quantiser of a quality level (module doc, Rate control).
pub(super) fn quantiser(codec: VideoCodec, target: u8) -> i64 {
    let target = i64::from(target);
    match codec {
        VideoCodec::Av1 => (4 * target).min(AV1_Q_INDEX_MAX),
        VideoCodec::Hevc | VideoCodec::H264 => target,
    }
}

/// The colour profile, transfer characteristic and primaries of an input format.
const fn colour(format: InputFormat) -> (i64, i64, i64) {
    match format {
        InputFormat::P010 => (
            AMF_VIDEO_CONVERTER_COLOR_PROFILE_2020,
            AMF_COLOR_TRANSFER_CHARACTERISTIC_SMPTE2084,
            AMF_COLOR_PRIMARIES_BT2020,
        ),
        InputFormat::Nv12 | InputFormat::Ayuv => (
            AMF_VIDEO_CONVERTER_COLOR_PROFILE_709,
            AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709,
            AMF_COLOR_PRIMARIES_BT709,
        ),
    }
}

/// Sets `list` on `component`; the first refusal names its property and the runtime.
pub(super) fn apply(
    component: &AmfComponent,
    list: &[(PCWSTR, AmfVariant)],
    runtime: Version,
) -> Result<(), EncodeError> {
    for &(name, value) in list {
        component.set(name, value).map_err(|status| refused(name, status, runtime))?;
    }
    Ok(())
}

/// The error of a property the runtime refused (module doc, Strict properties).
pub(super) fn refused(name: PCWSTR, status: AmfResult, runtime: Version) -> EncodeError {
    // SAFETY: every name is one of `props`' NUL-terminated constants.
    let name = unsafe { name.to_string() }.unwrap_or_default();
    failed(
        "AMFComponent::SetProperty",
        status,
        &format!("the AMD driver's AMF runtime {runtime} did not take {name}"),
    )
}

/// The parameter sets (H.264, HEVC) or the sequence header (AV1) of the initialised component,
/// as a decoder starts with them and as each key frame repeats them (module doc of
/// `crate::Encoder::sequence_header`).
pub(super) fn sequence_header(
    component: &AmfComponent,
    codec: VideoCodec,
) -> Result<Vec<u8>, EncodeError> {
    let name = props::of(codec).extradata;
    let call = "AMFComponent::GetProperty (extradata)";
    let value = component.get(name).map_err(|s| failed(call, s, "the stream header"))?;
    let buffer = value.buffer().ok_or_else(|| EncodeError::Backend {
        backend: EncoderBackend::Amf,
        call,
        status: named(0),
        detail: String::from("the stream header is not a buffer"),
    })?;
    Ok(match codec {
        VideoCodec::Av1 => {
            obu::sequence_header(buffer.bytes())?.ok_or(obu::ObuError::NoSequenceHeader)?.to_vec()
        }
        VideoCodec::Hevc | VideoCodec::H264 => stream_order(codec, buffer.bytes()),
    })
}

/// The parameter sets of `extradata` in the stream's order, each with a four-byte start code:
/// VPS, SPS, PPS for HEVC, SPS, PPS for H.264. \[measured\] HEVC's property
/// holds SPS, PPS, VPS, while every key frame carries VPS, SPS, PPS.
pub(super) fn stream_order(codec: VideoCodec, extradata: &[u8]) -> Vec<u8> {
    let order: &[u8] = match codec {
        VideoCodec::Hevc => &[nal::HEVC_VPS, nal::HEVC_SPS, nal::HEVC_PPS],
        VideoCodec::H264 => &[nal::H264_SPS, nal::H264_PPS],
        VideoCodec::Av1 => &[],
    };
    let mut out = Vec::with_capacity(extradata.len() + 4 * order.len());
    for &kind in order {
        for unit in nal::nals(codec, extradata).filter(|unit| unit.kind == kind) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(unit.bytes);
        }
    }
    out
}

/// Whether the header of an open keeps the named level (module doc, Level): the level for AV1,
/// whose tier no property sets, the level and the tier otherwise.
pub(super) fn keeps_level(codec: VideoCodec, named: StreamLevel, header: StreamLevel) -> bool {
    match codec {
        VideoCodec::Av1 => named.level == header.level,
        VideoCodec::Hevc | VideoCodec::H264 => named == header,
    }
}

/// A failed runtime call of the AMF backend.
pub(super) fn failed(call: &'static str, status: AmfResult, what: &str) -> EncodeError {
    EncodeError::Backend {
        backend: EncoderBackend::Amf,
        call,
        status: named(status),
        detail: what.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::{RateControl, RecordingSettings};
    use bsp_model::units::{Bitrate, FrameRate};

    use super::*;
    use crate::config::DEFAULT_QUEUE_DEPTH;

    fn config(codec: VideoCodec, format: InputFormat, rate_control: RateControl) -> EncoderConfig {
        EncoderConfig {
            codec,
            rate_control,
            format,
            frame_rate: FrameRate::fps(144),
            queue_depth: DEFAULT_QUEUE_DEPTH,
            ..EncoderConfig::from_settings(
                &RecordingSettings::default(),
                EncoderBackend::Amf,
                2560,
                1440,
            )
        }
    }

    /// The properties as `name = value` lines, numbers and flags only.
    fn lines(list: &[(PCWSTR, AmfVariant)]) -> Vec<String> {
        list.iter()
            .map(|(name, value)| {
                // SAFETY: `props`' NUL-terminated constants.
                let name = unsafe { name.to_string() }.unwrap();
                let shown = match value.kind {
                    // SAFETY: the tag names the member written: a number.
                    2 => unsafe { value.value.int64 }.to_string(),
                    // SAFETY: a flag.
                    1 => (unsafe { value.value.boolean } != 0).to_string(),
                    5 => {
                        // SAFETY: a size.
                        let size = unsafe { value.value.size };
                        format!("{}x{}", size.width, size.height)
                    }
                    7 => {
                        // SAFETY: a rate.
                        let rate = unsafe { value.value.rate };
                        format!("{}/{}", rate.num, rate.den)
                    }
                    other => format!("kind {other}"),
                };
                format!("{name} = {shown}")
            })
            .collect()
    }

    fn cbr(mbps: u32) -> RateControl {
        RateControl::Bitrate(Bitrate::from_mbps(mbps))
    }

    /// Regression: one codec's failed `GetCaps` failed the whole query, and
    /// the GPU lost its H.264 and HEVC answers with it.
    #[test]
    fn a_codec_whose_caps_fail_drops_only_that_codec() {
        let caps = Capabilities {
            widths: 128..=4096,
            heights: 128..=2176,
            p010: true,
            roi: true,
            query_timeout: true,
            alignment: Some([1, 1]),
        };
        let caps_failed = |(): &()| Err(failed("AMFComponent::GetCaps", 1, "the encoder"));
        assert_eq!(codec_caps(Ok(()), caps_failed, "AV1"), None, "caps refused");
        assert_eq!(codec_caps(Err(AMF_NOT_SUPPORTED), |(): &()| Ok(caps.clone()), "AV1"), None);
        assert_eq!(codec_caps(Ok(()), |(): &()| Ok(caps.clone()), "HEVC"), Some(caps));
    }

    #[test]
    fn hevc_at_1440p144_cbr_opens_with_the_stream_shape_of_d0006() {
        let config = config(VideoCodec::Hevc, InputFormat::Nv12, cbr(50));
        assert_eq!(
            lines(&static_properties(&props::HEVC, &config)),
            [
                "HevcUsage = 0",
                "HevcProfile = 1",
                "HevcQualityPreset = 5",
                "HevcEnablePreAnalysis = false",
                "HevcColorBitDepth = 8",
                "HevcFrameSize = 2560x1440",
                "HevcFrameRate = 144/1",
                "HevcGOPSize = 144",
                "HevcGOPSPerIDR = 1",
                "HevcHeaderInsertionMode = 2",
                "HevcRateControlMethod = 3",
                "HevcEnforceHRD = true",
                "HevcFillerDataEnable = false",
                "HevcPeakBitrate = 50000000",
                "HevcTargetBitrate = 50000000",
                "HevcVBVBufferSize = 50000000",
                "HevcOutColorProfile = 1",
                "HevcOutColorTransferChar = 1",
                "HevcOutColorPrimaries = 1",
                "HevcInColorProfile = 1",
                "HevcInColorTransferChar = 1",
                "HevcInColorPrimaries = 1",
                "HevcQueryTimeout = 6",
            ]
        );
    }

    #[test]
    fn h264_quality_sets_its_quantisers_and_aligns_the_headers_to_the_idr_period() {
        let config = config(VideoCodec::H264, InputFormat::Nv12, RateControl::Quality(23));
        let lines = lines(&static_properties(&props::H264, &config));
        for expected in [
            "Profile = 100",
            "BPicturesPattern = 0",
            "IDRPeriod = 144",
            "HeaderInsertionSpacing = 144",
            "RateControlMethod = 0",
            "QPI = 23",
            "QPP = 23",
        ] {
            assert!(lines.iter().any(|line| line == expected), "{expected} not in {lines:#?}");
        }
        assert!(!lines.iter().any(|line| line.starts_with("EnforceHRD")), "no HRD without CBR");
        assert!(!lines.iter().any(|line| line.contains("BitDepth")), "H.264 is 8-bit only");
    }

    #[test]
    fn p010_opens_main_10_in_bt2020_with_pq_and_av1_quality_is_four_times_the_setting() {
        let hevc = lines(&static_properties(
            &props::HEVC,
            &config(VideoCodec::Hevc, InputFormat::P010, cbr(50)),
        ));
        for expected in [
            "HevcProfile = 2",
            "HevcColorBitDepth = 10",
            "HevcOutColorProfile = 2",
            "HevcOutColorTransferChar = 16",
            "HevcOutColorPrimaries = 9",
        ] {
            assert!(hevc.iter().any(|line| line == expected), "{expected} not in {hevc:#?}");
        }
        let av1 = lines(&static_properties(
            &props::AV1,
            &config(VideoCodec::Av1, InputFormat::Nv12, RateControl::Quality(40)),
        ));
        for expected in
            ["Av1QIndex_Intra = 160", "Av1HeaderInsertionMode = 2", "Av1AlignmentMode = 3"]
        {
            assert!(av1.iter().any(|line| line == expected), "{expected} not in {av1:#?}");
        }
        assert_eq!(quantiser(VideoCodec::Av1, 63), 252);
        assert_eq!(quantiser(VideoCodec::Av1, 64), 255);
        assert_eq!(quantiser(VideoCodec::Hevc, 30), 30);
    }

    #[test]
    fn a_lower_bitrate_sets_the_target_first_and_a_higher_one_the_peak_first() {
        let plan = |mbps: u32| RatePlan::Cbr { bits_per_second: mbps * 1_000_000 };
        let order = |before, after| {
            lines(&rate_properties(&props::H264, VideoCodec::H264, plan(after), Some(plan(before))))
        };
        assert_eq!(
            order(20, 8),
            ["TargetBitrate = 8000000", "PeakBitrate = 8000000", "VBVBufferSize = 8000000"]
        );
        assert_eq!(
            order(8, 20),
            ["PeakBitrate = 20000000", "TargetBitrate = 20000000", "VBVBufferSize = 20000000"]
        );
    }

    #[test]
    fn a_named_level_sets_the_tier_only_where_the_codec_has_one() {
        let level = StreamLevel { level: 153, tier: 1 };
        assert_eq!(
            lines(&level_properties(&props::HEVC, level)),
            ["HevcProfileLevel = 153", "HevcTier = 1"]
        );
        assert_eq!(
            lines(&level_properties(&props::H264, StreamLevel { level: 51, tier: 0 })),
            ["ProfileLevel = 51"]
        );
        assert_eq!(
            lines(&level_properties(&props::AV1, StreamLevel { level: 13, tier: 0 })),
            ["Av1Level = 13"]
        );
        let other_tier = StreamLevel { level: 13, tier: 1 };
        assert!(keeps_level(VideoCodec::Av1, StreamLevel { level: 13, tier: 0 }, other_tier));
        assert!(!keeps_level(VideoCodec::Hevc, level, StreamLevel { tier: 0, ..level }));
    }

    #[test]
    fn the_query_timeout_is_the_frame_period_in_whole_milliseconds() {
        let at = |fps| {
            let mut c = config(VideoCodec::H264, InputFormat::Nv12, cbr(10));
            c.frame_rate = FrameRate::fps(fps);
            query_timeout_ms(&c)
        };
        assert_eq!([at(144), at(60), at(30), at(1000), at(2000)], [6, 16, 33, 1, 1]);
    }

    /// The HEVC extradata of the research probe (note 3.3; 1280 x 720, level 5.1, high tier):
    /// SPS, PPS, VPS in the property, VPS, SPS, PPS in the stream.
    #[test]
    fn hevc_extradata_is_reordered_to_the_streams_order() {
        let extradata = [
            0x00, 0x00, 0x00, 0x01, 0x42, 0x01, 0x01, 0x21, 0x60, 0x00, 0x00, 0x03, 0x00, 0xb0,
            0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x99, 0xa0, 0x02, 0x80, 0x80, 0x2d, 0x17,
            0x2e, 0x49, 0x0a, 0x56, 0x4b, 0x8f, 0xfc, 0x00, 0x04, 0x00, 0x05, 0xa8, 0x08, 0x08,
            0x08, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x07, 0x98, 0x80, 0x00, 0x00,
            0x00, 0x01, 0x44, 0x01, 0xe0, 0xf5, 0x80, 0x99, 0x20, 0x00, 0x00, 0x00, 0x01, 0x40,
            0x01, 0x0c, 0x01, 0xff, 0xff, 0x21, 0x60, 0x00, 0x00, 0x03, 0x00, 0xb0, 0x00, 0x00,
            0x03, 0x00, 0x00, 0x03, 0x00, 0x99, 0x2c, 0x09,
        ];
        let ordered = stream_order(VideoCodec::Hevc, &extradata);
        let kinds: Vec<u8> = nal::nals(VideoCodec::Hevc, &ordered).map(|n| n.kind).collect();
        assert_eq!(kinds, [nal::HEVC_VPS, nal::HEVC_SPS, nal::HEVC_PPS]);
        assert_eq!(ordered.len(), extradata.len(), "nothing lost or added");
        assert_eq!(nal::parameter_sets(VideoCodec::Hevc, &ordered), ordered, "sets only");
        let level = StreamLevel::of_header(VideoCodec::Hevc, &ordered).unwrap();
        assert_eq!(level, StreamLevel { level: 153, tier: 1 });
        // H.264's property is in the stream's order already.
        let h264 = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x33, 0xac, 0, 0, 0, 1, 0x68, 0xee, 0x3c, 0x80];
        assert_eq!(stream_order(VideoCodec::H264, &h264), h264);
    }

    #[test]
    fn a_codec_is_offered_by_its_alignment_its_formats_and_its_bit_depth_rule() {
        let caps = |p010, alignment| Capabilities {
            widths: 128..=4096,
            heights: 128..=4096,
            p010,
            roi: true,
            query_timeout: true,
            alignment,
        };
        let any = Some([1, 1]);
        assert_eq!(caps(true, any).support(VideoCodec::Hevc), CodecSupport::TenBit);
        assert_eq!(caps(false, any).support(VideoCodec::Hevc), CodecSupport::EightBit);
        assert_eq!(caps(true, any).support(VideoCodec::H264), CodecSupport::EightBit);
        // Regression: the RX 9000's steps of 8 x 2 counted as no AV1 encoder at all.
        let rx9000 = caps(true, Some([8, 2]));
        assert_eq!(rx9000.support(VideoCodec::Av1), CodecSupport::TenBit);
        assert_eq!(caps(true, any).support(VideoCodec::Av1), CodecSupport::TenBit);
        assert_eq!(caps(true, Some([64, 16])).support(VideoCodec::Av1), CodecSupport::No);
        assert_eq!(caps(true, None).support(VideoCodec::Av1), CodecSupport::No);
        let av1 =
            |width| EncoderConfig { width, ..config(VideoCodec::Av1, InputFormat::Nv12, cbr(10)) };
        assert!(check(&rx9000, &av1(2560)).is_ok());
        assert!(matches!(check(&rx9000, &av1(2558)), Err(EncodeError::InvalidConfig(_))));
        assert!(!flag(None) && !flag(Some(0)) && flag(Some(1)));
        let c = config(VideoCodec::H264, InputFormat::Nv12, cbr(10));
        assert!(check(&caps(true, any), &c).is_ok());
        let ayuv = EncoderConfig { format: InputFormat::Ayuv, ..c };
        assert!(matches!(
            check(&caps(true, any), &ayuv),
            Err(EncodeError::FullChromaUnsupported(_))
        ));
        let p010 = EncoderConfig { format: InputFormat::P010, ..c };
        assert!(matches!(check(&caps(true, any), &p010), Err(EncodeError::TenBitUnsupported(_))));
        let large = EncoderConfig { width: 8192, ..c };
        assert!(matches!(
            check(&caps(true, any), &large),
            Err(EncodeError::SizeUnsupported { .. })
        ));
    }
}
