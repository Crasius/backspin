//! The FFI declarations against the C compiler's view of the vendored headers: every size,
//! alignment, field offset and constant in `tests/fixtures/nvdec_layout.txt` (made by
//! `vendor/nvdec/layout_probe.c`, see its README) must have a Rust counterpart with the same
//! value, and every fact declared here must be in the fixture. A mismatch lists every difference
//! at once (bsp-encode's NVENC layout test).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::mem::{align_of, offset_of, size_of};
use std::path::PathBuf;

use super::cuda_sys as cuda;
use super::cuvid_sys as cuvid;

/// `"offset CUVIDPARSERPARAMS pUserData"` to `"40"`, and so on for each line kind.
type Facts = BTreeMap<String, String>;

fn insert(facts: &mut Facts, key: String, value: String) {
    match facts.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(value);
        }
        Entry::Occupied(slot) => assert_eq!(slot.get(), &value, "two values for {}", slot.key()),
    }
}

/// The size and alignment of a type, C name first.
macro_rules! shape {
    ($facts:expr, $c:literal => $t:ty) => {
        insert($facts, format!("size {}", $c), size_of::<$t>().to_string());
        insert($facts, format!("align {}", $c), align_of::<$t>().to_string());
    };
}

/// The shape of a struct and the offsets of its fields, C names first.
macro_rules! layout {
    ($facts:expr, $c:literal => $t:ty { $($cf:ident: $rf:ident),* $(,)? }) => {
        shape!($facts, $c => $t);
        $(insert(
            $facts,
            format!("offset {} {}", $c, stringify!($cf)),
            offset_of!($t, $rf).to_string(),
        );)*
    };
}

macro_rules! constants {
    ($facts:expr, $($c:literal = $value:expr),* $(,)?) => {
        $(insert($facts, format!("const {}", $c), $value.to_string());)*
    };
}

fn fixture_facts() -> Facts {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = PathBuf::from(dir).join("tests/fixtures/nvdec_layout.txt");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut facts = Facts::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key_words = match words.first().copied() {
            Some("size" | "align" | "const") => 2,
            Some("offset") => 3,
            _ => panic!("unknown fixture line: {line}"),
        };
        let (key, value) = words.split_at(key_words.min(words.len()));
        insert(&mut facts, key.join(" "), value.join(" "));
    }
    facts
}

fn cuda_facts(f: &mut Facts) {
    shape!(f, "CUresult" => cuda::CuResult);
    shape!(f, "CUdevice" => cuda::CuDevice);
    shape!(f, "CUdeviceptr" => cuda::CuDevicePtr);
    shape!(f, "CUcontext" => cuda::CuContext);
    shape!(f, "CUstream" => cuda::CuStream);
    shape!(f, "CUarray" => cuda::CuArray);
    shape!(f, "CUgraphicsResource" => cuda::CuGraphicsResource);
    layout!(f, "CUDA_MEMCPY2D" => cuda::CudaMemcpy2d {
        srcXInBytes: src_x_in_bytes, srcY: src_y, srcMemoryType: src_memory_type,
        srcHost: src_host, srcDevice: src_device, srcArray: src_array, srcPitch: src_pitch,
        dstXInBytes: dst_x_in_bytes, dstY: dst_y, dstMemoryType: dst_memory_type,
        dstHost: dst_host, dstDevice: dst_device, dstArray: dst_array, dstPitch: dst_pitch,
        WidthInBytes: width_in_bytes, Height: height,
    });
    constants!(
        f,
        "CUDA_SUCCESS" = cuda::CUDA_SUCCESS,
        "CU_CTX_SCHED_BLOCKING_SYNC" = cuda::CU_CTX_SCHED_BLOCKING_SYNC,
        "CU_MEMORYTYPE_HOST" = cuda::CU_MEMORYTYPE_HOST,
        "CU_MEMORYTYPE_DEVICE" = cuda::CU_MEMORYTYPE_DEVICE,
        "CU_MEMORYTYPE_ARRAY" = cuda::CU_MEMORYTYPE_ARRAY,
        "CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD" = cuda::CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD,
        "CU_GL_DEVICE_LIST_ALL" = cuda::CU_GL_DEVICE_LIST_ALL,
        "CU_STREAM_NON_BLOCKING" = cuda::CU_STREAM_NON_BLOCKING,
    );
}

