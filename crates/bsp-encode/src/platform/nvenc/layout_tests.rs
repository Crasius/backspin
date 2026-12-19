//! The FFI declarations against the C compiler's view of the vendored header: every size, field
//! offset, bit-field position, constant and GUID in `tests/fixtures/nvenc_layout.txt` (made by
//! `vendor/nvenc/layout_probe.c`, see its README) must have a Rust counterpart with the same
//! value, and every fact declared here must be in the fixture. A mismatch lists every
//! difference at once.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::mem::{offset_of, size_of};

use super::nvenc_sys as sys;
use super::nvenc_sys_config as cfg;
use super::nvenc_sys_io as io;
use super::status::STATUS_NAMES;

const FIXTURE: &str = include_str!("../../../tests/fixtures/nvenc_layout.txt");

/// `"offset NV_ENC_CAPS_PARAM capsToQuery"` to `"4"`, and so on for each line kind.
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
    ($facts:expr, $c:literal => $t:ty { $($cf:ident: $rf:ident),* $(,)? }) => {
        insert($facts, format!("size {}", $c), size_of::<$t>().to_string());
        $(insert(
            $facts,
            format!("offset {} {}", $c, stringify!($cf)),
            offset_of!($t, $rf).to_string(),
        );)*
    };
}

/// A bit field: the offset of the `u32` word Rust declares for it and the lowest bit of its mask.
fn bit(facts: &mut Facts, c: &str, field: &str, word_offset: usize, mask: u32) {
    insert(facts, format!("bit {c} {field}"), format!("{word_offset} {}", mask.trailing_zeros()));
}

macro_rules! constants {
    ($facts:expr, $($module:ident::$name:ident),* $(,)?) => {
        $(insert($facts, format!("const {}", stringify!($name)), $module::$name.to_string());)*
    };
}

fn guid(facts: &mut Facts, name: &str, g: sys::Guid) {
    let data4 = u64::from_be_bytes(g.data4);
    let value = format!("{:08x} {:04x} {:04x} {data4:016x}", g.data1, g.data2, g.data3);
    insert(facts, format!("guid {name}"), value);
}

fn fixture_facts() -> Facts {
    let mut facts = Facts::new();
    for line in FIXTURE.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key_words = match words.first().copied() {
            Some("size" | "const" | "guid") => 2,
            Some("offset" | "bit") => 3,
            _ => panic!("unknown fixture line: {line}"),
        };
        let (key, value) = words.split_at(key_words.min(words.len()));
        insert(&mut facts, key.join(" "), value.join(" "));
    }
    facts
}

fn session_facts(f: &mut Facts) {
    layout!(f, "GUID" => sys::Guid { Data1: data1, Data2: data2, Data3: data3, Data4: data4 });
    layout!(f, "NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS" => sys::NvEncOpenEncodeSessionExParams {
        version: version, deviceType: device_type, device: device, reserved: _reserved,
        apiVersion: api_version, reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_CAPS_PARAM" => sys::NvEncCapsParam {
        version: version, capsToQuery: caps_to_query, reserved: _reserved,
    });
    layout!(f, "NV_ENC_EVENT_PARAMS" => sys::NvEncEventParams {
        version: version, reserved: _reserved, completionEvent: completion_event,
        reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_SEQUENCE_PARAM_PAYLOAD" => sys::NvEncSequenceParamPayload {
        version: version, inBufferSize: in_buffer_size, spsId: sps_id, ppsId: pps_id,
        spsppsBuffer: spspps_buffer, outSPSPPSPayloadSize: out_spspps_payload_size,
        reserved: _reserved, reserved2: _reserved2,
    });
}

