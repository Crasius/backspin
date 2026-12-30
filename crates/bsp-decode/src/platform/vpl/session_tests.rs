//! The oneVPL decoder against a fake runtime: the function tables filled
//! with Rust functions that record what the session hands them, hold frames back, answer busy or
//! in execution, and hand out surfaces with an interface of their own. Without an Intel GPU
//! this is what proves the session's side of the API: the hardware-only check, `DecodeHeader`,
//! the refusals the queries tell apart, `Init`, the async decode with `MFX_ERR_MORE_DATA`,
//! `MFX_ERR_MORE_SURFACE` and a busy device, the drain, the flush and the surfaces' release.

use std::cell::RefCell;
use std::collections::VecDeque;

use bsp_model::clip::VideoCodec;
use bsp_model::control::CodecSupport;
use bsp_sdk::vpl::library::{Api, DecodeApi, VplLibrary};
use bsp_sdk::vpl::vpl_sys::{
    Bitstream, EncodeCtrl, FrameAllocator, FrameData, FrameSurface1, FrameSurfaceInterface, Hdl,
    Impl, InitializationParam, MFX_BITSTREAM_COMPLETE_FRAME, MFX_CODEC_AVC, MFX_ERR_MORE_DATA,
    MFX_ERR_MORE_SURFACE, MFX_ERR_NONE, MFX_ERR_UNSUPPORTED, MFX_FOURCC_AYUV, MFX_FOURCC_NV12,
    MFX_FOURCC_P010, MFX_FOURCC_Y410, MFX_IOPATTERN_OUT_SYSTEM_MEMORY, MFX_MAP_READ,
    MFX_WRN_DEVICE_BUSY, MFX_WRN_IN_EXECUTION, MFX_WRN_PARTIAL_ACCELERATION, Session, Status,
    SyncPoint, Version, VideoParam,
};

use super::full_chroma_on;
use super::runtime::Runtime;
use super::session::{DRAIN_WAIT_MS, STEPS, VplSession};
use super::stream::Stream;
use crate::decoder::{Decoded, EVERY, Output, Session as _};
use crate::error::{DecodeError, Refusal, RuntimeState};
use crate::gpu::Backend;

/// `MFX_IMPL_VIA_D3D11` and `MFX_IMPL_VIA_ANY`, the flags above the base type.
const VIA_D3D11: Impl = 0x0300;
const VIA_ANY: Impl = 0x0100;

/// The stream of most tests: H.264, 4 x 2, 8-bit 4:2:0.
const STREAM: Stream =
    Stream { codec: VideoCodec::H264, width: 4, height: 2, bit_depth: 8, full_chroma: false };
const HEADER: [u8; 8] = [0, 0, 0, 1, 0x67, 0x64, 0, 0x29];

/// One surface the fake hands out, with its pixels and its interface; the surface is first, so
/// the session's pointer to it is a pointer to this.
#[repr(C)]
struct FakeSurface {
    surface: FrameSurface1,
    interface: FrameSurfaceInterface,
    pixels: Vec<u8>,
    pitch: usize,
    /// Where the planes start in `pixels`: Y, UV, V.
    planes: [usize; 3],
    released: bool,
}

/// The fake runtime's script and record, one per test thread.
struct Fake {
    // The script.
    start_answer: Status,
    implementation: Impl,
    header_answer: Status,
    refuse: fn(&VideoParam) -> bool,
    partial_query: bool,
    init_answer: Status,
    /// Frames held back until later sends or the end of the stream.
    hold: usize,
    busy: u32,
    /// The pauses the session took for a busy device.
    pauses: usize,
    more_surface: u32,
    in_execution: u32,
    // The record.
    started: Option<(u32, u32)>,
    header: Option<Vec<u8>>,
    queried: Vec<VideoParam>,
    inited: Option<VideoParam>,
    resets: usize,
    bitstreams: Vec<(Vec<u8>, u64, u16)>,
    ends: usize,
    held: VecDeque<u64>,
    /// Boxed: the session holds pointers into each surface while the list grows.
    #[expect(clippy::vec_box, reason = "each surface must keep its address as the list grows")]
    surfaces: Vec<Box<FakeSurface>>,
    syncs: Vec<u32>,
    maps: usize,
    unmaps: usize,
    decoder_closed: bool,
    closed: bool,
}

