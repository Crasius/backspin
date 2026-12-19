//! The oneVPL session against a fake runtime: the function table filled
//! with Rust functions that record what the session hands them, write synthetic packets and
//! answer as a test tells them. Without an Intel GPU this is what proves the session's side
//! of the API: the parameter mapping per codec, the first frame out at once (the fake holds it
//! back with `MFX_ERR_MORE_DATA` above `AsyncDepth` 1, as the GPU runtime does), `Busy` and the
//! in-flight ring, the drain order,
//! the three `Reset` answers, `LevelRefused`, `GetHDL` on a real texture, the region rectangles
//! and their cap, and 10,000 submit and drain steps without an allocation of ours. The D3D11
//! device is WARP's, so no GPU is touched.

use std::cell::RefCell;

use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncoderBackend};
use bsp_model::settings::{RateControl, RecordingSettings, SharpRegion, SharpRegions, Sharpness};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_sdk::vpl::library::{Api, VplLibrary};
use bsp_sdk::vpl::vpl_sys::{
    Bitstream, EncodeCtrl, ExtAv1BitstreamParam, ExtBuffer, ExtCodingOption, ExtCodingOptionSpsPps,
    ExtCodingOptionVps, ExtEncoderResetOption, ExtEncoderRoi, ExtVideoSignalInfo, FrameAllocator,
    FrameSurface1, Hdl, HdlPair, InitializationParam, MFX_CODEC_AV1, MFX_CODEC_AVC, MFX_CODEC_HEVC,
    MFX_CODINGOPTION_OFF, MFX_CODINGOPTION_ON, MFX_ERR_MORE_DATA, MFX_ERR_NONE,
    MFX_ERR_UNSUPPORTED, MFX_EXTBUFF_AV1_BITSTREAM_PARAM, MFX_EXTBUFF_CODING_OPTION,
    MFX_EXTBUFF_CODING_OPTION_SPSPPS, MFX_EXTBUFF_CODING_OPTION_VPS,
    MFX_EXTBUFF_ENCODER_RESET_OPTION, MFX_EXTBUFF_ENCODER_ROI, MFX_EXTBUFF_VIDEO_SIGNAL_INFO,
    MFX_FOURCC_P010, MFX_FRAMETYPE_IDR, MFX_HANDLE_D3D11_DEVICE, MFX_PROFILE_AVC_HIGH,
    MFX_PROFILE_HEVC_MAIN10, MFX_RATECONTROL_CBR, MFX_RATECONTROL_CQP, MFX_TIER_HEVC_HIGH,
    MFX_WRN_DEVICE_BUSY, MFX_WRN_IN_EXECUTION, RoiRect, Session, Status, SyncPoint, Version,
    VideoParam,
};
use bsp_testkit::{CountingAllocator, count_allocations};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
use windows::core::Interface;

use super::encoder::VplSession;
use super::setup::{Runtime, support_on};
use crate::config::{EncoderConfig, InputFormat, StreamLevel};
use crate::error::EncodeError;
use crate::packet::{DrainWait, KeyframeRequest, SubmitOutcome};
use crate::platform::encoder::{Backend, CompletionMode, RateChange};
use crate::{nal, obu};

// The allocation-free test (RS-ENG-02) counts through this allocator; it never ships.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MFX_ERR_INCOMPATIBLE_VIDEO_PARAM: Status = -14;
const MFX_ERR_INVALID_VIDEO_PARAM: Status = -15;

// Synthetic units, as the shaper's tests write them.
const H264_SPS: [u8; 5] = [0x67, 0x64, 0x00, 0x29, 0xac];
const H264_PPS: [u8; 3] = [0x68, 0xee, 0x3c];
const H264_KEY: [u8; 20] =
    [0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x65, 0x88, 0x84, 0x21, 0, 0, 0, 1, 0x0c, 0x80];
const H264_DELTA: [u8; 13] = [0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x41, 0x9a, 0x02];
const HEVC_VPS: [u8; 3] = [0x40, 0x01, 0x0c];
const HEVC_SPS: [u8; 3] = [0x42, 0x01, 0x01];
const HEVC_PPS: [u8; 3] = [0x44, 0x01, 0xc1];
const HEVC_KEY: [u8; 14] = [0, 0, 0, 1, 0x46, 0x01, 0x50, 0, 0, 0, 1, 0x26, 0x01, 0xaf];
const HEVC_DELTA: [u8; 7] = [0, 0, 0, 1, 0x02, 0x01, 0xd0];
const AV1_SEQ: [u8; 5] = [0x0a, 0x03, 0x00, 0x00, 0x00];
const AV1_KEY: [u8; 11] = [0x12, 0x00, 0x0a, 0x03, 0x00, 0x00, 0x00, 0x32, 0x02, 0x10, 0x00];
const AV1_KEY_ALONE: [u8; 6] = [0x12, 0x00, 0x32, 0x02, 0x10, 0x00];
const AV1_DELTA: [u8; 6] = [0x12, 0x00, 0x32, 0x02, 0x30, 0x00];

/// The frames the fake keeps track of at once (more than any queue depth).
const FRAMES: usize = 16;

/// What the session handed one call, read out of its parameters and extended buffers.
#[derive(Clone, Copy, Debug)]
struct Seen {
    video: VideoParam,
    coding: Option<ExtCodingOption>,
    av1: Option<ExtAv1BitstreamParam>,
    signal: Option<ExtVideoSignalInfo>,
    roi: Option<(u16, u16, RoiRect)>,
    reset: Option<u16>,
}

