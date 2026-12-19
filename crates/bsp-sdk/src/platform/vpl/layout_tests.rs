//! The FFI declarations against the C compiler's view of the vendored oneVPL headers: every size,
//! field offset, constant and status code in `tests/fixtures/vpl_layout.txt` (made by
//! `vendor/vpl/layout_probe.c`, see its README) must have a Rust counterpart with the same value,
//! and every fact declared here must be in the fixture. A mismatch lists every difference at once.
//! The headers pack their structures, so this test is what makes the `repr(C)` declarations
//! trustworthy.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::mem::{offset_of, size_of};

use super::status::STATUS_NAMES;
use super::vpl_sys as sys;

const FIXTURE: &str = include_str!("../../../tests/fixtures/vpl_layout.txt");

/// `"offset mfxInfoMFX GopPicSize"` to `"112"`, and so on for each line kind.
type Facts = BTreeMap<String, String>;

fn insert(facts: &mut Facts, key: String, value: String) {
    match facts.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(value);
        }
        Entry::Occupied(slot) => assert_eq!(slot.get(), &value, "two values for {}", slot.key()),
    }
}

/// The size of a struct and the offsets of its fields, C name first.
macro_rules! layout {
    ($facts:expr, $c:literal => $t:ty { $($cf:ident: $($rf:ident).+),* $(,)? }) => {
        insert($facts, format!("size {}", $c), size_of::<$t>().to_string());
        $(insert(
            $facts,
            format!("offset {} {}", $c, stringify!($cf)),
            offset_of!($t, $($rf).+).to_string(),
        );)*
    };
}

macro_rules! constants {
    ($facts:expr, $($name:ident),* $(,)?) => {
        $(insert($facts, format!("const {}", stringify!($name)), sys::$name.to_string());)*
    };
}

fn fixture_facts() -> Facts {
    let mut facts = Facts::new();
    for line in FIXTURE.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key_words = match words.first().copied() {
            Some("size" | "const") => 2,
            Some("offset") => 3,
            Some("dll" | "export") => words.len(),
            _ => panic!("unknown fixture line: {line}"),
        };
        let (key, value) = words.split_at(key_words.min(words.len()));
        insert(&mut facts, key.join(" "), value.join(" "));
    }
    facts
}

fn core_facts(f: &mut Facts) {
    layout!(f, "mfxVersion" => sys::Version { Minor: minor, Major: major });
    layout!(f, "mfxExtBuffer" => sys::ExtBuffer { BufferId: buffer_id, BufferSz: buffer_sz });
    layout!(f, "mfxInitializationParam" => sys::InitializationParam {
        AccelerationMode: acceleration_mode, NumExtParam: num_ext_param, ExtParam: ext_param,
        VendorImplID: vendor_impl_id,
    });
    layout!(f, "mfxFrameId" => sys::FrameId {
        TemporalId: temporal_id, PriorityId: priority_id, DependencyId: dependency_id,
        QualityId: quality_id,
    });
    layout!(f, "mfxHDLPair" => sys::HdlPair { first: first, second: second });
}

fn frame_facts(f: &mut Facts) {
    layout!(f, "mfxFrameInfo" => sys::FrameInfo {
        ChannelId: channel_id, BitDepthLuma: bit_depth_luma, BitDepthChroma: bit_depth_chroma,
        Shift: shift, FrameId: frame_id, FourCC: fourcc, Width: width, Height: height,
        CropX: crop_x, CropY: crop_y, CropW: crop_w, CropH: crop_h,
        FrameRateExtN: frame_rate_ext_n, FrameRateExtD: frame_rate_ext_d,
        AspectRatioW: aspect_ratio_w, AspectRatioH: aspect_ratio_h, PicStruct: pic_struct,
        ChromaFormat: chroma_format,
    });
    layout!(f, "mfxFrameData" => sys::FrameData {
        ExtParam: ext_param, NumExtParam: num_ext_param, MemType: mem_type,
        PitchHigh: pitch_high, TimeStamp: time_stamp, FrameOrder: frame_order, Locked: locked,
        PitchLow: pitch_low, Y: y, UV: uv, V: v, A: a, MemId: mem_id, Corrupted: corrupted,
        DataFlag: data_flag,
    });
    layout!(f, "mfxFrameSurface1" => sys::FrameSurface1 {
        FrameInterface: frame_interface, Version: version, Info: info, Data: data,
    });
    layout!(f, "mfxFrameSurfaceInterface" => sys::FrameSurfaceInterface {
        Context: context, Version: version, AddRef: add_ref, Release: release,
        GetRefCounter: get_ref_counter, Map: map, Unmap: unmap,
        GetNativeHandle: get_native_handle, GetDeviceHandle: get_device_handle,
        Synchronize: synchronize, OnComplete: on_complete, QueryInterface: query_interface,
    });
    layout!(f, "mfxFrameAllocator" => sys::FrameAllocator {
        pthis: pthis, Alloc: alloc, Lock: lock, Unlock: unlock, GetHDL: get_hdl, Free: free,
    });
}