impl Fake {
    const fn new() -> Self {
        Self {
            start_answer: MFX_ERR_NONE,
            implementation: 0x0002 | VIA_D3D11,
            header_answer: MFX_ERR_NONE,
            refuse: |_| false,
            partial_query: false,
            init_answer: MFX_ERR_NONE,
            hold: 0,
            busy: 0,
            pauses: 0,
            more_surface: 0,
            in_execution: 0,
            started: None,
            header: None,
            queried: Vec::new(),
            inited: None,
            resets: 0,
            bitstreams: Vec::new(),
            ends: 0,
            held: VecDeque::new(),
            surfaces: Vec::new(),
            syncs: Vec::new(),
            maps: 0,
            unmaps: 0,
            decoder_closed: false,
            closed: false,
        }
    }

    fn released(&self) -> usize {
        self.surfaces.iter().filter(|surface| surface.released).count()
    }
}

thread_local! {
    static FAKE: RefCell<Fake> = const { RefCell::new(Fake::new()) };
}

fn fake<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
    FAKE.with(|fake| f(&mut fake.borrow_mut()))
}

unsafe extern "C" fn initialize(param: InitializationParam, session: *mut Session) -> Status {
    fake(|f| f.started = Some((param.acceleration_mode, param.vendor_impl_id)));
    // SAFETY: the session passes a valid out pointer.
    unsafe { session.write(std::ptr::without_provenance_mut(0x5e55)) };
    fake(|f| f.start_answer)
}

unsafe extern "C" fn close(_session: Session) -> Status {
    fake(|f| f.closed = true);
    MFX_ERR_NONE
}

unsafe extern "C" fn query_version(_session: Session, _version: *mut Version) -> Status {
    MFX_ERR_UNSUPPORTED
}

unsafe extern "C" fn set_handle(_session: Session, _kind: u32, _handle: Hdl) -> Status {
    MFX_ERR_UNSUPPORTED
}

unsafe extern "C" fn set_frame_allocator(_session: Session, _a: *mut FrameAllocator) -> Status {
    MFX_ERR_UNSUPPORTED
}

unsafe extern "C" fn sync_operation(_session: Session, _sync: SyncPoint, wait: u32) -> Status {
    fake(|f| {
        f.syncs.push(wait);
        if f.in_execution > 0 {
            f.in_execution -= 1;
            MFX_WRN_IN_EXECUTION
        } else {
            MFX_ERR_NONE
        }
    })
}

unsafe extern "C" fn unsupported_pair(
    _session: Session,
    _a: *mut VideoParam,
    _b: *mut VideoParam,
) -> Status {
    MFX_ERR_UNSUPPORTED
}

unsafe extern "C" fn unsupported_param(_session: Session, _video: *mut VideoParam) -> Status {
    MFX_ERR_UNSUPPORTED
}

unsafe extern "C" fn encode_frame_async(
    _session: Session,
    _ctrl: *mut EncodeCtrl,
    _surface: *mut FrameSurface1,
    _bitstream: *mut Bitstream,
    _sync: *mut SyncPoint,
) -> Status {
    MFX_ERR_UNSUPPORTED
}

/// The encoder's half of the table: the decoder calls only `MFXInitialize`, `MFXClose` and
/// `MFXVideoCORE_SyncOperation` of it.
const API: Api = Api {
    initialize,
    close,
    query_version,
    set_handle,
    set_frame_allocator,
    sync_operation,
    query: unsupported_pair,
    init: unsupported_param,
    reset: unsupported_param,
    close_encoder: close,
    get_video_param: unsupported_param,
    encode_frame_async,
};