/// One frame the fake took.
#[derive(Clone, Copy, Debug, Default)]
struct FakeFrame {
    done: bool,
    /// The regions its control carried and the first one.
    roi: Option<(u16, RoiRect)>,
}

/// The fake runtime's script and record, one per test thread.
#[expect(clippy::struct_excessive_bools, reason = "a test fake's switches and record")]
struct Fake {
    // The script.
    refuse_codecs: &'static [u32],
    refuse_ten_bit: bool,
    max_width: u16,
    roi_cap: u16,
    init_answer: Status,
    level_read_back: Option<u16>,
    reset_answers: [Status; 2],
    busy_answers: u32,
    done_at_submit: bool,
    // The record.
    device: Hdl,
    allocator: *mut FrameAllocator,
    init: Option<Seen>,
    resets: [Option<Seen>; 2],
    submitted: usize,
    /// The `MemId` of the surface of the last frame.
    mem_id: Hdl,
    frames: [FakeFrame; FRAMES],
    waits: [u32; 2],
    encoder_closed: bool,
    closed: bool,
}

impl Fake {
    const fn new() -> Self {
        Self {
            refuse_codecs: &[],
            refuse_ten_bit: false,
            max_width: 3840,
            roi_cap: 0,
            init_answer: MFX_ERR_NONE,
            level_read_back: None,
            reset_answers: [MFX_ERR_NONE; 2],
            busy_answers: 0,
            done_at_submit: true,
            device: std::ptr::null_mut(),
            allocator: std::ptr::null_mut(),
            init: None,
            resets: [None; 2],
            submitted: 0,
            mem_id: std::ptr::null_mut(),
            frames: [FakeFrame { done: false, roi: None }; FRAMES],
            waits: [0; 2],
            encoder_closed: false,
            closed: false,
        }
    }
}

thread_local! {
    static FAKE: RefCell<Fake> = const { RefCell::new(Fake::new()) };
}

fn fake<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
    FAKE.with(|fake| f(&mut fake.borrow_mut()))
}

/// The extended buffer with `id` among those `video` points at.
fn ext<T: Copy>(video: &VideoParam, id: u32) -> Option<T> {
    let count = usize::from(video.num_ext_param);
    if count == 0 || video.ext_param.is_null() {
        return None;
    }
    // SAFETY: the session points `ext_param` at `count` live buffers for the call.
    let list = unsafe { std::slice::from_raw_parts(video.ext_param, count) };
    // SAFETY: each entry is a live buffer whose header names its type.
    let found = list.iter().find(|&&buffer| unsafe { (*buffer).buffer_id } == id)?;
    // SAFETY: the id names the buffer's type, `T`.
    Some(unsafe { found.cast::<T>().read() })
}

fn seen(video: &VideoParam) -> Seen {
    Seen {
        video: *video,
        coding: ext(video, MFX_EXTBUFF_CODING_OPTION),
        av1: ext(video, MFX_EXTBUFF_AV1_BITSTREAM_PARAM),
        signal: ext(video, MFX_EXTBUFF_VIDEO_SIGNAL_INFO),
        roi: ext::<ExtEncoderRoi>(video, MFX_EXTBUFF_ENCODER_ROI)
            .map(|roi| (roi.num_roi, roi.roi_mode, roi.roi[0])),
        reset: ext::<ExtEncoderResetOption>(video, MFX_EXTBUFF_ENCODER_RESET_OPTION)
            .map(|reset| reset.start_new_sequence),
    }
}

unsafe extern "C" fn initialize(param: InitializationParam, session: *mut Session) -> Status {
    assert_eq!(param.acceleration_mode, 0x0300, "D3D11");
    assert_eq!(param.vendor_impl_id, 3, "the adapter's DXGI index");
    // SAFETY: the session passes a valid out pointer.
    unsafe { session.write(std::ptr::without_provenance_mut(0x5e55)) };
    MFX_ERR_NONE
}

unsafe extern "C" fn close(_session: Session) -> Status {
    fake(|f| f.closed = true);
    MFX_ERR_NONE
}

unsafe extern "C" fn close_encoder(_session: Session) -> Status {
    fake(|f| f.encoder_closed = true);
    MFX_ERR_NONE
}

unsafe extern "C" fn query_version(_session: Session, version: *mut Version) -> Status {
    // SAFETY: the session passes a valid out pointer.
    unsafe { version.write(Version { minor: 17, major: 2 }) };
    MFX_ERR_NONE
}

unsafe extern "C" fn set_handle(_session: Session, kind: u32, handle: Hdl) -> Status {
    assert_eq!(kind, MFX_HANDLE_D3D11_DEVICE);
    fake(|f| f.device = handle);
    MFX_ERR_NONE
}

unsafe extern "C" fn set_frame_allocator(
    _session: Session,
    allocator: *mut FrameAllocator,
) -> Status {
    fake(|f| f.allocator = allocator);
    MFX_ERR_NONE
}