fn function_list_facts(f: &mut Facts) {
    layout!(f, "NV_ENCODE_API_FUNCTION_LIST" => sys::NvEncodeApiFunctionList {
        version: version, reserved: _reserved,
        nvEncOpenEncodeSession: _nv_enc_open_encode_session,
        nvEncGetEncodeGUIDCount: nv_enc_get_encode_guid_count,
        nvEncGetEncodeProfileGUIDCount: _nv_enc_get_encode_profile_guid_count,
        nvEncGetEncodeProfileGUIDs: _nv_enc_get_encode_profile_guids,
        nvEncGetEncodeGUIDs: nv_enc_get_encode_guids,
        nvEncGetInputFormatCount: _nv_enc_get_input_format_count,
        nvEncGetInputFormats: _nv_enc_get_input_formats,
        nvEncGetEncodeCaps: nv_enc_get_encode_caps,
        nvEncGetEncodePresetCount: _nv_enc_get_encode_preset_count,
        nvEncGetEncodePresetGUIDs: _nv_enc_get_encode_preset_guids,
        nvEncGetEncodePresetConfig: _nv_enc_get_encode_preset_config,
        nvEncInitializeEncoder: nv_enc_initialize_encoder,
        nvEncCreateInputBuffer: _nv_enc_create_input_buffer,
        nvEncDestroyInputBuffer: _nv_enc_destroy_input_buffer,
        nvEncCreateBitstreamBuffer: nv_enc_create_bitstream_buffer,
        nvEncDestroyBitstreamBuffer: nv_enc_destroy_bitstream_buffer,
        nvEncEncodePicture: nv_enc_encode_picture,
        nvEncLockBitstream: nv_enc_lock_bitstream,
        nvEncUnlockBitstream: nv_enc_unlock_bitstream,
        nvEncLockInputBuffer: _nv_enc_lock_input_buffer,
        nvEncUnlockInputBuffer: _nv_enc_unlock_input_buffer,
        nvEncGetEncodeStats: _nv_enc_get_encode_stats,
        nvEncGetSequenceParams: nv_enc_get_sequence_params,
        nvEncRegisterAsyncEvent: nv_enc_register_async_event,
        nvEncUnregisterAsyncEvent: nv_enc_unregister_async_event,
        nvEncMapInputResource: nv_enc_map_input_resource,
        nvEncUnmapInputResource: nv_enc_unmap_input_resource,
        nvEncDestroyEncoder: nv_enc_destroy_encoder,
        nvEncInvalidateRefFrames: _nv_enc_invalidate_ref_frames,
        nvEncOpenEncodeSessionEx: nv_enc_open_encode_session_ex,
        nvEncRegisterResource: nv_enc_register_resource,
        nvEncUnregisterResource: nv_enc_unregister_resource,
        nvEncReconfigureEncoder: nv_enc_reconfigure_encoder,
        reserved1: _reserved1,
        nvEncCreateMVBuffer: _nv_enc_create_mv_buffer,
        nvEncDestroyMVBuffer: _nv_enc_destroy_mv_buffer,
        nvEncRunMotionEstimationOnly: _nv_enc_run_motion_estimation_only,
        nvEncGetLastErrorString: nv_enc_get_last_error_string,
        nvEncSetIOCudaStreams: _nv_enc_set_io_cuda_streams,
        nvEncGetEncodePresetConfigEx: nv_enc_get_encode_preset_config_ex,
        nvEncGetSequenceParamEx: _nv_enc_get_sequence_param_ex,
        nvEncRestoreEncoderState: _nv_enc_restore_encoder_state,
        nvEncLookaheadPicture: _nv_enc_lookahead_picture,
        reserved2: _reserved2,
    });
}

