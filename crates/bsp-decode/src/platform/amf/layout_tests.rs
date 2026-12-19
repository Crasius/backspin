//! The decoder's own AMF declarations (`sys`) against the C compiler's view of the vendored
//! headers: every size, vtable slot offset, constant, property name and interface id in
//! `tests/amf/amf_decoder_layout.txt` (made by `tests/amf/layout_probe.c`, whose head says how)
//! must have a Rust counterpart with the same value, and every fact declared here must be in the
//! fixture. A mismatch lists every difference at once (bsp-sdk's AMF layout test).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt::Write as _;
use std::mem::{offset_of, size_of};

use windows::core::PCWSTR;

use super::sys;

const FIXTURE: &str = include_str!("../../../tests/amf/amf_decoder_layout.txt");

/// `"offset AMFContextVtbl AllocBuffer"` to `"344"`, and so on for each line kind.
type Facts = BTreeMap<String, String>;

fn insert(facts: &mut Facts, key: String, value: String) {
    match facts.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(value);
        }
        Entry::Occupied(slot) => assert_eq!(slot.get(), &value, "two values for {}", slot.key()),
    }
}

/// The size of a vtable and the offsets of its slots, C names first.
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
    ($facts:expr, $($name:ident),* $(,)?) => {
        $(insert($facts, format!("const {}", stringify!($name)), sys::$name.to_string());)*
    };
}

fn wide(name: PCWSTR) -> String {
    #[expect(unsafe_code, reason = "reads a NUL-terminated constant of `sys`")]
    // SAFETY: every name is one of `sys`' NUL-terminated constants.
    let text = unsafe { name.to_string() };
    text.expect("a UTF-16 property name")
}

fn fixture_facts() -> Facts {
    let mut facts = Facts::new();
    for line in FIXTURE.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key_words = match words.first().copied() {
            Some("size" | "const" | "guid" | "prop") => 2,
            Some("offset") => 3,
            _ => panic!("unknown fixture line: {line}"),
        };
        let (key, value) = words.split_at(key_words.min(words.len()));
        insert(&mut facts, key.join(" "), value.join(" "));
    }
    facts
}

fn rust_facts() -> Facts {
    let f = &mut Facts::new();
    layout!(f, "AMFContextVtbl" => sys::ContextVtbl {
        Release: release, Terminate: terminate, InitDX11: init_dx11, AllocBuffer: alloc_buffer,
    });
    layout!(f, "AMFComponentVtbl" => sys::ComponentVtbl {
        Release: release, SetProperty: set_property, Init: init, Terminate: terminate,
        Drain: drain, Flush: flush, SubmitInput: submit_input, QueryOutput: query_output,
        GetCaps: get_caps,
    });
    layout!(f, "AMFCapsVtbl" => sys::CapsVtbl {
        Release: release, GetAccelerationType: get_acceleration_type,
        GetInputCaps: get_input_caps, GetOutputCaps: get_output_caps,
    });
    layout!(f, "AMFIOCapsVtbl" => sys::IoCapsVtbl {
        Release: release, GetWidthRange: get_width_range, GetHeightRange: get_height_range,
        GetNumOfFormats: get_num_of_formats, GetFormatAt: get_format_at,
    });
    layout!(f, "AMFDataVtbl" => sys::DataVtbl {
        Release: release, QueryInterface: query_interface,
    });
    layout!(f, "AMFBufferVtbl" => sys::BufferVtbl {
        Release: release, SetPts: set_pts, GetSize: get_size, GetNative: get_native,
    });
    layout!(f, "AMFSurfaceVtbl" => sys::SurfaceVtbl {
        Release: release, GetMemoryType: get_memory_type, Convert: convert, GetPts: get_pts,
        GetFormat: get_format, GetPlanesCount: get_planes_count, GetPlaneAt: get_plane_at,
    });
    layout!(f, "AMFPlaneVtbl" => sys::PlaneVtbl {
        GetNative: get_native, GetPixelSizeInBytes: get_pixel_size_in_bytes,
        GetOffsetX: get_offset_x, GetOffsetY: get_offset_y, GetWidth: get_width,
        GetHeight: get_height, GetHPitch: get_h_pitch,
    });
    constants!(
        f,
        AMF_NOT_FOUND,
        AMF_RESOLUTION_CHANGED,
        AMF_INVALID_RESOLUTION,
        AMF_SURFACE_FORMAT_NOT_SUPPORTED,
        AMF_DECODER_NOT_PRESENT,
        AMF_DECODER_NO_FREE_SURFACES,
        AMF_ACCEL_HARDWARE,
        AMF_SURFACE_AYUV,
        AMF_SURFACE_Y410,
        AMF_VIDEO_DECODER_MODE_REGULAR,
        AMF_VIDEO_DECODER_MODE_LOW_LATENCY,
        AMF_TS_DECODE,
    );
    for (c, name) in [
        ("AMFVideoDecoderUVD_H264_AVC", sys::AMF_VIDEO_DECODER_UVD_H264_AVC),
        ("AMFVideoDecoderHW_H265_HEVC", sys::AMF_VIDEO_DECODER_HW_H265_HEVC),
        ("AMFVideoDecoderHW_AV1", sys::AMF_VIDEO_DECODER_HW_AV1),
        ("AMF_TIMESTAMP_MODE", sys::AMF_TIMESTAMP_MODE),
        ("AMF_VIDEO_DECODER_REORDER_MODE", sys::AMF_VIDEO_DECODER_REORDER_MODE),
        ("AMF_VIDEO_DECODER_SURFACE_CPU", sys::AMF_VIDEO_DECODER_SURFACE_CPU),
    ] {
        insert(f, format!("prop {c}"), wide(name));
    }
    let g = sys::IID_AMF_SURFACE;
    let mut guid = format!("{:08x} {:04x} {:04x} ", g.data1, g.data2, g.data3);
    for byte in g.data4 {
        write!(guid, "{byte:02x}").expect("writing to a String");
    }
    insert(f, "guid AMFSurface".to_owned(), guid);
    std::mem::take(f)
}

#[test]
fn decoder_declarations_match_the_vendored_headers() {
    let (c, rust) = (fixture_facts(), rust_facts());
    let mut differences = Vec::new();
    for (key, value) in &rust {
        match c.get(key) {
            Some(expected) if expected == value => {}
            Some(expected) => differences.push(format!("{key}: Rust {value}, C {expected}")),
            None => differences.push(format!("{key}: not in the fixture")),
        }
    }
    differences.extend(
        c.keys()
            .filter(|key| !rust.contains_key(*key))
            .map(|key| format!("{key}: in the fixture, not declared")),
    );
    assert!(differences.is_empty(), "layout differences:\n{}", differences.join("\n"));
}