unsafe extern "C" fn query(
    _session: Session,
    asked: *mut VideoParam,
    answer: *mut VideoParam,
) -> Status {
    // SAFETY: the session passes two live parameter sets.
    let asked = unsafe { &*asked };
    // SAFETY: as above.
    let answer = unsafe { &mut *answer };
    let refused = fake(|f| {
        let info = asked.mfx.frame_info;
        f.refuse_codecs.contains(&asked.mfx.codec_id)
            || (f.refuse_ten_bit && info.fourcc == MFX_FOURCC_P010)
            || info.width > f.max_width
    });
    if refused {
        return MFX_ERR_UNSUPPORTED;
    }
    answer.mfx.codec_id = asked.mfx.codec_id;
    answer.mfx.frame_info.fourcc = asked.mfx.frame_info.fourcc;
    // vpl-gpu-rt's AVC `Query` refuses a rectangle without width or height.
    let empty = |rect: &RoiRect| rect.right <= rect.left || rect.bottom <= rect.top;
    let rois = ext::<ExtEncoderRoi>(asked, MFX_EXTBUFF_ENCODER_ROI);
    if asked.mfx.codec_id == MFX_CODEC_AVC
        && rois.is_some_and(|roi| roi.roi[..usize::from(roi.num_roi)].iter().any(empty))
    {
        return MFX_ERR_UNSUPPORTED;
    }
    if let Some((asked_count, _, _)) = seen(asked).roi {
        let cap = fake(|f| f.roi_cap);
        let count = usize::from(answer.num_ext_param);
        // SAFETY: the answer's list holds `count` live buffers.
        let list = unsafe { std::slice::from_raw_parts(answer.ext_param, count) };
        for &buffer in list {
            // SAFETY: a live buffer whose header names its type.
            if unsafe { (*buffer).buffer_id } == MFX_EXTBUFF_ENCODER_ROI {
                // SAFETY: the id names an `mfxExtEncoderROI`.
                unsafe { (*buffer.cast::<ExtEncoderRoi>()).num_roi = asked_count.min(cap) };
            }
        }
    }
    MFX_ERR_NONE
}

unsafe extern "C" fn init(_session: Session, params: *mut VideoParam) -> Status {
    // SAFETY: the session passes a live parameter set.
    let seen = seen(unsafe { &*params });
    fake(|f| {
        f.init = Some(seen);
        f.init_answer
    })
}

unsafe extern "C" fn reset(_session: Session, params: *mut VideoParam) -> Status {
    // SAFETY: the session passes a live parameter set.
    let seen = seen(unsafe { &*params });
    fake(|f| {
        let index = usize::from(f.resets[0].is_some());
        f.resets[index] = Some(seen);
        f.reset_answers[index]
    })
}

/// The extended buffer behind `buffer` as the type its id names. The runtime's buffers are the
/// session's own, aligned for their type.
const fn typed<T>(buffer: *mut ExtBuffer) -> *mut T {
    buffer.cast()
}

/// Copies `set` into an out buffer of the session and writes its size.
///
/// # Safety
/// `buffer` holds `*size` writable bytes.
unsafe fn give(set: &[u8], buffer: *mut u8, size: &mut u16) {
    assert!(set.len() <= usize::from(*size));
    // SAFETY: the caller's contract.
    unsafe { std::ptr::copy_nonoverlapping(set.as_ptr(), buffer, set.len()) };
    *size = u16::try_from(set.len()).unwrap();
}

unsafe extern "C" fn get_video_param(_session: Session, params: *mut VideoParam) -> Status {
    // SAFETY: the session passes a live parameter set.
    let params = unsafe { &mut *params };
    let Some(init) = fake(|f| f.init) else {
        return -8;
    };
    let count = usize::from(params.num_ext_param);
    // SAFETY: the list holds `count` live buffers.
    let list = unsafe { std::slice::from_raw_parts(params.ext_param, count) };
    let codec = init.video.mfx.codec_id;
    for &buffer in list {
        // SAFETY: a live buffer whose header names its type.
        match unsafe { (*buffer).buffer_id } {
            MFX_EXTBUFF_CODING_OPTION_SPSPPS => {
                // SAFETY: the id names an `mfxExtCodingOptionSPSPPS` of the session's.
                let sets = unsafe { &mut *typed::<ExtCodingOptionSpsPps>(buffer) };
                let (sps, pps) = match codec {
                    MFX_CODEC_HEVC => (&HEVC_SPS[..], &HEVC_PPS[..]),
                    _ => (&H264_SPS[..], &H264_PPS[..]),
                };
                // SAFETY: the session's arrays hold the sizes it named.
                unsafe { give(sps, sets.sps_buffer, &mut sets.sps_buf_size) };
                // The PPS with its start code, as a runtime may write it.
                let framed = [&[0, 0, 0, 1], pps].concat();
                // SAFETY: as above.
                unsafe { give(&framed, sets.pps_buffer, &mut sets.pps_buf_size) };
            }
            MFX_EXTBUFF_CODING_OPTION_VPS => {
                // SAFETY: the id names an `mfxExtCodingOptionVPS` of the session's.
                let set = unsafe { &mut *typed::<ExtCodingOptionVps>(buffer) };
                // SAFETY: the session's array holds the size it named.
                unsafe { give(&HEVC_VPS, set.vps_buffer, &mut set.vps_buf_size) };
            }
            _ => {}
        }
    }
    let (ext, num) = (params.ext_param, params.num_ext_param);
    *params = init.video;
    (params.ext_param, params.num_ext_param) = (ext, num);
    params.mfx.buffer_size_in_kb = 64;
    params.mfx.brc_param_multiplier = 1;
    if let Some(level) = fake(|f| f.level_read_back) {
        params.mfx.codec_level = level;
    }
    MFX_ERR_NONE
}

/// The packet of a frame of `codec`: a key frame without its header (the shaper adds it), or a
/// delta frame; both with an AUD where the codec has one. AV1's first key frame (the black
/// frame) carries its sequence header.
fn packet(codec: u32, key: bool, first: bool) -> &'static [u8] {
    match (codec, key) {
        (MFX_CODEC_AVC, true) => &H264_KEY,
        (MFX_CODEC_AVC, false) => &H264_DELTA,
        (MFX_CODEC_HEVC, true) => &HEVC_KEY,
        (MFX_CODEC_HEVC, false) => &HEVC_DELTA,
        (MFX_CODEC_AV1, true) if first => &AV1_KEY,
        (MFX_CODEC_AV1, true) => &AV1_KEY_ALONE,
        (_, _) => &AV1_DELTA,
    }
}