fn rate_control_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_QP" => cfg::NvEncQp {
        qpInterP: _inter_p, qpInterB: _inter_b, qpIntra: _intra,
    });
    layout!(f, "NV_ENC_RC_PARAMS" => cfg::NvEncRcParams {
        version: _version, rateControlMode: rate_control_mode, constQP: _const_qp,
        averageBitRate: average_bit_rate, maxBitRate: max_bit_rate,
        vbvBufferSize: _vbv_buffer_size, vbvInitialDelay: _vbv_initial_delay,
        minQP: _min_qp, maxQP: _max_qp, initialRCQP: _initial_rc_qp,
        temporallayerIdxMask: _temporal_layer_idx_mask, temporalLayerQP: _temporal_layer_qp,
        targetQuality: target_quality, targetQualityLSB: target_quality_lsb,
        lookaheadDepth: lookahead_depth, lowDelayKeyFrameScale: _low_delay_key_frame_scale,
        yDcQPIndexOffset: _y_dc_qp_index_offset, uDcQPIndexOffset: _u_dc_qp_index_offset,
        vDcQPIndexOffset: _v_dc_qp_index_offset, qpMapMode: qp_map_mode,
        multiPass: _multi_pass, alphaLayerBitrateRatio: _alpha_layer_bitrate_ratio,
        cbQPIndexOffset: _cb_qp_index_offset, crQPIndexOffset: _cr_qp_index_offset,
        reserved2: _reserved2, lookaheadLevel: lookahead_level,
        viewBitrateRatios: _view_bitrate_ratios, reserved3: _reserved3, reserved1: _reserved1,
    });
    let rc = "NV_ENC_RC_PARAMS";
    let word = offset_of!(cfg::NvEncRcParams, flags);
    bit(f, rc, "enableMinQP", word, 1 << 0);
    bit(f, rc, "enableLookahead", word, cfg::BSP_ENABLE_LOOKAHEAD);
    bit(f, rc, "enableExtLookahead", word, cfg::BSP_ENABLE_EXT_LOOKAHEAD);
}

fn av1_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_CONFIG_AV1" => cfg::NvEncConfigAv1 {
        level: level, tier: tier, minPartSize: _min_part_size, maxPartSize: _max_part_size,
        idrPeriod: idr_period, intraRefreshPeriod: _intra_refresh_period,
        intraRefreshCnt: _intra_refresh_cnt, maxNumRefFramesInDPB: _max_num_ref_frames_in_dpb,
        numTileColumns: _num_tile_columns, numTileRows: _num_tile_rows, reserved2: _reserved2,
        tileWidths: _tile_widths, tileHeights: _tile_heights,
        maxTemporalLayersMinus1: _max_temporal_layers_minus1, colorPrimaries: color_primaries,
        transferCharacteristics: transfer_characteristics,
        matrixCoefficients: matrix_coefficients, colorRange: color_range,
        chromaSamplePosition: _chroma_sample_position, useBFramesAsRef: use_b_frames_as_ref,
        filmGrainParams: _film_grain_params, numFwdRefs: _num_fwd_refs,
        numBwdRefs: _num_bwd_refs, outputBitDepth: output_bit_depth,
        inputBitDepth: input_bit_depth, ltrNumFrames: _ltr_num_frames,
        numTemporalLayers: _num_temporal_layers, tfLevel: _tf_level,
        reserved1: _reserved1, reserved3: _reserved3,
    });
    let av1 = "NV_ENC_CONFIG_AV1";
    let word = offset_of!(cfg::NvEncConfigAv1, flags);
    bit(f, av1, "outputAnnexBFormat", word, cfg::AV1_OUTPUT_ANNEXB_FORMAT);
    bit(f, av1, "disableSeqHdr", word, cfg::AV1_DISABLE_SEQ_HDR);
    bit(f, av1, "repeatSeqHdr", word, cfg::AV1_REPEAT_SEQ_HDR);
    bit(f, av1, "enableIntraRefresh", word, cfg::AV1_ENABLE_INTRA_REFRESH);
    bit(f, av1, "chromaFormatIDC", word, cfg::AV1_CHROMA_FORMAT_IDC_MASK);
    bit(f, av1, "enableLTR", word, cfg::AV1_ENABLE_LTR);
    layout!(f, "NV_ENC_CODEC_CONFIG" => cfg::NvEncCodecConfig {
        h264Config: h264_config, hevcConfig: hevc_config, av1Config: av1_config,
        reserved: _reserved,
    });
}