fn encoder_facts(f: &mut Facts) {
    layout!(f, "mfxInfoMFX" => sys::InfoMfx {
        LowPower: low_power, BRCParamMultiplier: brc_param_multiplier, FrameInfo: frame_info,
        CodecId: codec_id, CodecProfile: codec_profile, CodecLevel: codec_level,
        NumThread: num_thread, TargetUsage: target_usage, GopPicSize: gop_pic_size,
        GopRefDist: gop_ref_dist, GopOptFlag: gop_opt_flag, IdrInterval: idr_interval,
        RateControlMethod: rate_control_method, InitialDelayInKB: initial_delay_or_qpi,
        QPI: initial_delay_or_qpi, BufferSizeInKB: buffer_size_in_kb,
        TargetKbps: target_kbps_or_qpp, QPP: target_kbps_or_qpp, MaxKbps: max_kbps_or_qpb,
        QPB: max_kbps_or_qpb, NumSlice: num_slice, NumRefFrame: num_ref_frame,
        EncodedOrder: encoded_order,
    });
    layout!(f, "mfxVideoParam" => sys::VideoParam {
        AllocId: alloc_id, AsyncDepth: async_depth, mfx: mfx, Protected: protected,
        IOPattern: io_pattern, ExtParam: ext_param, NumExtParam: num_ext_param,
    });
    layout!(f, "mfxBitstream" => sys::Bitstream {
        EncryptedData: encrypted_data, ExtParam: ext_param, NumExtParam: num_ext_param,
        CodecId: codec_id, DecodeTimeStamp: decode_time_stamp, TimeStamp: time_stamp, Data: data,
        DataOffset: data_offset, DataLength: data_length, MaxLength: max_length,
        PicStruct: pic_struct, FrameType: frame_type, DataFlag: data_flag,
    });
    layout!(f, "mfxEncodeCtrl" => sys::EncodeCtrl {
        Header: header, MfxNalUnitType: mfx_nal_unit_type, SkipFrame: skip_frame, QP: qp,
        FrameType: frame_type, NumExtParam: num_ext_param, NumPayload: num_payload,
        ExtParam: ext_param, Payload: payload,
    });
}

