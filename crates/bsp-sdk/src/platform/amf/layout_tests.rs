//! The FFI declarations against the C compiler's view of the vendored AMF headers: every size,
//! field offset, vtable slot offset, constant, property name and interface id in
//! `tests/fixtures/amf_layout.txt` (made by `vendor/amf/layout_probe.c`, see its README) must
//! have a Rust counterpart with the same value, and every fact declared here must be in the
//! fixture. A mismatch lists every difference at once.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::mem::{offset_of, size_of};

use windows::core::PCWSTR;

use super::amf_sys as sys;
use super::props as p;
use super::status::STATUS_NAMES;

const FIXTURE: &str = include_str!("../../../tests/fixtures/amf_layout.txt");

/// `"offset AMFContextVtbl InitDX11"` to `"144"`, and so on for each line kind.
type Facts = BTreeMap<String, String>;

fn insert(facts: &mut Facts, key: String, value: String) {
    match facts.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(value);
        }
        Entry::Occupied(slot) => assert_eq!(slot.get(), &value, "two values for {}", slot.key()),
    }
}

/// The size of a struct and the offsets of its fields or slots, C name first.
macro_rules! layout {
    ($facts:expr, $c:literal => $t:ty { $($cf:ident: $rf:ident),* $(,)? }) => {
        insert($facts, format!("size {}", $c), size_of::<$t>().to_string());
        $(insert(
            $facts,
            format!("offset {} {}", $c, stringify!($cf)),
            offset_of!($t, $rf).to_string(),
        );)*
    };
}

macro_rules! constants {
    ($facts:expr, $($module:ident::$name:ident),* $(,)?) => {
        $(insert($facts, format!("const {}", stringify!($name)), $module::$name.to_string());)*
    };
}

/// Property names, by their C macro's name; the component ids keep the header's spelling.
macro_rules! properties {
    ($facts:expr, $($c:literal => $name:ident),* $(,)?) => {
        $(insert($facts, format!("prop {}", $c), wide(p::$name));)*
    };
    ($facts:expr, $($name:ident),* $(,)?) => {
        $(insert($facts, format!("prop {}", stringify!($name)), wide(p::$name));)*
    };
}

fn wide(name: PCWSTR) -> String {
    // SAFETY: every name is one of `props`' NUL-terminated constants.
    unsafe { name.to_string() }.expect("a UTF-16 property name")
}

fn fixture_facts() -> Facts {
    let mut facts = Facts::new();
    for line in FIXTURE.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key_words = match words.first().copied() {
            Some("size" | "const" | "guid" | "prop") => 2,
            Some("offset") => 3,
            Some("dll" | "export") => words.len(),
            _ => panic!("unknown fixture line: {line}"),
        };
        let (key, value) = words.split_at(key_words.min(words.len()));
        insert(&mut facts, key.join(" "), value.join(" "));
    }
    facts
}

fn struct_facts(f: &mut Facts) {
    layout!(f, "AMFGuid" => sys::AmfGuid {
        data1: data1, data2: data2, data3: data3, data41: data4,
    });
    layout!(f, "AMFSize" => sys::AmfSize { width: width, height: height });
    layout!(f, "AMFRate" => sys::AmfRate { num: num, den: den });
    layout!(f, "AMFVariantStruct" => sys::AmfVariant {});
    let tag = offset_of!(sys::AmfVariant, kind).to_string();
    insert(f, String::from("offset AMFVariantStruct type"), tag);
    // The union's members all start at the union.
    for member in ["int64Value", "boolValue", "pInterface", "sizeValue", "rateValue"] {
        let offset = offset_of!(sys::AmfVariant, value).to_string();
        insert(f, format!("offset AMFVariantStruct {member}"), offset);
    }
}