fn nal_codec_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_CONFIG_H264_VUI_PARAMETERS" => cfg::NvEncConfigVui {
        overscanInfoPresentFlag: _overscan_info_present_flag, overscanInfo: _overscan_info,
        videoSignalTypePresentFlag: video_signal_type_present_flag, videoFormat: video_format,
        videoFullRangeFlag: video_full_range_flag,
        colourDescriptionPresentFlag: colour_description_present_flag,
        colourPrimaries: colour_primaries, transferCharacteristics: transfer_characteristics,
        colourMatrix: colour_matrix, chromaSampleLocationFlag: _chroma_sample_location_flag,
        chromaSampleLocationTop: _chroma_sample_location_top,
        chromaSampleLocationBot: _chroma_sample_location_bot,
        bitstreamRestrictionFlag: _bitstream_restriction_flag,
        timingInfoPresentFlag: _timing_info_present_flag, numUnitInTicks: _num_unit_in_ticks,
        timeScale: _time_scale, reserved: _reserved,
    });
    layout!(f, "NV_ENC_CONFIG_H264" => cfg::NvEncConfigH264 {
        level: level, idrPeriod: idr_period,
        separateColourPlaneFlag: _separate_colour_plane_flag,
        disableDeblockingFilterIDC: _disable_deblocking_filter_idc,
        numTemporalLayers: _num_temporal_layers, spsId: _sps_id, ppsId: _pps_id,
        adaptiveTransformMode: _adaptive_transform_mode, fmoMode: _fmo_mode,
        bdirectMode: _bdirect_mode, entropyCodingMode: _entropy_coding_mode,
        stereoMode: _stereo_mode, intraRefreshPeriod: _intra_refresh_period,
        intraRefreshCnt: _intra_refresh_cnt, maxNumRefFrames: _max_num_ref_frames,
        sliceMode: slice_mode, sliceModeData: slice_mode_data, h264VUIParameters: vui,
        ltrNumFrames: _ltr_num_frames, ltrTrustMode: _ltr_trust_mode,
        chromaFormatIDC: chroma_format_idc, maxTemporalLayers: _max_temporal_layers,
        useBFramesAsRef: use_b_frames_as_ref, numRefL0: _num_ref_l0, numRefL1: _num_ref_l1,
        outputBitDepth: output_bit_depth, inputBitDepth: input_bit_depth, tfLevel: _tf_level,
        reserved1: _reserved1, reserved2: _reserved2,
    });
    let h264 = "NV_ENC_CONFIG_H264";
    let word = offset_of!(cfg::NvEncConfigH264, flags);
    bit(f, h264, "enableTemporalSVC", word, cfg::H264_ENABLE_TEMPORAL_SVC);
    bit(f, h264, "hierarchicalPFrames", word, cfg::H264_HIERARCHICAL_P_FRAMES);
    bit(f, h264, "hierarchicalBFrames", word, cfg::H264_HIERARCHICAL_B_FRAMES);
    bit(f, h264, "outputBufferingPeriodSEI", word, cfg::H264_OUTPUT_BUFFERING_PERIOD_SEI);
    bit(f, h264, "outputPictureTimingSEI", word, cfg::H264_OUTPUT_PICTURE_TIMING_SEI);
    bit(f, h264, "outputAUD", word, cfg::H264_OUTPUT_AUD);
    bit(f, h264, "disableSPSPPS", word, cfg::H264_DISABLE_SPSPPS);
    bit(f, h264, "enableIntraRefresh", word, cfg::H264_ENABLE_INTRA_REFRESH);
    bit(f, h264, "repeatSPSPPS", word, cfg::H264_REPEAT_SPSPPS);
    bit(f, h264, "enableLTR", word, cfg::H264_ENABLE_LTR);
    bit(f, h264, "enableFillerDataInsertion", word, cfg::H264_ENABLE_FILLER_DATA_INSERTION);
    layout!(f, "NV_ENC_CONFIG_HEVC" => cfg::NvEncConfigHevc {
        level: level, tier: tier, minCUSize: _min_cu_size, maxCUSize: _max_cu_size,
        idrPeriod: idr_period, intraRefreshPeriod: _intra_refresh_period,
        intraRefreshCnt: _intra_refresh_cnt, maxNumRefFramesInDPB: _max_num_ref_frames_in_dpb,
        ltrNumFrames: _ltr_num_frames, vpsId: _vps_id, spsId: _sps_id, ppsId: _pps_id,
        sliceMode: slice_mode, sliceModeData: slice_mode_data,
        maxTemporalLayersMinus1: _max_temporal_layers_minus1, hevcVUIParameters: vui,
        ltrTrustMode: _ltr_trust_mode, useBFramesAsRef: use_b_frames_as_ref,
        numRefL0: _num_ref_l0, numRefL1: _num_ref_l1, tfLevel: _tf_level,
        disableDeblockingFilterIDC: _disable_deblocking_filter_idc,
        outputBitDepth: output_bit_depth, inputBitDepth: input_bit_depth,
        numTemporalLayers: _num_temporal_layers, numViews: _num_views, reserved1: _reserved1,
        reserved2: _reserved2,
    });
    let hevc = "NV_ENC_CONFIG_HEVC";
    let word = offset_of!(cfg::NvEncConfigHevc, flags);
    bit(f, hevc, "outputBufferingPeriodSEI", word, cfg::HEVC_OUTPUT_BUFFERING_PERIOD_SEI);
    bit(f, hevc, "outputPictureTimingSEI", word, cfg::HEVC_OUTPUT_PICTURE_TIMING_SEI);
    bit(f, hevc, "outputAUD", word, cfg::HEVC_OUTPUT_AUD);
    bit(f, hevc, "enableLTR", word, cfg::HEVC_ENABLE_LTR);
    bit(f, hevc, "disableSPSPPS", word, cfg::HEVC_DISABLE_SPSPPS);
    bit(f, hevc, "repeatSPSPPS", word, cfg::HEVC_REPEAT_SPSPPS);
    bit(f, hevc, "enableIntraRefresh", word, cfg::HEVC_ENABLE_INTRA_REFRESH);
    bit(f, hevc, "chromaFormatIDC", word, cfg::HEVC_CHROMA_FORMAT_IDC_MASK);
    bit(f, hevc, "enableFillerDataInsertion", word, cfg::HEVC_ENABLE_FILLER_DATA_INSERTION);
    bit(f, hevc, "enableAlphaLayerEncoding", word, cfg::HEVC_ENABLE_ALPHA_LAYER_ENCODING);
    bit(f, hevc, "enableTemporalSVC", word, cfg::HEVC_ENABLE_TEMPORAL_SVC);
}