fn extended_buffer_facts(f: &mut Facts) {
    layout!(f, "mfxExtCodingOption" => sys::ExtCodingOption {
        NalHrdConformance: nal_hrd_conformance, AUDelimiter: au_delimiter,
        EndOfStream: end_of_stream, PicTimingSEI: pic_timing_sei,
        VuiNalHrdParameters: vui_nal_hrd_parameters,
    });
    layout!(f, "mfxExtCodingOptionSPSPPS" => sys::ExtCodingOptionSpsPps {
        SPSBuffer: sps_buffer, PPSBuffer: pps_buffer, SPSBufSize: sps_buf_size,
        PPSBufSize: pps_buf_size, SPSId: sps_id, PPSId: pps_id,
    });
    layout!(f, "mfxExtCodingOptionVPS" => sys::ExtCodingOptionVps {
        VPSBuffer: vps_buffer, VPSBufSize: vps_buf_size, VPSId: vps_id,
    });
    layout!(f, "mfxExtVideoSignalInfo" => sys::ExtVideoSignalInfo {
        VideoFormat: video_format, VideoFullRange: video_full_range,
        ColourDescriptionPresent: colour_description_present, ColourPrimaries: colour_primaries,
        TransferCharacteristics: transfer_characteristics,
        MatrixCoefficients: matrix_coefficients,
    });
    layout!(f, "mfxExtEncoderResetOption" => sys::ExtEncoderResetOption {
        StartNewSequence: start_new_sequence,
    });
    layout!(f, "mfxExtEncoderROI" => sys::ExtEncoderRoi {
        NumROI: num_roi, ROIMode: roi_mode, ROI: roi,
    });
    let rect = offset_of!(sys::ExtEncoderRoi, roi);
    insert(f, String::from("size mfxExtEncoderROI.ROI[0]"), size_of::<sys::RoiRect>().to_string());
    for (c, rust) in [
        ("Left", offset_of!(sys::RoiRect, left)),
        ("Top", offset_of!(sys::RoiRect, top)),
        ("Right", offset_of!(sys::RoiRect, right)),
        ("Bottom", offset_of!(sys::RoiRect, bottom)),
        ("DeltaQP", offset_of!(sys::RoiRect, delta_qp)),
        ("Priority", offset_of!(sys::RoiRect, delta_qp)),
    ] {
        insert(f, format!("offset mfxExtEncoderROI ROI[0].{c}"), (rect + rust).to_string());
    }
    layout!(f, "mfxExtAV1BitstreamParam" => sys::ExtAv1BitstreamParam {
        WriteIVFHeaders: write_ivf_headers,
    });
}

fn constant_facts(f: &mut Facts) {
    for (code, name) in STATUS_NAMES {
        insert(f, format!("const {name}"), code.to_string());
    }
    constants!(
        f,
        MFX_ACCEL_MODE_VIA_D3D11,
        MFX_HANDLE_D3D11_DEVICE,
        MFX_FOURCC_NV12,
        MFX_FOURCC_P010,
        MFX_CODEC_AVC,
        MFX_CODEC_HEVC,
        MFX_CODEC_AV1,
        MFX_EXTBUFF_CODING_OPTION,
        MFX_EXTBUFF_CODING_OPTION_SPSPPS,
        MFX_EXTBUFF_CODING_OPTION_VPS,
        MFX_EXTBUFF_VIDEO_SIGNAL_INFO,
        MFX_EXTBUFF_ENCODER_RESET_OPTION,
        MFX_EXTBUFF_ENCODER_ROI,
        MFX_EXTBUFF_AV1_BITSTREAM_PARAM,
        MFX_PROFILE_AVC_HIGH,
        MFX_PROFILE_HEVC_MAIN,
        MFX_PROFILE_HEVC_MAIN10,
        MFX_PROFILE_AV1_MAIN,
        MFX_TIER_HEVC_HIGH,
        MFX_TARGETUSAGE_BALANCED,
        MFX_RATECONTROL_CBR,
        MFX_RATECONTROL_CQP,
        MFX_GOP_CLOSED,
        MFX_GOP_STRICT,
        MFX_CODINGOPTION_ON,
        MFX_CODINGOPTION_OFF,
        MFX_IOPATTERN_IN_VIDEO_MEMORY,
        MFX_PICSTRUCT_PROGRESSIVE,
        MFX_CHROMAFORMAT_YUV420,
        MFX_FRAMETYPE_I,
        MFX_FRAMETYPE_REF,
        MFX_FRAMETYPE_IDR,
        MFX_ROI_MODE_QP_DELTA,
    );
    // The status constants `vpl_sys` names are the ones of the table.
    for (name, value) in [
        ("MFX_ERR_NONE", sys::MFX_ERR_NONE),
        ("MFX_ERR_UNSUPPORTED", sys::MFX_ERR_UNSUPPORTED),
        ("MFX_ERR_MORE_DATA", sys::MFX_ERR_MORE_DATA),
        ("MFX_ERR_INVALID_VIDEO_PARAM", sys::MFX_ERR_INVALID_VIDEO_PARAM),
        ("MFX_WRN_IN_EXECUTION", sys::MFX_WRN_IN_EXECUTION),
        ("MFX_WRN_DEVICE_BUSY", sys::MFX_WRN_DEVICE_BUSY),
    ] {
        insert(f, format!("const {name}"), value.to_string());
    }
    insert(f, String::from("const ROI_CAPACITY"), sys::MAX_ROI.to_string());
    // The library and its exports, by the literal names `library` loads.
    insert(f, format!("dll {}", super::library::RUNTIME_FILE), String::new());
    for export in [
        "MFXInitialize",
        "MFXClose",
        "MFXQueryVersion",
        "MFXVideoCORE_SetHandle",
        "MFXVideoCORE_SetFrameAllocator",
        "MFXVideoCORE_SyncOperation",
        "MFXVideoENCODE_Query",
        "MFXVideoENCODE_Init",
        "MFXVideoENCODE_Reset",
        "MFXVideoENCODE_Close",
        "MFXVideoENCODE_GetVideoParam",
        "MFXVideoENCODE_EncodeFrameAsync",
    ] {
        insert(f, format!("export {export}"), String::new());
    }
}