unsafe extern "C" fn encode_frame_async(
    _session: Session,
    ctrl: *mut EncodeCtrl,
    surface: *mut FrameSurface1,
    bitstream: *mut Bitstream,
    sync: *mut SyncPoint,
) -> Status {
    assert!(!surface.is_null() && !ctrl.is_null());
    // SAFETY: the session passes live structures for the call.
    let ctrl = unsafe { &*ctrl };
    // SAFETY: as above.
    let bitstream = unsafe { &mut *bitstream };
    // SAFETY: as above.
    let mem_id = unsafe { (*surface).data.mem_id };
    let roi = (ctrl.num_ext_param == 1).then(|| {
        // SAFETY: the control's list holds one live buffer.
        let first = unsafe { *ctrl.ext_param };
        // SAFETY: that buffer is the slot's `mfxExtEncoderROI`.
        let roi = unsafe { &*typed::<ExtEncoderRoi>(first) };
        assert_eq!(roi.header.buffer_id, MFX_EXTBUFF_ENCODER_ROI);
        (roi.num_roi, roi.roi[0])
    });
    fake(|f| {
        if f.busy_answers > 0 {
            f.busy_answers -= 1;
            return MFX_WRN_DEVICE_BUSY;
        }
        let init = f.init.expect("a frame before Init");
        // vpl-gpu-rt counts `AsyncDepth > 1` into its task queue and holds the first frame back
        // with a null sync point (`ehw_task_manager.cpp`, `libmfxsw_encode.cpp`).
        if init.video.async_depth > 1 && f.submitted == 0 {
            f.submitted += 1;
            return MFX_ERR_MORE_DATA;
        }
        let gop = usize::from(init.video.mfx.gop_pic_size.max(1));
        let key = ctrl.frame_type & MFX_FRAMETYPE_IDR != 0 || f.submitted % gop == 0;
        let bytes = packet(init.video.mfx.codec_id, key, f.submitted == 0);
        assert!(bytes.len() <= bitstream.max_length as usize);
        // SAFETY: the bitstream's buffer holds `max_length` bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), bitstream.data, bytes.len()) };
        bitstream.data_length = u32::try_from(bytes.len()).unwrap();
        let index = f.submitted % FRAMES;
        f.frames[index] = FakeFrame { done: f.done_at_submit, roi };
        f.submitted += 1;
        f.mem_id = mem_id;
        // SAFETY: the session passes a valid out pointer.
        unsafe { sync.write(std::ptr::without_provenance_mut(f.submitted)) };
        MFX_ERR_NONE
    })
}

unsafe extern "C" fn sync_operation(_session: Session, sync: SyncPoint, wait: u32) -> Status {
    let index = (sync.addr() - 1) % FRAMES;
    fake(|f| {
        f.waits = [f.waits[1], wait];
        let frame = &mut f.frames[index];
        if wait > 0 {
            frame.done = true;
        }
        if frame.done { MFX_ERR_NONE } else { MFX_WRN_IN_EXECUTION }
    })
}

const API: Api = Api {
    initialize,
    close,
    query_version,
    set_handle,
    set_frame_allocator,
    sync_operation,
    query,
    init,
    reset,
    close_encoder,
    get_video_param,
    encode_frame_async,
};

/// A WARP device: D3D11 without a GPU.
fn device() -> ID3D11Device {
    let mut device = None;
    // SAFETY: no adapter (WARP), no software module, a valid out pointer for the device.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG::default(),
            Some(&[D3D_FEATURE_LEVEL_11_1]),
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }
    .expect("a WARP device");
    device.expect("D3D11CreateDevice returned no device")
}

fn texture(device: &ID3D11Device, width: u32, height: u32) -> ID3D11Texture2D {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: a valid description, no initial data, a valid out pointer.
    unsafe { device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }.unwrap();
    texture.unwrap()
}

fn config(codec: VideoCodec) -> EncoderConfig {
    // 100 Mbit/s: above what `TargetKbps` holds alone, so the multiplier shows.
    let rate_control = RateControl::Bitrate(Bitrate::from_mbps(100));
    let settings =
        RecordingSettings { codec, frame_rate: 60, rate_control, ..RecordingSettings::default() };
    EncoderConfig::from_settings(&settings, EncoderBackend::Vpl, 1280, 720)
}

/// A fresh fake with `script` applied, and a session of `config` on it.
fn open(
    config: EncoderConfig,
    script: impl FnOnce(&mut Fake),
) -> (ID3D11Device, Result<VplSession, EncodeError>) {
    fake(|f| {
        *f = Fake::new();
        script(f);
    });
    let device = device();
    let session = VplSession::open_on(VplLibrary::fake(API), &device, 3, config);
    (device, session)
}

fn init_seen() -> Seen {
    fake(|f| f.init).expect("Init was called")
}

/// An Annex B stream of `units`, each behind a four-byte start code.
fn annex_b(units: &[&[u8]]) -> Vec<u8> {
    units.iter().flat_map(|unit| [0, 0, 0, 1].iter().chain(unit.iter()).copied()).collect()
}