fn config_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_CONFIG" => cfg::NvEncConfig {
        version: version, profileGUID: profile_guid, gopLength: gop_length,
        frameIntervalP: frame_interval_p, monoChromeEncoding: _mono_chrome_encoding,
        frameFieldMode: _frame_field_mode, mvPrecision: _mv_precision, rcParams: rc_params,
        encodeCodecConfig: encode_codec_config, reserved: _reserved, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_PRESET_CONFIG" => cfg::NvEncPresetConfig {
        version: version, reserved: _reserved, presetCfg: preset_cfg,
        reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE"
        => cfg::NvencExternalMeHintCountsPerBlocktype { reserved1: _reserved1 });
    let hints = offset_of!(cfg::NvencExternalMeHintCountsPerBlocktype, _flags);
    bit(f, "NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE", "numCandsPerBlk16x16", hints, 1);
    layout!(f, "NV_ENC_INITIALIZE_PARAMS" => cfg::NvEncInitializeParams {
        version: version, encodeGUID: encode_guid, presetGUID: preset_guid,
        encodeWidth: encode_width, encodeHeight: encode_height, darWidth: dar_width,
        darHeight: dar_height, frameRateNum: frame_rate_num, frameRateDen: frame_rate_den,
        enableEncodeAsync: enable_encode_async, enablePTD: enable_ptd,
        privDataSize: _priv_data_size, reserved: _reserved, privData: _priv_data,
        encodeConfig: encode_config, maxEncodeWidth: _max_encode_width,
        maxEncodeHeight: _max_encode_height,
        maxMEHintCountsPerBlock: _max_me_hint_counts_per_block, tuningInfo: tuning_info,
        bufferFormat: _buffer_format, numStateBuffers: _num_state_buffers,
        outputStatsLevel: _output_stats_level, reserved1: _reserved1, reserved2: _reserved2,
    });
    let init = "NV_ENC_INITIALIZE_PARAMS";
    let word = offset_of!(cfg::NvEncInitializeParams, _flags);
    bit(f, init, "reportSliceOffsets", word, 1 << 0);
    // reportSliceOffsets, enableSubFrameWrite, enableExternalMEHints, enableMEOnlyMode and
    // enableWeightedPrediction (one bit each) come first.
    bit(f, init, "splitEncodeMode", word, 1 << 5);
    layout!(f, "NV_ENC_RECONFIGURE_PARAMS" => cfg::NvEncReconfigureParams {
        version: version, reserved: _reserved, reInitEncodeParams: re_init_encode_params,
        reserved2: _reserved2,
    });
    let reconfigure = "NV_ENC_RECONFIGURE_PARAMS";
    let word = offset_of!(cfg::NvEncReconfigureParams, flags);
    bit(f, reconfigure, "resetEncoder", word, cfg::RECONFIGURE_RESET_ENCODER);
    bit(f, reconfigure, "forceIDR", word, cfg::RECONFIGURE_FORCE_IDR);
}