/// What the decoder adds: its output formats and flags, the implementation types, its statuses
/// and its exports.
fn decoder_constant_facts(f: &mut Facts) {
    constants!(
        f,
        MFX_FOURCC_AYUV,
        MFX_FOURCC_Y410,
        MFX_IOPATTERN_OUT_SYSTEM_MEMORY,
        MFX_CHROMAFORMAT_YUV444,
        MFX_BITSTREAM_COMPLETE_FRAME,
        MFX_MAP_READ,
        MFX_IMPL_SOFTWARE,
        MFX_IMPL_HARDWARE,
        MFX_IMPL_HARDWARE_ANY,
        MFX_IMPL_HARDWARE2,
        MFX_IMPL_HARDWARE3,
        MFX_IMPL_HARDWARE4,
    );
    for (name, value) in [
        ("MFX_ERR_MORE_SURFACE", sys::MFX_ERR_MORE_SURFACE),
        ("MFX_WRN_VIDEO_PARAM_CHANGED", sys::MFX_WRN_VIDEO_PARAM_CHANGED),
        ("MFX_WRN_PARTIAL_ACCELERATION", sys::MFX_WRN_PARTIAL_ACCELERATION),
    ] {
        insert(f, format!("const {name}"), value.to_string());
    }
    for export in [
        "MFXQueryIMPL",
        "MFXVideoDECODE_DecodeHeader",
        "MFXVideoDECODE_Query",
        "MFXVideoDECODE_Init",
        "MFXVideoDECODE_Reset",
        "MFXVideoDECODE_Close",
        "MFXVideoDECODE_DecodeFrameAsync",
    ] {
        insert(f, format!("export {export}"), String::new());
    }
}

fn rust_facts() -> Facts {
    let mut facts = Facts::new();
    core_facts(&mut facts);
    frame_facts(&mut facts);
    encoder_facts(&mut facts);
    extended_buffer_facts(&mut facts);
    constant_facts(&mut facts);
    decoder_constant_facts(&mut facts);
    facts
}

#[test]
fn ffi_declarations_match_the_vendored_headers() {
    let c = fixture_facts();
    let rust = rust_facts();
    let mut differences = Vec::new();
    for (key, c_value) in &c {
        match rust.get(key) {
            Some(r) if r == c_value => {}
            Some(r) => differences.push(format!("{key}: header {c_value}, Rust {r}")),
            None => differences.push(format!("{key}: in the header fixture, not checked in Rust")),
        }
    }
    for key in rust.keys().filter(|k| !c.contains_key(*k)) {
        differences.push(format!("{key}: declared in Rust, missing from the fixture"));
    }
    assert!(
        differences.is_empty(),
        "{} differences:\n{}",
        differences.len(),
        differences.join("\n")
    );
    // The fixture is not empty or truncated: every kind of line is there.
    for kind in ["size ", "offset ", "const ", "dll ", "export "] {
        assert!(c.keys().any(|k| k.starts_with(kind)), "no {kind}lines in the fixture");
    }
}