#[test]
fn each_codec_opens_with_its_parameters_and_header() {
    let (device, session) = open(config(VideoCodec::H264), |_| {});
    let session = session.unwrap();
    assert_eq!(fake(|f| f.device), device.as_raw());
    assert!(!fake(|f| f.allocator).is_null(), "the allocator was set");
    let seen = init_seen();
    let mfx = seen.video.mfx;
    assert_eq!(
        (mfx.codec_id, mfx.codec_profile, mfx.idr_interval),
        (MFX_CODEC_AVC, MFX_PROFILE_AVC_HIGH, 0)
    );
    assert_eq!((mfx.gop_pic_size, mfx.gop_ref_dist, mfx.gop_opt_flag), (60, 1, 3));
    assert_eq!((seen.video.async_depth, seen.video.io_pattern), (1, 1));
    assert_eq!(
        (mfx.rate_control_method, mfx.brc_param_multiplier, mfx.target_kbps_or_qpp),
        (MFX_RATECONTROL_CBR, 2, 50_000)
    );
    let coding = seen.coding.unwrap();
    let off = MFX_CODINGOPTION_OFF;
    assert_eq!(
        (
            coding.au_delimiter,
            coding.pic_timing_sei,
            coding.nal_hrd_conformance,
            coding.vui_nal_hrd_parameters
        ),
        (off, off, off, off)
    );
    assert_eq!(seen.signal.unwrap().colour_primaries, 1);
    assert!(seen.av1.is_none() && seen.roi.is_none());
    assert_eq!(session.completion_mode(), CompletionMode::Waited);
    assert_eq!(session.max_size().width, 3840);
    assert_eq!(session.sequence_header().unwrap(), annex_b(&[&H264_SPS, &H264_PPS]));
    drop(session);
    assert!(fake(|f| f.encoder_closed && f.closed), "drop closes the encoder and the session");

    // HEVC in 10 bit at a named high-tier level, in constant quality: the header in stream order.
    let mut hevc = config(VideoCodec::Hevc);
    hevc.format = InputFormat::P010;
    hevc.rate_control = RateControl::Quality(23);
    hevc.level = Some(StreamLevel { level: 153, tier: 1 });
    let session = open(hevc, |f| f.level_read_back = Some(MFX_TIER_HEVC_HIGH + 51)).1.unwrap();
    let mfx = init_seen().video.mfx;
    assert_eq!(
        (mfx.codec_id, mfx.codec_profile, mfx.idr_interval),
        (MFX_CODEC_HEVC, MFX_PROFILE_HEVC_MAIN10, 1)
    );
    assert_eq!(mfx.codec_level, MFX_TIER_HEVC_HIGH + 51);
    assert_eq!(
        (mfx.rate_control_method, mfx.initial_delay_or_qpi, mfx.target_kbps_or_qpp),
        (MFX_RATECONTROL_CQP, 23, 23)
    );
    assert_eq!(mfx.frame_info.fourcc, MFX_FOURCC_P010);
    assert_eq!(init_seen().signal.unwrap().transfer_characteristics, 16);
    assert_eq!(session.sequence_header().unwrap(), annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS]));

    // AV1: the IVF headers off and the header from the black frame.
    let session = open(config(VideoCodec::Av1), |_| {}).1.unwrap();
    let seen = init_seen();
    assert_eq!(seen.video.mfx.codec_id, MFX_CODEC_AV1);
    assert_eq!(seen.av1.unwrap().write_ivf_headers, MFX_CODINGOPTION_OFF);
    assert!(seen.coding.is_none());
    assert_eq!(session.sequence_header().unwrap(), AV1_SEQ);
}

/// Regression: at the queue depth's `AsyncDepth` 2 the runtime held the
/// first frame back, so every Intel session failed on its first frame and every AV1 open on its
/// black frame.
#[test]
fn the_first_frame_of_each_codec_comes_out_at_once() {
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        let (device, session) = open(config(codec), |_| {});
        let mut session = session.unwrap_or_else(|e| panic!("{codec:?} opens: {e}"));
        assert_eq!(session.capacity(), 2, "{codec:?}: the ring keeps the queue depth");
        assert_eq!(init_seen().video.async_depth, 1, "{codec:?}");
        let input = session.register(&texture(&device, 1280, 720)).unwrap();
        assert_eq!(
            session.submit(input, Timestamp::from_hns(7), KeyframeRequest::Auto).unwrap(),
            SubmitOutcome::Submitted,
            "{codec:?}"
        );
        let mut out = Vec::new();
        session.drain(DrainWait::Never, |p| out.push((p.pts, p.keyframe))).unwrap();
        assert_eq!(out, [(Timestamp::from_hns(7), true)], "{codec:?}");
    }
}

#[test]
fn av1_starts_with_a_forced_key_frame_after_the_black_one() {
    let (device, session) = open(config(VideoCodec::Av1), |_| {});
    let mut session = session.unwrap();
    assert_eq!(fake(|f| f.submitted), 1, "the black frame");
    assert_eq!(session.in_flight(), 0, "its packet was dropped");
    let input = session.register(&texture(&device, 1280, 720)).unwrap();
    let ts = |n: i64| Timestamp::from_hns(n * 166_667);
    for n in 0..3 {
        assert_eq!(
            session.submit(input, ts(n), KeyframeRequest::Auto).unwrap(),
            SubmitOutcome::Submitted
        );
        let mut keys = Vec::new();
        session
            .drain(DrainWait::Never, |p| keys.push((p.pts, p.keyframe, p.data.to_vec())))
            .unwrap();
        let (pts, keyframe, data) = keys.pop().unwrap();
        assert_eq!((pts, keyframe), (ts(n), n == 0), "frame {n}");
        if n == 0 {
            assert_eq!(data, AV1_KEY, "the key frame gets the kept header");
            assert!(obu::inspect(&data).unwrap().is_random_access_point());
        }
    }
}