fn resource_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_REGISTER_RESOURCE" => io::NvEncRegisterResource {
        version: version, resourceType: resource_type, width: width, height: height,
        pitch: pitch, subResourceIndex: sub_resource_index,
        resourceToRegister: resource_to_register, registeredResource: registered_resource,
        bufferFormat: buffer_format, bufferUsage: buffer_usage,
        pInputFencePoint: _p_input_fence_point, chromaOffset: _chroma_offset,
        chromaOffsetIn: _chroma_offset_in, reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_MAP_INPUT_RESOURCE" => io::NvEncMapInputResource {
        version: version, subResourceIndex: _sub_resource_index,
        inputResource: _input_resource, registeredResource: registered_resource,
        mappedResource: mapped_resource, mappedBufferFmt: mapped_buffer_fmt,
        reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_CREATE_BITSTREAM_BUFFER" => io::NvEncCreateBitstreamBuffer {
        version: version, size: _size, memoryHeap: _memory_heap, reserved: _reserved,
        bitstreamBuffer: bitstream_buffer, bitstreamBufferPtr: _bitstream_buffer_ptr,
        reserved1: _reserved1, reserved2: _reserved2,
    });
    layout!(f, "NV_ENC_CODEC_PIC_PARAMS" => io::NvEncCodecPicParams {});
}