fn vtable_facts(f: &mut Facts) {
    layout!(f, "AMFInterfaceVtbl" => sys::InterfaceVtbl {
        Release: release, QueryInterface: query_interface,
    });
    layout!(f, "AMFFactoryVtbl" => sys::FactoryVtbl {
        CreateContext: create_context, CreateComponent: create_component,
    });
    layout!(f, "AMFContextVtbl" => sys::ContextVtbl {
        Release: release, QueryInterface: query_interface, Terminate: terminate,
        InitDX11: init_dx11,
        AllocSurface: alloc_surface, CreateSurfaceFromDX11Native: create_surface_from_dx11_native,
    });
    layout!(f, "AMFContext1Vtbl" => sys::Context1Vtbl {
        Release: release, AllocSurfaceEx: alloc_surface_ex,
    });
    layout!(f, "AMFComponentVtbl" => sys::ComponentVtbl {
        Release: release, SetProperty: set_property, GetProperty: get_property, Init: init,
        Terminate: terminate, Drain: drain, SubmitInput: submit_input,
        QueryOutput: query_output, GetCaps: get_caps,
    });
    layout!(f, "AMFCapsVtbl" => sys::CapsVtbl {
        Release: release, GetProperty: get_property, GetInputCaps: get_input_caps,
    });
    layout!(f, "AMFIOCapsVtbl" => sys::IoCapsVtbl {
        Release: release, GetWidthRange: get_width_range, GetHeightRange: get_height_range,
        GetNumOfFormats: get_num_of_formats, GetFormatAt: get_format_at,
    });
    layout!(f, "AMFSurfaceVtbl" => sys::SurfaceVtbl {
        Release: release, SetProperty: set_property, GetMemoryType: get_memory_type,
        Convert: convert, SetPts: set_pts, GetPlaneAt: get_plane_at,
    });
    layout!(f, "AMFPlaneVtbl" => sys::PlaneVtbl { GetNative: get_native, GetHPitch: get_h_pitch });
    layout!(f, "AMFDataVtbl" => sys::DataVtbl {
        Release: release, QueryInterface: query_interface, GetProperty: get_property,
    });
    layout!(f, "AMFBufferVtbl" => sys::BufferVtbl {
        Release: release, GetSize: get_size, GetNative: get_native,
    });
}

fn constant_facts(f: &mut Facts) {
    for (code, name) in STATUS_NAMES.iter().enumerate() {
        insert(f, format!("const {name}"), code.to_string());
    }
    constants!(
        f,
        sys::AMF_FULL_VERSION,
        sys::AMF_VARIANT_BOOL,
        sys::AMF_VARIANT_INT64,
        sys::AMF_VARIANT_SIZE,
        sys::AMF_VARIANT_RATE,
        sys::AMF_VARIANT_INTERFACE,
        sys::AMF_SURFACE_NV12,
        sys::AMF_SURFACE_P010,
        sys::AMF_SURFACE_GRAY32,
        sys::AMF_MEMORY_HOST,
        sys::AMF_SURFACE_USAGE_DEFAULT,
        sys::AMF_SURFACE_USAGE_LINEAR,
        sys::AMF_MEMORY_CPU_DEFAULT,
        sys::AMF_DX11_0,
        p::AMF_VIDEO_ENCODER_USAGE_TRANSCODING,
        p::AMF_VIDEO_ENCODER_PROFILE_HIGH,
        p::AMF_VIDEO_ENCODER_QUALITY_PRESET_BALANCED,
        p::AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CBR,
        p::AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CONSTANT_QP,
        p::AMF_VIDEO_ENCODER_PICTURE_TYPE_IDR,
        p::AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE_IDR,
        p::AMF_VIDEO_ENCODER_HEVC_USAGE_TRANSCODING,
        p::AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN,
        p::AMF_VIDEO_ENCODER_HEVC_PROFILE_MAIN_10,
        p::AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_BALANCED,
        p::AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CBR,
        p::AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CONSTANT_QP,
        p::AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE_IDR_ALIGNED,
        p::AMF_VIDEO_ENCODER_HEVC_PICTURE_TYPE_IDR,
        p::AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE_IDR,
        p::AMF_VIDEO_ENCODER_AV1_USAGE_TRANSCODING,
        p::AMF_VIDEO_ENCODER_AV1_PROFILE_MAIN,
        p::AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_BALANCED,
        p::AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CBR,
        p::AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CONSTANT_QP,
        p::AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE_KEY_FRAME_ALIGNED,
        p::AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE_NO_RESTRICTIONS,
        p::AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE_KEY,
        p::AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE_KEY,
        p::AMF_VIDEO_CONVERTER_COLOR_PROFILE_709,
        p::AMF_VIDEO_CONVERTER_COLOR_PROFILE_2020,
        p::AMF_COLOR_PRIMARIES_BT709,
        p::AMF_COLOR_PRIMARIES_BT2020,
        p::AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709,
        p::AMF_COLOR_TRANSFER_CHARACTERISTIC_SMPTE2084,
        p::AMF_COLOR_BIT_DEPTH_8,
        p::AMF_COLOR_BIT_DEPTH_10,
    );
    for (name, g) in [("AMFBuffer", sys::IID_AMF_BUFFER), ("AMFContext1", sys::IID_AMF_CONTEXT1)] {
        let data4 = u64::from_be_bytes(g.data4);
        let value = format!("{:08x} {:04x} {:04x} {data4:016x}", g.data1, g.data2, g.data3);
        insert(f, format!("guid {name}"), value);
    }
    // The library and its exports, by the literal names `library` loads.
    for line in ["dll amfrt64.dll", "export AMFInit", "export AMFQueryVersion"] {
        insert(f, line.to_owned(), String::new());
    }
}