unsafe extern "C" fn query_impl(_session: Session, implementation: *mut Impl) -> Status {
    // SAFETY: the session passes a valid out pointer.
    unsafe { implementation.write(fake(|f| f.implementation)) };
    MFX_ERR_NONE
}

unsafe extern "C" fn decode_header(
    _session: Session,
    bitstream: *mut Bitstream,
    video: *mut VideoParam,
) -> Status {
    // SAFETY: the session passes a live bitstream over its own bytes.
    let bitstream = unsafe { &mut *bitstream };
    // SAFETY: the session passes live parameters.
    let video = unsafe { &mut *video };
    let start = bitstream.data.wrapping_add(bitstream.data_offset as usize);
    // SAFETY: the bitstream names `data_length` bytes at its offset.
    let bytes = unsafe { std::slice::from_raw_parts(start, bitstream.data_length as usize) };
    let answer = fake(|f| {
        f.header = Some(bytes.to_vec());
        f.header_answer
    });
    if answer >= MFX_ERR_NONE {
        // The runtime reads the header: a level and its own idea of the format, which the
        // session puts its output over.
        video.mfx.codec_level = 51;
        video.mfx.frame_info.fourcc = MFX_FOURCC_P010;
    }
    answer
}

unsafe extern "C" fn query(
    _session: Session,
    asked: *mut VideoParam,
    out: *mut VideoParam,
) -> Status {
    // SAFETY: the session passes two live parameter sets.
    let asked = unsafe { &*asked };
    // SAFETY: as above.
    let out = unsafe { &mut *out };
    fake(|f| {
        f.queried.push(*asked);
        if (f.refuse)(asked) {
            out.mfx.codec_id = 0;
            MFX_ERR_UNSUPPORTED
        } else {
            *out = *asked;
            if f.partial_query { MFX_WRN_PARTIAL_ACCELERATION } else { MFX_ERR_NONE }
        }
    })
}

unsafe extern "C" fn init(_session: Session, video: *mut VideoParam) -> Status {
    // SAFETY: the session passes live parameters.
    let video = unsafe { *video };
    fake(|f| {
        f.inited = Some(video);
        f.init_answer
    })
}

unsafe extern "C" fn reset(_session: Session, _video: *mut VideoParam) -> Status {
    fake(|f| f.resets += 1);
    MFX_ERR_NONE
}

unsafe extern "C" fn close_decoder(_session: Session) -> Status {
    fake(|f| f.decoder_closed = true);
    MFX_ERR_NONE
}