#[test]
fn a_full_ring_or_a_busy_device_is_busy() {
    let (device, session) = open(config(VideoCodec::H264), |f| f.done_at_submit = false);
    let mut session = session.unwrap();
    let inputs = [0, 1, 2].map(|_| session.register(&texture(&device, 1280, 720)).unwrap());
    assert_eq!(session.capacity(), 2);
    for (n, &input) in inputs.iter().take(2).enumerate() {
        let pts = Timestamp::from_hns(i64::try_from(n).unwrap());
        assert_eq!(
            session.submit(input, pts, KeyframeRequest::Auto).unwrap(),
            SubmitOutcome::Submitted
        );
    }
    assert_eq!(
        session.submit(inputs[2], Timestamp::from_hns(2), KeyframeRequest::Auto).unwrap(),
        SubmitOutcome::Busy
    );
    assert_eq!(fake(|f| f.submitted), 2, "a full ring does not call the runtime");
    assert!(
        session.input_busy(inputs[0])
            && session.input_busy(inputs[1])
            && !session.input_busy(inputs[2])
    );
    let mut out = Vec::new();
    assert_eq!(
        session.drain(DrainWait::Oldest(TimeSpan::from_millis(5)), |p| out.push(p.input)).unwrap(),
        1
    );
    assert_eq!(out, [inputs[0]]);
    assert!(!session.input_busy(inputs[0]));
    // The device reports itself busy: the frame stays with the caller.
    fake(|f| f.busy_answers = 1);
    assert_eq!(
        session.submit(inputs[2], Timestamp::from_hns(2), KeyframeRequest::Auto).unwrap(),
        SubmitOutcome::Busy
    );
    assert_eq!((session.in_flight(), session.input_busy(inputs[2])), (1, false));
    assert_eq!(
        session.submit(inputs[2], Timestamp::from_hns(2), KeyframeRequest::Auto).unwrap(),
        SubmitOutcome::Submitted
    );
}

#[test]
fn drain_hands_out_in_submit_order_waiting_only_for_the_oldest() {
    let (device, session) = open(config(VideoCodec::Hevc), |f| f.done_at_submit = false);
    let mut session = session.unwrap();
    let input = session.register(&texture(&device, 1280, 720)).unwrap();
    for n in 0..2 {
        session.submit(input, Timestamp::from_hns(n), KeyframeRequest::Auto).unwrap();
    }
    let mut out = Vec::new();
    assert_eq!(session.drain(DrainWait::Never, |p| out.push(p.pts)).unwrap(), 0, "nothing done");
    assert_eq!(fake(|f| f.waits[1]), 0, "Never is a wait of zero");
    // The second frame finishes first: it waits for the first.
    fake(|f| f.frames[1].done = true);
    assert_eq!(session.drain(DrainWait::Never, |p| out.push(p.pts)).unwrap(), 0);
    // Oldest waits its span (rounded up to whole milliseconds) for the first, none for the next.
    let span = TimeSpan::from_hns(69_444);
    assert_eq!(session.drain(DrainWait::Oldest(span), |p| out.push(p.pts)).unwrap(), 2);
    assert_eq!(fake(|f| f.waits), [7, 0]);
    assert_eq!(out, [Timestamp::from_hns(0), Timestamp::from_hns(1)]);
    // The first packet is the key frame with its header in front and no AUD.
    session.submit(input, Timestamp::from_hns(2), KeyframeRequest::Force).unwrap();
    let mut data = Vec::new();
    session.drain(DrainWait::Oldest(span), |p| data.push((p.keyframe, p.data.to_vec()))).unwrap();
    let (keyframe, bytes) = data.pop().unwrap();
    assert!(keyframe);
    assert_eq!(bytes, annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS, &[0x26, 0x01, 0xaf]]));
    assert!(nal::inspect(VideoCodec::Hevc, &bytes).is_random_access_point());
    // `finish` waits for every frame in flight.
    for n in 3..5 {
        session.submit(input, Timestamp::from_hns(n), KeyframeRequest::Auto).unwrap();
    }
    let mut last = Vec::new();
    assert_eq!(session.finish(|p| last.push(p.pts)).unwrap(), 2);
    assert_eq!(last, [Timestamp::from_hns(3), Timestamp::from_hns(4)]);
}

#[test]
fn a_live_change_takes_one_of_three_reset_answers() {
    let bitrate = |mbps: u32| RateControl::Bitrate(Bitrate::from_bps(mbps * 1_000_000));
    // In the stream: the frames in flight are waited for and handed out later.
    let (device, session) = open(config(VideoCodec::H264), |f| f.done_at_submit = false);
    let mut session = session.unwrap();
    let input = session.register(&texture(&device, 1280, 720)).unwrap();
    session.submit(input, Timestamp::from_hns(0), KeyframeRequest::Auto).unwrap();
    assert_eq!(session.set_rate_control(bitrate(40)).unwrap(), RateChange::InStream);
    let reset = fake(|f| f.resets[0]).unwrap();
    assert_eq!(reset.reset, Some(MFX_CODINGOPTION_OFF));
    assert_eq!(reset.video.mfx.target_kbps_or_qpp, 40_000);
    // Regression: the buffer the open read back, not one of the new rate.
    assert_eq!(reset.video.mfx.buffer_size_in_kb, 64, "the open's buffer");
    assert_eq!(session.config().rate_control, bitrate(40));
    assert_eq!(session.drain(DrainWait::Never, |_| {}).unwrap(), 1, "waited for, still handed out");

    // Refused in the stream, taken with a new sequence.
    let (_, session) = open(config(VideoCodec::H264), |f| {
        f.reset_answers = [MFX_ERR_INVALID_VIDEO_PARAM, MFX_ERR_NONE];
    });
    let mut session = session.unwrap();
    assert_eq!(
        session.set_rate_control(RateControl::Quality(20)).unwrap(),
        RateChange::WithKeyframe
    );
    let second = fake(|f| f.resets[1]).unwrap();
    assert_eq!(second.reset, Some(MFX_CODINGOPTION_ON));
    assert_eq!(second.video.mfx.rate_control_method, MFX_RATECONTROL_CQP);

    // Refused: the session goes on with the rate control it had.
    for answers in [
        [MFX_ERR_INCOMPATIBLE_VIDEO_PARAM, MFX_ERR_NONE],
        [MFX_ERR_INVALID_VIDEO_PARAM, MFX_ERR_INCOMPATIBLE_VIDEO_PARAM],
    ] {
        let (_, session) = open(config(VideoCodec::H264), |f| f.reset_answers = answers);
        let mut session = session.unwrap();
        let before = session.config().rate_control;
        let error = session.set_rate_control(bitrate(10)).unwrap_err();
        assert!(
            matches!(
                error,
                EncodeError::RateChangeNeedsReopen { backend: EncoderBackend::Vpl, .. }
            ),
            "{error}"
        );
        assert_eq!(session.config().rate_control, before);
    }
}