fn picture_facts(f: &mut Facts) {
    layout!(f, "NV_ENC_PIC_PARAMS" => io::NvEncPicParams {
        version: version, inputWidth: input_width, inputHeight: input_height,
        inputPitch: input_pitch, encodePicFlags: encode_pic_flags, frameIdx: frame_idx,
        inputTimeStamp: input_time_stamp, inputDuration: input_duration,
        inputBuffer: input_buffer, outputBitstream: output_bitstream,
        completionEvent: completion_event, bufferFmt: buffer_fmt,
        pictureStruct: picture_struct, pictureType: _picture_type,
        codecPicParams: _codec_pic_params, meHintCountsPerBlock: _me_hint_counts_per_block,
        meExternalHints: _me_external_hints, reserved2: _reserved2, reserved5: _reserved5,
        qpDeltaMap: qp_delta_map, qpDeltaMapSize: qp_delta_map_size,
        reservedBitFields: _reserved_bit_fields, meHintRefPicDist: _me_hint_ref_pic_dist,
        diffPicNumHint: _diff_pic_num_hint, alphaBuffer: _alpha_buffer,
        meExternalSbHints: _me_external_sb_hints, meSbHintsCount: _me_sb_hints_count,
        stateBufferIdx: _state_buffer_idx, outputReconBuffer: _output_recon_buffer,
        reserved3: _reserved3, reserved6: _reserved6,
    });
    layout!(f, "NV_ENC_LOCK_BITSTREAM" => io::NvEncLockBitstream {
        version: version, outputBitstream: output_bitstream, sliceOffsets: _slice_offsets,
        frameIdx: _frame_idx, hwEncodeStatus: _hw_encode_status, numSlices: _num_slices,
        bitstreamSizeInBytes: bitstream_size_in_bytes, outputTimeStamp: _output_time_stamp,
        outputDuration: _output_duration, bitstreamBufferPtr: bitstream_buffer_ptr,
        pictureType: picture_type, pictureStruct: _picture_struct, frameAvgQP: _frame_avg_qp,
        frameSatd: _frame_satd, ltrFrameIdx: _ltr_frame_idx, ltrFrameBitmap: _ltr_frame_bitmap,
        temporalId: _temporal_id, intraMBCount: _intra_mb_count, interMBCount: _inter_mb_count,
        averageMVX: _average_mvx, averageMVY: _average_mvy,
        alphaLayerSizeInBytes: _alpha_layer_size_in_bytes,
        outputStatsPtrSize: _output_stats_ptr_size, reserved: _reserved,
        outputStatsPtr: _output_stats_ptr, frameIdxDisplay: _frame_idx_display,
        reserved1: _reserved1, reserved2: _reserved2, reservedInternal: _reserved_internal,
    });
    let word = offset_of!(io::NvEncLockBitstream, flags);
    bit(f, "NV_ENC_LOCK_BITSTREAM", "doNotWait", word, io::LOCK_DO_NOT_WAIT);
}