/// The fake's frame of `pts` in the format of the init, at a pitch of 16 bytes a row more.
fn fake_surface(video: &VideoParam, pts: u64) -> Box<FakeSurface> {
    let info = video.mfx.frame_info;
    let (width, height) = (usize::from(info.crop_w), usize::from(info.crop_h));
    let value = u8::try_from(pts % 50).unwrap();
    let (pitch, pixels, planes) = match info.fourcc {
        MFX_FOURCC_NV12 => {
            let pitch = width + 16;
            let mut pixels = vec![0xee; pitch * height + pitch * height.div_ceil(2)];
            for (row, line) in pixels.chunks_mut(pitch).enumerate() {
                for (x, byte) in line.iter_mut().take(width).enumerate() {
                    *byte = if row < height {
                        value * 4 + u8::try_from(x).unwrap()
                    } else if x % 2 == 0 {
                        100 + value
                    } else {
                        200 + value
                    };
                }
            }
            (pitch, pixels, [0, pitch * height, 0])
        }
        MFX_FOURCC_AYUV => {
            let pitch = 4 * width + 16;
            let mut pixels = vec![0xee; pitch * height];
            for line in pixels.chunks_mut(pitch) {
                for pixel in line.chunks_mut(4).take(width) {
                    pixel.copy_from_slice(&[200 + value, 100 + value, value, 255]);
                }
            }
            (pitch, pixels, [0, 0, 0])
        }
        other => panic!("the fake draws no {other:#x}"),
    };
    let interface = FrameSurfaceInterface {
        context: std::ptr::without_provenance_mut(0xc0),
        version: 0,
        reserved1: [0; 3],
        add_ref: surface_none,
        release: release_surface,
        get_ref_counter: std::ptr::null_mut(),
        map: map_surface,
        unmap: unmap_surface,
        get_native_handle: std::ptr::null_mut(),
        get_device_handle: std::ptr::null_mut(),
        synchronize: surface_with_none,
        on_complete: std::ptr::null_mut(),
        query_interface: std::ptr::null_mut(),
        reserved2: [std::ptr::null_mut(); 2],
    };
    let data = FrameData {
        ext_param: std::ptr::null_mut(),
        num_ext_param: 0,
        reserved: [0; 9],
        mem_type: 0,
        pitch_high: 0,
        time_stamp: pts,
        frame_order: 0,
        locked: 0,
        pitch_low: 0,
        y: std::ptr::null_mut(),
        uv: std::ptr::null_mut(),
        v: std::ptr::null_mut(),
        a: std::ptr::null_mut(),
        mem_id: std::ptr::null_mut(),
        corrupted: 0,
        data_flag: 0,
    };
    let surface = FrameSurface1 {
        frame_interface: std::ptr::null_mut(),
        version: 0,
        reserved1: [0; 3],
        info,
        data,
    };
    let mut fake =
        Box::new(FakeSurface { surface, interface, pixels, pitch, planes, released: false });
    fake.surface.frame_interface = &raw mut fake.interface;
    fake
}

unsafe extern "C" fn surface_none(_surface: *mut FrameSurface1) -> Status {
    MFX_ERR_NONE
}

unsafe extern "C" fn surface_with_none(_surface: *mut FrameSurface1, _with: u32) -> Status {
    MFX_ERR_NONE
}

unsafe extern "C" fn map_surface(surface: *mut FrameSurface1, flags: u32) -> Status {
    assert_eq!(flags, MFX_MAP_READ);
    // SAFETY: every surface the fake hands out is the first field of a live `FakeSurface`.
    let fake_surface = unsafe { &mut *surface.cast::<FakeSurface>() };
    assert!(!fake_surface.released, "a released surface is mapped");
    let base = fake_surface.pixels.as_mut_ptr();
    let [y, uv, v] = fake_surface.planes;
    let data = &mut fake_surface.surface.data;
    data.y = base.wrapping_add(y);
    data.uv = base.wrapping_add(uv);
    data.v = base.wrapping_add(v);
    data.pitch_low = u16::try_from(fake_surface.pitch).unwrap();
    fake(|f| f.maps += 1);
    MFX_ERR_NONE
}

unsafe extern "C" fn unmap_surface(surface: *mut FrameSurface1) -> Status {
    // SAFETY: as in `map_surface`.
    let data = unsafe { &mut (*surface).data };
    (data.y, data.uv, data.v) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    fake(|f| f.unmaps += 1);
    MFX_ERR_NONE
}

unsafe extern "C" fn release_surface(surface: *mut FrameSurface1) -> Status {
    // SAFETY: as in `map_surface`.
    let fake_surface = unsafe { &mut *surface.cast::<FakeSurface>() };
    assert!(!fake_surface.released, "a surface is released twice");
    fake_surface.released = true;
    MFX_ERR_NONE
}