#[test]
fn a_level_the_encoder_does_not_keep_is_refused() {
    let named = |level, tier| EncoderConfig {
        level: Some(StreamLevel { level, tier }),
        ..config(VideoCodec::Hevc)
    };
    let refused = |result: Result<VplSession, EncodeError>| {
        matches!(result, Err(EncodeError::LevelRefused { backend: EncoderBackend::Vpl, .. }))
    };
    assert!(refused(open(named(153, 0), |f| f.init_answer = MFX_ERR_INVALID_VIDEO_PARAM).1));
    assert!(refused(open(named(153, 0), |f| f.level_read_back = Some(50)).1));
    assert!(refused(open(named(124, 0), |_| {}).1), "no CodecLevel for it");
    assert!(open(named(153, 0), |_| {}).1.is_ok());
    // Without a named level the runtime's refusal is what it is.
    let result = open(config(VideoCodec::Hevc), |f| f.init_answer = MFX_ERR_INVALID_VIDEO_PARAM).1;
    assert!(matches!(result, Err(EncodeError::Backend { call: "MFXVideoENCODE_Init", .. })));
}

#[test]
fn the_open_refuses_what_the_query_does_not_take() {
    let result = open(config(VideoCodec::Av1), |f| f.refuse_codecs = &[MFX_CODEC_AV1]).1;
    assert!(matches!(result, Err(EncodeError::CodecUnsupported(VideoCodec::Av1))));
    let p010 = EncoderConfig { format: InputFormat::P010, ..config(VideoCodec::Hevc) };
    let result = open(p010, |f| f.refuse_ten_bit = true).1;
    assert!(matches!(result, Err(EncodeError::TenBitUnsupported(VideoCodec::Hevc))));
    let large = EncoderConfig { width: 3840, height: 2160, ..config(VideoCodec::H264) };
    let result = open(large, |f| f.max_width = 2560).1;
    assert!(matches!(
        result,
        Err(EncodeError::SizeUnsupported { max_width: 2560, max_height: 1440, .. })
    ));
    let full = EncoderConfig { format: InputFormat::Ayuv, ..config(VideoCodec::Hevc) };
    assert!(matches!(open(full, |_| {}).1, Err(EncodeError::FullChromaUnsupported(_))));
}

#[test]
fn the_capability_query_answers_per_codec() {
    fake(|f| {
        *f = Fake::new();
        f.refuse_codecs = &[MFX_CODEC_AV1];
        f.roi_cap = 8;
    });
    let device = device();
    let runtime = Runtime::start(VplLibrary::fake(API), &device, 3).unwrap();
    let support = support_on(&runtime);
    assert_eq!(
        (support.av1, support.hevc, support.h264),
        (CodecSupport::No, CodecSupport::TenBit, CodecSupport::EightBit)
    );
    assert_eq!(support.backend, EncoderBackend::Vpl);
    assert!(support.regions);
    // Regression: H.264's regions were asked with all-zero rectangles, which
    // its `Query` refuses, so Intel never offered them; the fake refuses them as the runtime does.
    assert_eq!(super::setup::capabilities(&runtime, VideoCodec::H264).regions, 8, "H.264");
    fake(|f| (f.refuse_ten_bit, f.roi_cap) = (true, 0));
    let support = support_on(&runtime);
    assert_eq!(support.hevc, CodecSupport::EightBit);
    assert!(!support.regions);
}