fn property_facts(f: &mut Facts) {
    properties!(
        f,
        "AMFVideoEncoderVCE_AVC" => AMF_VIDEO_ENCODER_VCE_AVC,
        "AMFVideoEncoder_HEVC" => AMF_VIDEO_ENCODER_HEVC,
        "AMFVideoEncoder_AV1" => AMF_VIDEO_ENCODER_AV1,
    );
    properties!(
        f,
        AMF_VIDEO_ENCODER_USAGE,
        AMF_VIDEO_ENCODER_PROFILE,
        AMF_VIDEO_ENCODER_PROFILE_LEVEL,
        AMF_VIDEO_ENCODER_QUALITY_PRESET,
        AMF_VIDEO_ENCODER_PRE_ANALYSIS_ENABLE,
        AMF_VIDEO_ENCODER_FRAMESIZE,
        AMF_VIDEO_ENCODER_FRAMERATE,
        AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD,
        AMF_VIDEO_ENCODER_TARGET_BITRATE,
        AMF_VIDEO_ENCODER_PEAK_BITRATE,
        AMF_VIDEO_ENCODER_VBV_BUFFER_SIZE,
        AMF_VIDEO_ENCODER_ENFORCE_HRD,
        AMF_VIDEO_ENCODER_FILLER_DATA_ENABLE,
        AMF_VIDEO_ENCODER_QP_I,
        AMF_VIDEO_ENCODER_QP_P,
        AMF_VIDEO_ENCODER_B_PIC_PATTERN,
        AMF_VIDEO_ENCODER_IDR_PERIOD,
        AMF_VIDEO_ENCODER_HEADER_INSERTION_SPACING,
        AMF_VIDEO_ENCODER_QUERY_TIMEOUT,
        AMF_VIDEO_ENCODER_EXTRADATA,
        AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE,
        AMF_VIDEO_ENCODER_INSERT_AUD,
        AMF_VIDEO_ENCODER_FORCE_PICTURE_TYPE,
        AMF_VIDEO_ENCODER_INSERT_SPS,
        AMF_VIDEO_ENCODER_INSERT_PPS,
        AMF_VIDEO_ENCODER_ROI_DATA,
        AMF_VIDEO_ENCODER_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_OUTPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_INPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_CAP_ROI,
        AMF_VIDEO_ENCODER_CAP_QUERY_TIMEOUT_SUPPORT,
    );
    hevc_property_facts(f);
    av1_property_facts(f);
}