unsafe extern "C" fn decode_frame_async(
    _session: Session,
    bitstream: *mut Bitstream,
    work: *mut FrameSurface1,
    out: *mut *mut FrameSurface1,
    sync: *mut SyncPoint,
) -> Status {
    assert!(work.is_null(), "the runtime allocates the output surfaces");
    let answer = fake(|f| {
        if f.busy > 0 {
            f.busy -= 1;
            return Some(MFX_WRN_DEVICE_BUSY);
        }
        if f.more_surface > 0 {
            f.more_surface -= 1;
            return Some(MFX_ERR_MORE_SURFACE);
        }
        None
    });
    if let Some(answer) = answer {
        return answer;
    }
    if bitstream.is_null() {
        fake(|f| f.ends += 1);
    } else {
        // SAFETY: the session passes a live bitstream over its own bytes.
        let bitstream = unsafe { &mut *bitstream };
        let start = bitstream.data.wrapping_add(bitstream.data_offset as usize);
        // SAFETY: the bitstream names `data_length` bytes at its offset.
        let bytes = unsafe { std::slice::from_raw_parts(start, bitstream.data_length as usize) };
        let (pts, flag) = (bitstream.time_stamp, bitstream.data_flag);
        fake(|f| {
            f.bitstreams.push((bytes.to_vec(), pts, flag));
            f.held.push_back(pts);
        });
        bitstream.data_offset += bitstream.data_length;
        bitstream.data_length = 0;
        if fake(|f| f.held.len() <= f.hold) {
            return MFX_ERR_MORE_DATA;
        }
    }
    let Some(pts) = fake(|f| f.held.pop_front()) else {
        return MFX_ERR_MORE_DATA;
    };
    let video = fake(|f| f.inited.expect("a decode before the init"));
    let mut surface = fake_surface(&video, pts);
    let pointer = (&raw mut surface.surface).cast::<FrameSurface1>();
    fake(|f| f.surfaces.push(surface));
    // SAFETY: the session passes valid out pointers.
    unsafe { out.write(pointer) };
    // SAFETY: as above.
    unsafe { sync.write(pointer.cast()) };
    MFX_ERR_NONE
}

const DECODE: DecodeApi = DecodeApi {
    query_impl,
    decode_header,
    query,
    init,
    reset,
    close: close_decoder,
    decode_frame_async,
};

fn open(stream: Stream, header: &[u8]) -> Result<VplSession, DecodeError> {
    VplSession::open_on(VplLibrary::fake(API), DECODE, 3, stream, header, || {
        fake(|f| f.pauses += 1);
    })
}

/// The fake's picture of `pts` for the 4 x 2 NV12 stream, as the seam hands it out.
fn nv12_picture(pts: u8) -> Vec<u8> {
    let luma = [0, 1, 2, 3].map(|x| pts * 4 + x);
    [&luma[..], &luma, &[100 + pts; 2], &[200 + pts; 2]].concat()
}

fn host(output: Option<Output>) -> (i64, Vec<u8>) {
    match output.and_then(|output| output.frame) {
        Some(Decoded::Host(frame)) => {
            let planes = [bsp_media::Plane::Y, bsp_media::Plane::U, bsp_media::Plane::V];
            let data = planes.iter().flat_map(|&p| frame.plane(p).unwrap().data.to_vec()).collect();
            (frame.pts(), data)
        }
        Some(Decoded::Video { .. } | Decoded::Texture { .. }) => {
            panic!("oneVPL hands out frames in system memory")
        }
        None => panic!("no frame"),
    }
}

/// An H.264 sample with one NAL unit, its length in front (MP4).
fn sample(byte: u8) -> Vec<u8> {
    vec![0, 0, 0, 3, 0x65, 0x88, byte]
}

#[test]
fn a_software_implementation_is_refused_before_anything_decodes() {
    fake(|f| f.implementation = 0x0001 | VIA_ANY);
    let refused = open(STREAM, &HEADER).map(|_| ());
    assert_eq!(refused, Err(DecodeError::Runtime(RuntimeState::Missing)));
    fake(|f| {
        assert_eq!(f.header, None, "no DecodeHeader on a software session");
        assert!(f.queried.is_empty() && f.inited.is_none());
        assert!(f.closed, "the session is closed again");
    });
}

#[test]
fn a_runtime_that_does_not_start_asks_for_a_driver_update() {
    fake(|f| f.start_answer = -1);
    assert_eq!(
        open(STREAM, &HEADER).map(|_| ()),
        Err(DecodeError::Runtime(RuntimeState::Init(-1)))
    );
}