/// Regression: `GetHDL` raised the count and nothing released it, which
/// leaked every input texture and the device behind it on each reopen.
#[test]
fn get_hdl_hands_out_the_texture_without_a_reference() {
    let (device, session) = open(config(VideoCodec::H264), |_| {});
    let mut session = session.unwrap();
    let texture = texture(&device, 1280, 720);
    let count = |texture: &ID3D11Texture2D| {
        let raw = texture.as_raw();
        // SAFETY: AddRef and Release on a live interface, balanced; Release answers the count.
        unsafe { (Interface::vtable(texture).base__.base__.base__.AddRef)(raw) };
        // SAFETY: as above.
        unsafe { (Interface::vtable(texture).base__.base__.base__.Release)(raw) }
    };
    let input = session.register(&texture).unwrap();
    let before = count(&texture);
    // The surface the session hands the runtime names the input in its `MemId`.
    session.submit(input, Timestamp::from_hns(0), KeyframeRequest::Auto).unwrap();
    let allocator = fake(|f| f.allocator);
    // SAFETY: the allocator the session set lives as long as the session.
    let allocator = unsafe { *allocator };
    let mem_id = fake(|f| f.mem_id);
    let mut pair = HdlPair { first: std::ptr::null_mut(), second: std::ptr::null_mut() };
    // SAFETY: the allocator's own callback with a `MemId` of the session and a pair to fill.
    let status = unsafe { (allocator.get_hdl)(allocator.pthis, mem_id, (&raw mut pair).cast()) };
    assert_eq!(status, MFX_ERR_NONE);
    assert_eq!((pair.first, pair.second), (texture.as_raw(), std::ptr::null_mut()));
    assert_eq!(count(&texture), before, "the runtime releases nothing, so nothing is added");
    // SAFETY: as above, with no frame named.
    let status = unsafe {
        (allocator.get_hdl)(allocator.pthis, std::ptr::null_mut(), (&raw mut pair).cast())
    };
    assert_ne!(status, MFX_ERR_NONE);
    // SAFETY: the other callbacks take nothing from us.
    let unsupported =
        unsafe { (allocator.alloc)(allocator.pthis, std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(unsupported, MFX_ERR_UNSUPPORTED);
}

#[test]
fn regions_go_with_every_frame_up_to_the_encoders_cap() {
    let regions = SharpRegions::from_slice(&[
        SharpRegion { x: 0, y: 0, width: 5_000, height: 5_000, strength: Sharpness::Low },
        SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE },
    ]);
    let with = EncoderConfig { regions, ..config(VideoCodec::Hevc) };
    let (device, session) = open(with, |f| f.roi_cap = 2);
    let mut session = session.unwrap();
    assert!(session.takes_regions());
    let (count, mode, first) = init_seen().roi.unwrap();
    assert_eq!((count, mode), (2, 1));
    assert_eq!(
        first,
        RoiRect { left: 0, top: 0, right: 640, bottom: 360, delta_qp: -3, reserved2: [0; 7] }
    );
    let input = session.register(&texture(&device, 1280, 720)).unwrap();
    let frame = |session: &mut VplSession| {
        session.submit(input, Timestamp::from_hns(0), KeyframeRequest::Auto).unwrap();
        session.drain(DrainWait::Never, |_| {}).unwrap();
        fake(|f| f.frames[(f.submitted - 1) % FRAMES].roi)
    };
    assert_eq!(frame(&mut session).map(|(n, r)| (n, r.delta_qp)), Some((2, -3)));
    // A third region is more than the encoder takes: frames carry none, which cancels the open's.
    let mut three = regions;
    three.push(SharpRegion {
        x: 8_000,
        y: 8_000,
        width: 1_000,
        height: 1_000,
        strength: Sharpness::Medium,
    });
    session.set_regions(three);
    assert!(!session.takes_regions());
    assert_eq!(frame(&mut session).map(|(n, _)| n), Some(0));
    session.set_regions(SharpRegions::from_slice(&[SharpRegion::CENTRE]));
    assert!(session.takes_regions());
    let (n, rect) = frame(&mut session).unwrap();
    assert_eq!(
        (n, rect.delta_qp, rect.left, rect.top, rect.right, rect.bottom),
        (1, -6, 448, 252, 832, 468)
    );
    // AV1 takes no regions on oneVPL: its frames carry no list.
    let av1 = EncoderConfig { regions, ..config(VideoCodec::Av1) };
    let (device, session) = open(av1, |f| f.roi_cap = 8);
    let mut session = session.unwrap();
    assert!(!session.takes_regions());
    assert!(init_seen().roi.is_none());
    let input = session.register(&texture(&device, 1280, 720)).unwrap();
    session.submit(input, Timestamp::from_hns(0), KeyframeRequest::Auto).unwrap();
    assert_eq!(fake(|f| f.frames[(f.submitted - 1) % FRAMES].roi), None);
}

#[test]
fn ten_thousand_submit_and_drain_steps_allocate_nothing_of_ours() {
    let fast = EncoderConfig { frame_rate: FrameRate::fps(144), ..config(VideoCodec::H264) };
    let (device, session) = open(fast, |_| {});
    let mut session = session.unwrap();
    let inputs = [0, 1, 2].map(|_| session.register(&texture(&device, 1280, 720)).unwrap());
    let wait = DrainWait::Oldest(TimeSpan::from_millis(7));
    let step = |session: &mut VplSession, n: usize, keys: &mut usize, bytes: &mut usize| {
        let input = inputs[n % inputs.len()];
        let pts = Timestamp::from_hns(i64::try_from(n).unwrap() * 69_444);
        let keyframe =
            if n % 1_000 == 999 { KeyframeRequest::Force } else { KeyframeRequest::Auto };
        assert_eq!(session.submit(input, pts, keyframe).unwrap(), SubmitOutcome::Submitted);
        session
            .drain(wait, |p| {
                *keys += usize::from(p.keyframe);
                *bytes += p.data.len();
            })
            .unwrap();
    };
    let (mut keys, mut bytes) = (0, 0);
    // Warm-up: the first frames and the fake's thread-local state.
    for n in 0..10 {
        step(&mut session, n, &mut keys, &mut bytes);
    }
    let ((), allocations) = count_allocations(|| {
        for n in 10..10_010 {
            step(&mut session, n, &mut keys, &mut bytes);
        }
    });
    assert_eq!(allocations, 0);
    assert!(keys >= 10_010 / 144, "key frames went through the shaper's join: {keys}");
    assert!(bytes > 0);
}