fn constant_facts(f: &mut Facts) {
    constants!(
        f,
        sys::NVENCAPI_MAJOR_VERSION,
        sys::NVENCAPI_MINOR_VERSION,
        sys::NVENCAPI_VERSION,
        sys::NV_MAX_SEQ_HDR_LEN,
        sys::NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER,
        sys::NV_ENC_CAPS_PARAM_VER,
        sys::NV_ENC_EVENT_PARAMS_VER,
        sys::NV_ENC_SEQUENCE_PARAM_PAYLOAD_VER,
        sys::NV_ENCODE_API_FUNCTION_LIST_VER,
        sys::NV_ENC_CONFIG_VER,
        sys::NV_ENC_PRESET_CONFIG_VER,
        sys::NV_ENC_INITIALIZE_PARAMS_VER,
        sys::NV_ENC_RECONFIGURE_PARAMS_VER,
        sys::NV_ENC_REGISTER_RESOURCE_VER,
        sys::NV_ENC_MAP_INPUT_RESOURCE_VER,
        sys::NV_ENC_CREATE_BITSTREAM_BUFFER_VER,
        sys::NV_ENC_PIC_PARAMS_VER,
        sys::NV_ENC_LOCK_BITSTREAM_VER,
        sys::NV_ENC_SUCCESS,
        sys::NV_ENC_ERR_NO_ENCODE_DEVICE,
        sys::NV_ENC_ERR_UNSUPPORTED_DEVICE,
        sys::NV_ENC_ERR_OUT_OF_MEMORY,
        sys::NV_ENC_ERR_LOCK_BUSY,
        sys::NV_ENC_ERR_ENCODER_BUSY,
        sys::NV_ENC_DEVICE_TYPE_DIRECTX,
        sys::NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX,
        sys::NV_ENC_INPUT_IMAGE,
        sys::NV_ENC_BUFFER_FORMAT_NV12,
        sys::NV_ENC_BUFFER_FORMAT_YUV420_10BIT,
        sys::NV_ENC_BUFFER_FORMAT_AYUV,
        sys::NV_ENC_PARAMS_RC_VBR,
        sys::NV_ENC_PARAMS_RC_CBR,
        sys::NV_ENC_QP_MAP_DISABLED,
        sys::NV_ENC_QP_MAP_DELTA,
        sys::NV_ENC_PIC_STRUCT_FRAME,
        sys::NV_ENC_PIC_TYPE_IDR,
        sys::NV_ENC_PIC_FLAG_FORCEIDR,
        sys::NV_ENC_PIC_FLAG_OUTPUT_SPSPPS,
        sys::NV_ENC_PIC_FLAG_EOS,
        sys::NV_ENC_TUNING_INFO_HIGH_QUALITY,
        sys::NV_ENC_LOOKAHEAD_LEVEL_0,
        sys::NV_ENC_BFRAME_REF_MODE_DISABLED,
        sys::NV_ENC_BIT_DEPTH_8,
        sys::NV_ENC_BIT_DEPTH_10,
        sys::NV_ENC_VUI_COLOR_PRIMARIES_BT709,
        sys::NV_ENC_VUI_COLOR_PRIMARIES_BT2020,
        sys::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709,
        sys::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE2084,
        sys::NV_ENC_VUI_MATRIX_COEFFS_BT709,
        sys::NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL,
        sys::NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED,
        sys::NV_ENC_LEVEL_AUTOSELECT,
        sys::NV_ENC_CAPS_WIDTH_MAX,
        sys::NV_ENC_CAPS_HEIGHT_MAX,
        sys::NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT,
        sys::NV_ENC_CAPS_SUPPORT_YUV444_ENCODE,
        sys::NV_ENC_CAPS_SUPPORT_10BIT_ENCODE,
        sys::NV_ENC_CAPS_WIDTH_MIN,
        sys::NV_ENC_CAPS_HEIGHT_MIN,
    );
    // The status names the error type prints, in the order of their values.
    for (code, name) in STATUS_NAMES.iter().enumerate() {
        insert(f, format!("const {name}"), code.to_string());
    }
    guid(f, "NV_ENC_CODEC_H264_GUID", sys::NV_ENC_CODEC_H264_GUID);
    guid(f, "NV_ENC_CODEC_HEVC_GUID", sys::NV_ENC_CODEC_HEVC_GUID);
    guid(f, "NV_ENC_CODEC_AV1_GUID", sys::NV_ENC_CODEC_AV1_GUID);
    guid(f, "NV_ENC_H264_PROFILE_HIGH_GUID", sys::NV_ENC_H264_PROFILE_HIGH_GUID);
    guid(f, "NV_ENC_HEVC_PROFILE_MAIN_GUID", sys::NV_ENC_HEVC_PROFILE_MAIN_GUID);
    guid(f, "NV_ENC_HEVC_PROFILE_MAIN10_GUID", sys::NV_ENC_HEVC_PROFILE_MAIN10_GUID);
    guid(f, "NV_ENC_HEVC_PROFILE_FREXT_GUID", sys::NV_ENC_HEVC_PROFILE_FREXT_GUID);
    guid(f, "NV_ENC_AV1_PROFILE_MAIN_GUID", sys::NV_ENC_AV1_PROFILE_MAIN_GUID);
    guid(f, "NV_ENC_PRESET_P4_GUID", sys::NV_ENC_PRESET_P4_GUID);
}

fn rust_facts() -> Facts {
    let mut facts = Facts::new();
    session_facts(&mut facts);
    function_list_facts(&mut facts);
    rate_control_facts(&mut facts);
    av1_facts(&mut facts);
    nal_codec_facts(&mut facts);
    config_facts(&mut facts);
    resource_facts(&mut facts);
    picture_facts(&mut facts);
    constant_facts(&mut facts);
    facts
}

#[test]
fn ffi_declarations_match_the_vendored_header() {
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
    for kind in ["size ", "offset ", "bit ", "const ", "guid "] {
        assert!(c.keys().any(|k| k.starts_with(kind)), "no {kind}lines in the fixture");
    }
}