#[test]
fn the_open_reads_the_header_queries_and_inits_on_the_adapter_in_system_memory() {
    let session = open(STREAM, &HEADER).unwrap();
    fake(|f| {
        assert_eq!(f.started, Some((0x0300, 3)), "D3D11 on the adapter's DXGI index");
        assert_eq!(f.header.as_deref(), Some(&HEADER[..]));
        let video = f.inited.unwrap();
        assert_eq!(video.mfx.codec_id, MFX_CODEC_AVC);
        assert_eq!(video.mfx.codec_level, 51, "what DecodeHeader read stays");
        let info = video.mfx.frame_info;
        assert_eq!(info.fourcc, MFX_FOURCC_NV12, "our output over the header's");
        assert_eq!((info.width, info.height, info.crop_w, info.crop_h), (16, 16, 4, 2));
        assert_eq!(video.io_pattern, MFX_IOPATTERN_OUT_SYSTEM_MEMORY);
        assert_eq!(video.async_depth, 1);
        assert_eq!(f.queried.len(), 1, "one query for a stream it takes");
        assert!(!f.decoder_closed && !f.closed);
    });
    drop(session);
    fake(|f| assert!(f.decoder_closed && f.closed, "drop closes the decoder and the session"));
}

#[test]
fn a_stream_without_a_header_opens_from_its_record() {
    let stream = Stream { codec: VideoCodec::Av1, bit_depth: 10, ..STREAM };
    let _session = open(stream, &[]).unwrap();
    fake(|f| {
        assert_eq!(f.header, None);
        assert_eq!(f.inited.unwrap().mfx.frame_info.fourcc, MFX_FOURCC_P010);
        assert_eq!(f.inited.unwrap().mfx.frame_info.shift, 1);
    });
}

fn refusal(stream: Stream, refuse: fn(&VideoParam) -> bool) -> Result<(), DecodeError> {
    fake(|f| f.refuse = refuse);
    let opened = open(stream, &HEADER).map(|_| ());
    fake(|f| assert!(f.inited.is_none(), "no init after a refusal"));
    opened
}

fn refused(stream: Stream, why: Refusal) -> Result<(), DecodeError> {
    let Stream { codec, full_chroma, bit_depth, .. } = stream;
    Err(DecodeError::Refused { codec, full_chroma, bit_depth, why })
}

#[test]
fn a_refused_codec_is_told_apart_from_a_refused_size() {
    let everything = |_: &VideoParam| true;
    assert_eq!(refusal(STREAM, everything), refused(STREAM, Refusal::Codec));
    let big = Stream { width: 7680, height: 4320, ..STREAM };
    let above_4k = |video: &VideoParam| video.mfx.frame_info.crop_w > 3840;
    std::thread::spawn(move || assert_eq!(refusal(big, above_4k), refused(big, Refusal::Size)))
        .join()
        .unwrap();
}

#[test]
fn a_refused_four_four_four_or_bit_depth_names_what_the_card_lacks() {
    let full = Stream { full_chroma: true, ..STREAM };
    let packed = |video: &VideoParam| {
        matches!(video.mfx.frame_info.fourcc, MFX_FOURCC_AYUV | MFX_FOURCC_Y410)
    };
    assert_eq!(refusal(full, packed), refused(full, Refusal::FullChroma));
    let ten = Stream { codec: VideoCodec::Hevc, bit_depth: 10, ..STREAM };
    let ten_bit = |video: &VideoParam| video.mfx.frame_info.fourcc == MFX_FOURCC_P010;
    std::thread::spawn(move || assert_eq!(refusal(ten, ten_bit), refused(ten, Refusal::BitDepth)))
        .join()
        .unwrap();
}