fn hevc_property_facts(f: &mut Facts) {
    properties!(
        f,
        AMF_VIDEO_ENCODER_HEVC_USAGE,
        AMF_VIDEO_ENCODER_HEVC_PROFILE,
        AMF_VIDEO_ENCODER_HEVC_PROFILE_LEVEL,
        AMF_VIDEO_ENCODER_HEVC_TIER,
        AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET,
        AMF_VIDEO_ENCODER_HEVC_PRE_ANALYSIS_ENABLE,
        AMF_VIDEO_ENCODER_HEVC_COLOR_BIT_DEPTH,
        AMF_VIDEO_ENCODER_HEVC_FRAMESIZE,
        AMF_VIDEO_ENCODER_HEVC_FRAMERATE,
        AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD,
        AMF_VIDEO_ENCODER_HEVC_TARGET_BITRATE,
        AMF_VIDEO_ENCODER_HEVC_PEAK_BITRATE,
        AMF_VIDEO_ENCODER_HEVC_VBV_BUFFER_SIZE,
        AMF_VIDEO_ENCODER_HEVC_ENFORCE_HRD,
        AMF_VIDEO_ENCODER_HEVC_FILLER_DATA_ENABLE,
        AMF_VIDEO_ENCODER_HEVC_QP_I,
        AMF_VIDEO_ENCODER_HEVC_QP_P,
        AMF_VIDEO_ENCODER_HEVC_GOP_SIZE,
        AMF_VIDEO_ENCODER_HEVC_NUM_GOPS_PER_IDR,
        AMF_VIDEO_ENCODER_HEVC_HEADER_INSERTION_MODE,
        AMF_VIDEO_ENCODER_HEVC_QUERY_TIMEOUT,
        AMF_VIDEO_ENCODER_HEVC_EXTRADATA,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE,
        AMF_VIDEO_ENCODER_HEVC_INSERT_AUD,
        AMF_VIDEO_ENCODER_HEVC_FORCE_PICTURE_TYPE,
        AMF_VIDEO_ENCODER_HEVC_INSERT_HEADER,
        AMF_VIDEO_ENCODER_HEVC_ROI_DATA,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_HEVC_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_HEVC_CAP_ROI,
        AMF_VIDEO_ENCODER_HEVC_CAP_QUERY_TIMEOUT_SUPPORT,
    );
}

fn av1_property_facts(f: &mut Facts) {
    properties!(
        f,
        AMF_VIDEO_ENCODER_AV1_USAGE,
        AMF_VIDEO_ENCODER_AV1_PROFILE,
        AMF_VIDEO_ENCODER_AV1_LEVEL,
        AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET,
        AMF_VIDEO_ENCODER_AV1_PRE_ANALYSIS_ENABLE,
        AMF_VIDEO_ENCODER_AV1_COLOR_BIT_DEPTH,
        AMF_VIDEO_ENCODER_AV1_FRAMESIZE,
        AMF_VIDEO_ENCODER_AV1_FRAMERATE,
        AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD,
        AMF_VIDEO_ENCODER_AV1_TARGET_BITRATE,
        AMF_VIDEO_ENCODER_AV1_PEAK_BITRATE,
        AMF_VIDEO_ENCODER_AV1_VBV_BUFFER_SIZE,
        AMF_VIDEO_ENCODER_AV1_ENFORCE_HRD,
        AMF_VIDEO_ENCODER_AV1_FILLER_DATA,
        AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTRA,
        AMF_VIDEO_ENCODER_AV1_Q_INDEX_INTER,
        AMF_VIDEO_ENCODER_AV1_B_PIC_PATTERN,
        AMF_VIDEO_ENCODER_AV1_GOP_SIZE,
        AMF_VIDEO_ENCODER_AV1_HEADER_INSERTION_MODE,
        AMF_VIDEO_ENCODER_AV1_QUERY_TIMEOUT,
        AMF_VIDEO_ENCODER_AV1_EXTRA_DATA,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_FRAME_TYPE,
        AMF_VIDEO_ENCODER_AV1_FORCE_FRAME_TYPE,
        AMF_VIDEO_ENCODER_AV1_FORCE_INSERT_SEQUENCE_HEADER,
        AMF_VIDEO_ENCODER_AV1_ROI_DATA,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_AV1_OUTPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PROFILE,
        AMF_VIDEO_ENCODER_AV1_INPUT_TRANSFER_CHARACTERISTIC,
        AMF_VIDEO_ENCODER_AV1_INPUT_COLOR_PRIMARIES,
        AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE,
        AMF_VIDEO_ENCODER_AV1_CAP_WIDTH_ALIGNMENT_FACTOR,
        AMF_VIDEO_ENCODER_AV1_CAP_HEIGHT_ALIGNMENT_FACTOR,
    );
}

fn rust_facts() -> Facts {
    let mut facts = Facts::new();
    struct_facts(&mut facts);
    vtable_facts(&mut facts);
    constant_facts(&mut facts);
    property_facts(&mut facts);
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
    for kind in ["size ", "offset ", "const ", "prop ", "guid ", "dll ", "export "] {
        assert!(c.keys().any(|k| k.starts_with(kind)), "no {kind}lines in the fixture");
    }
}