fn decoder_facts(f: &mut Facts) {
    layout!(f, "CUVIDDECODECAPS" => cuvid::CuvidDecodeCaps {
        eCodecType: codec_type, eChromaFormat: chroma_format, nBitDepthMinus8: bit_depth_minus8,
        reserved1: _reserved1, bIsSupported: is_supported, nNumNVDECs: _num_nvdecs,
        nOutputFormatMask: output_format_mask, nMaxWidth: max_width, nMaxHeight: max_height,
        nMaxMBCount: max_mb_count, nMinWidth: min_width, nMinHeight: min_height,
        bIsHistogramSupported: _is_histogram_supported, nCounterBitDepth: _counter_bit_depth,
        nMaxHistogramBins: _max_histogram_bins,
        bIsDecodeStatsSupported: _is_decode_stats_supported, reserved4: _reserved4,
        reserved3: _reserved3,
    });
    layout!(f, "CUVIDDECODECREATEINFO" => cuvid::CuvidDecodeCreateInfo {
        ulWidth: width, ulHeight: height, ulNumDecodeSurfaces: num_decode_surfaces,
        CodecType: codec_type, ChromaFormat: chroma_format, ulCreationFlags: creation_flags,
        bitDepthMinus8: bit_depth_minus8, ulIntraDecodeOnly: _intra_decode_only,
        ulMaxWidth: max_width, ulMaxHeight: max_height, Reserved1: _reserved1,
        display_area: display_area, OutputFormat: output_format,
        DeinterlaceMode: deinterlace_mode, ulTargetWidth: target_width,
        ulTargetHeight: target_height, ulNumOutputSurfaces: num_output_surfaces,
        vidLock: _vid_lock, target_rect: _target_rect, enableHistogram: _enable_histogram,
        enableDecodeFeatures: _enable_decode_features, Reserved2: _reserved2,
    });
    shape!(f, "CUVIDPICPARAMS" => cuvid::CuvidPicParams);
    layout!(f, "CUVIDPROCPARAMS" => cuvid::CuvidProcParams {
        progressive_frame: progressive_frame, second_field: _second_field,
        top_field_first: _top_field_first, unpaired_field: _unpaired_field,
        reserved_flags: _reserved_flags, reserved_zero: _reserved_zero,
        raw_input_dptr: _raw_input_dptr, raw_input_pitch: _raw_input_pitch,
        raw_input_format: _raw_input_format, raw_output_dptr: _raw_output_dptr,
        raw_output_pitch: _raw_output_pitch, Reserved1: _reserved1, output_stream: output_stream,
        Reserved: _reserved, histogram_dptr: _histogram_dptr, pCuvidProcExt: _cuvid_proc_ext,
    });
    constants!(
        f,
        "cudaVideoCodec_H264" = cuvid::CUDA_VIDEO_CODEC_H264,
        "cudaVideoCodec_HEVC" = cuvid::CUDA_VIDEO_CODEC_HEVC,
        "cudaVideoCodec_AV1" = cuvid::CUDA_VIDEO_CODEC_AV1,
        "cudaVideoChromaFormat_420" = cuvid::CUDA_VIDEO_CHROMA_FORMAT_420,
        "cudaVideoChromaFormat_444" = cuvid::CUDA_VIDEO_CHROMA_FORMAT_444,
        "cudaVideoSurfaceFormat_NV12" = cuvid::CUDA_VIDEO_SURFACE_FORMAT_NV12,
        "cudaVideoSurfaceFormat_P016" = cuvid::CUDA_VIDEO_SURFACE_FORMAT_P016,
        "cudaVideoSurfaceFormat_YUV444" = cuvid::CUDA_VIDEO_SURFACE_FORMAT_YUV444,
        "cudaVideoSurfaceFormat_YUV444_16Bit" = cuvid::CUDA_VIDEO_SURFACE_FORMAT_YUV444_16BIT,
        "cudaVideoDeinterlaceMode_Weave" = cuvid::CUDA_VIDEO_DEINTERLACE_MODE_WEAVE,
        "cudaVideoCreate_PreferCUVID" = cuvid::CUDA_VIDEO_CREATE_PREFER_CUVID,
    );
}

fn parser_facts(f: &mut Facts) {
    layout!(f, "CUVIDEOFORMAT" => cuvid::CuVideoFormat {
        codec: codec, frame_rate: _frame_rate, progressive_sequence: progressive_sequence,
        bit_depth_luma_minus8: bit_depth_luma_minus8,
        bit_depth_chroma_minus8: bit_depth_chroma_minus8,
        min_num_decode_surfaces: min_num_decode_surfaces, coded_width: coded_width,
        coded_height: coded_height, display_area: display_area, chroma_format: chroma_format,
        bitrate: _bitrate, display_aspect_ratio: _display_aspect_ratio,
        video_signal_description: _video_signal_description,
        seqhdr_data_length: seqhdr_data_length,
    });
    layout!(f, "CUVIDEOFORMATEX" => cuvid::CuVideoFormatEx {
        format: format, raw_seqhdr_data: raw_seqhdr_data,
    });
    layout!(f, "CUVIDSOURCEDATAPACKET" => cuvid::CuvidSourceDataPacket {
        flags: flags, payload_size: payload_size, payload: payload, timestamp: timestamp,
    });
    layout!(f, "CUVIDPARSERDISPINFO" => cuvid::CuvidParserDispInfo {
        picture_index: picture_index, progressive_frame: _progressive_frame,
        top_field_first: _top_field_first, repeat_first_field: _repeat_first_field,
        timestamp: timestamp,
    });
    layout!(f, "CUVIDPARSERPARAMS" => cuvid::CuvidParserParams {
        CodecType: codec_type, ulMaxNumDecodeSurfaces: max_num_decode_surfaces,
        ulClockRate: clock_rate, ulErrorThreshold: error_threshold,
        ulMaxDisplayDelay: max_display_delay, uReserved1: _reserved1, pUserData: user_data,
        pfnSequenceCallback: sequence_callback, pfnDecodePicture: decode_picture,
        pfnDisplayPicture: display_picture, pfnGetOperatingPoint: _get_operating_point,
        pfnGetSEIMsg: _get_sei_msg, pvReserved2: _reserved2, pExtVideoInfo: ext_video_info,
    });
    constants!(
        f,
        "CUVID_PKT_TIMESTAMP" = cuvid::CUVID_PKT_TIMESTAMP,
        "CUVID_PKT_ENDOFPICTURE" = cuvid::CUVID_PKT_ENDOFPICTURE,
    );
}

fn rust_facts() -> Facts {
    let mut facts = Facts::new();
    cuda_facts(&mut facts);
    decoder_facts(&mut facts);
    parser_facts(&mut facts);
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
    for kind in ["size ", "align ", "offset ", "const "] {
        assert!(c.keys().any(|k| k.starts_with(kind)), "no {kind}lines in the fixture");
    }
}