#[test]
fn partial_acceleration_is_the_cpu_and_refused_at_the_query_and_the_init() {
    fake(|f| f.partial_query = true);
    assert_eq!(open(STREAM, &HEADER).map(|_| ()), refused(STREAM, Refusal::Codec));
    std::thread::spawn(|| {
        fake(|f| f.init_answer = MFX_WRN_PARTIAL_ACCELERATION);
        assert_eq!(open(STREAM, &HEADER).map(|_| ()), refused(STREAM, Refusal::Codec));
        fake(|f| assert!(f.decoder_closed, "the decoder made is closed again"));
    })
    .join()
    .unwrap();
}

#[test]
fn a_header_or_an_init_that_fails_fails_the_open() {
    fake(|f| f.header_answer = MFX_ERR_UNSUPPORTED);
    assert_eq!(open(STREAM, &HEADER).map(|_| ()), refused(STREAM, Refusal::Codec));
    std::thread::spawn(|| {
        fake(|f| f.init_answer = -15);
        let failed =
            DecodeError::Failed { backend: Backend::Vpl, call: "MFXVideoDECODE_Init", code: -15 };
        assert_eq!(open(STREAM, &HEADER).map(|_| ()), Err(failed));
        fake(|f| assert!(!f.decoder_closed && f.closed, "no decoder to close, the session closes"));
    })
    .join()
    .unwrap();
}

#[test]
fn a_sample_decodes_into_a_host_frame_with_the_header_in_front_of_the_first_only() {
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    let mut first = sample(1);
    session.send(&mut first, 0, EVERY).unwrap();
    assert_eq!(host(session.receive(EVERY).unwrap()), (0, nv12_picture(0)));
    session.send(&mut sample(2), 1, EVERY).unwrap();
    assert_eq!(host(session.receive(EVERY).unwrap()), (1, nv12_picture(1)));
    assert!(session.receive(EVERY).unwrap().is_none());
    fake(|f| {
        let annex_b = [0, 0, 0, 1, 0x65, 0x88];
        let expected_first = [&HEADER[..], &annex_b, &[1]].concat();
        assert_eq!(f.bitstreams[0], (expected_first, 0, MFX_BITSTREAM_COMPLETE_FRAME));
        assert_eq!(
            f.bitstreams[1],
            ([&annex_b[..], &[2]].concat(), 1, MFX_BITSTREAM_COMPLETE_FRAME)
        );
        assert_eq!((f.maps, f.unmaps, f.released()), (2, 2, 2), "mapped, unmapped, released");
    });
}

#[test]
fn an_unwanted_frame_comes_out_unread_and_its_surface_goes_back() {
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    for pts in 0..3 {
        session.send(&mut sample(1), pts, EVERY).unwrap();
    }
    let mut got = Vec::new();
    while let Some(output) = session.drain(&|pts| pts == 1).unwrap() {
        got.push((output.pts, output.frame.is_some()));
    }
    assert_eq!(got, [(0, false), (1, true), (2, false)]);
    fake(|f| assert_eq!((f.maps, f.unmaps, f.released()), (1, 1, 3)));
}

#[test]
fn frames_held_back_come_out_with_later_sends_and_the_drain_ends_the_stream() {
    fake(|f| f.hold = 2);
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    for pts in 0..3 {
        session.send(&mut sample(3), pts, EVERY).unwrap();
        let out = session.receive(EVERY).unwrap();
        assert_eq!(out.is_some(), pts == 2, "MFX_ERR_MORE_DATA holds sample {pts}");
        if let Some(frame) = out {
            assert_eq!(frame.pts, 0);
        }
    }
    fake(|f| assert_eq!(f.ends, 0, "nothing ends the stream while frames are in flight"));
    assert_eq!(host(session.drain(EVERY).unwrap()).0, 1);
    assert_eq!(host(session.drain(EVERY).unwrap()).0, 2);
    assert!(session.drain(EVERY).unwrap().is_none());
    fake(|f| {
        assert_eq!(f.ends, 3, "two frames, then MFX_ERR_MORE_DATA");
        assert_eq!(f.syncs.last(), Some(&DRAIN_WAIT_MS), "the drain waits");
    });
    // After the end only a flush starts the stream again.
    assert!(session.send(&mut sample(4), 3, EVERY).unwrap_err().is_failure());
    session.flush().unwrap();
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(5), 9, EVERY).unwrap();
    fake(|f| assert_eq!(f.resets, 1));
}

#[test]
fn a_stream_without_reordering_drains_without_ending() {
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(1), 0, EVERY).unwrap();
    assert_eq!(host(session.drain(EVERY).unwrap()).0, 0);
    assert!(session.drain(EVERY).unwrap().is_none());
    session.send(&mut sample(2), 1, EVERY).unwrap();
    assert_eq!(host(session.receive(EVERY).unwrap()).0, 1);
    fake(|f| assert_eq!(f.ends, 0, "every sample's frame came out, so nothing ends"));
}

#[test]
fn more_surface_and_a_busy_device_call_again_and_in_execution_waits_for_the_next_receive() {
    fake(|f| (f.busy, f.more_surface, f.in_execution) = (1, 1, 1));
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(1), 7, EVERY).unwrap();
    assert!(session.receive(EVERY).unwrap().is_none(), "MFX_WRN_IN_EXECUTION");
    assert_eq!(host(session.receive(EVERY).unwrap()).0, 7);
    fake(|f| {
        assert_eq!(f.bitstreams.len(), 1, "the sample went in once");
        assert_eq!(f.syncs, [0, 0], "receive never waits");
        assert_eq!(f.pauses, 1, "one for the busy answer");
    });
}

#[test]
fn a_device_that_stays_busy_fails_the_sample_instead_of_spinning() {
    fake(|f| f.busy = u32::MAX);
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    let failed = session.send(&mut sample(1), 0, EVERY).unwrap_err();
    let busy = i64::from(MFX_WRN_DEVICE_BUSY);
    let expected = DecodeError::Failed {
        backend: Backend::Vpl,
        call: "MFXVideoDECODE_DecodeFrameAsync",
        code: busy,
    };
    assert_eq!(failed, expected);
    assert_eq!(fake(|f| f.pauses), STEPS, "one per call");
}

#[test]
fn a_flush_and_a_drop_release_the_frames_in_flight() {
    let mut session = open(STREAM, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(1), 0, EVERY).unwrap();
    session.flush().unwrap();
    fake(|f| assert_eq!((f.released(), f.maps, f.resets), (1, 0, 1), "released unread"));
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(2), 0, EVERY).unwrap();
    drop(session);
    fake(|f| assert_eq!(f.released(), 2));
}

#[test]
fn a_four_four_four_stream_comes_out_as_three_full_planes() {
    let full = Stream { full_chroma: true, ..STREAM };
    let mut session = open(full, &HEADER).unwrap();
    session.prime(&HEADER).unwrap();
    session.send(&mut sample(1), 5, EVERY).unwrap();
    let (pts, data) = host(session.receive(EVERY).unwrap());
    assert_eq!(pts, 5);
    assert_eq!(data, [[5; 8], [105; 8], [205; 8]].concat());
}

#[test]
fn the_four_four_four_answer_comes_from_the_queries() {
    let ask = |refuse: fn(&VideoParam) -> bool| {
        std::thread::spawn(move || {
            fake(|f| f.refuse = refuse);
            let runtime = Runtime::start(VplLibrary::fake(API), DECODE, 0).unwrap();
            full_chroma_on(&runtime)
        })
        .join()
        .unwrap()
    };
    let all = ask(|_| false);
    assert_eq!([all.av1, all.hevc, all.h264], [CodecSupport::TenBit; 3]);
    let eight = ask(|video| video.mfx.frame_info.fourcc == MFX_FOURCC_Y410);
    assert_eq!([eight.av1, eight.hevc, eight.h264], [CodecSupport::EightBit; 3]);
    let none = ask(|video| video.mfx.frame_info.fourcc == MFX_FOURCC_AYUV);
    assert_eq!(none.h264, CodecSupport::No);
}
