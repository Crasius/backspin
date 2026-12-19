//! GPU tests of the AMF encoder on synthetic frames (rule `testing`; ignored by default,
//! they need an AMD GPU and must not run while a game uses the GPU). Every test runs once per
//! codec the GPU encodes ([`codecs`]) and names the codec in what it prints:
//!
//! `cargo test -p bsp-encode --test amf_gpu -- --ignored --test-threads=1 --nocapture`
//!
//! Each test makes its own D3D11 device on the AMD adapter, its own textures and a moving
//! gradient; nothing captures a screen or a window. What a test reads back of its stream it
//! decodes with AMF on the same adapter (module `decode`). The tests of the sharper
//! regions are the module `regions`.

mod decode;
#[expect(dead_code, reason = "`Pattern::frames` serves the NVENC full-chroma tests")]
mod platform;
#[path = "amf/regions.rs"]
mod regions;

use std::time::Duration;

use bsp_encode::nal::{self, H264_SPS, HEVC_SPS};
use bsp_encode::{
    DrainWait, EncodeError, EncodedPacket, Encoder, EncoderConfig, InputFormat, InputId,
    KeyframeRequest, RateChange, StreamLevel, SubmitOutcome,
};
use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, EncoderBackend};
use bsp_model::settings::{RateControl, SharpRegion, SharpRegions};
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_testkit::{CountingAllocator, Watchdog, count_allocations};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use platform::{Gpu, Pattern};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const FPS: u32 = 60;
/// Textures in the pool: one more than the frames in flight, so the next one is always free.
const POOL: usize = bsp_encode::DEFAULT_QUEUE_DEPTH + 1;
const DEADLINE: Duration = Duration::from_mins(5);
/// H.264's and HEVC's access unit delimiter `nal_unit_type` (never written).
const H264_AUD: u8 = 9;
const HEVC_AUD: u8 = 35;

fn config(codec: VideoCodec, format: InputFormat, rate_control: RateControl) -> EncoderConfig {
    EncoderConfig {
        codec,
        width: WIDTH,
        height: HEIGHT,
        frame_rate: FrameRate::fps(FPS),
        rate_control,
        format,
        queue_depth: bsp_encode::DEFAULT_QUEUE_DEPTH,
        regions: SharpRegions::NONE,
        level: None,
        backend: EncoderBackend::Amf,
    }
}

fn cbr(mbps: u32) -> RateControl {
    RateControl::Bitrate(Bitrate::from_mbps(mbps))
}

/// What the AMD GPU's encoder offers: the backend rule picks AMF for it.
fn support() -> EncodeSupport {
    let support =
        bsp_encode::encode_support(&Gpu::of(platform::AMD).device).expect("AMF answers its codecs");
    assert_eq!(support.backend, EncoderBackend::Amf, "the rule's backend of an AMD GPU");
    support
}

/// The codecs the tests run for: every one the GPU encodes.
fn codecs() -> Vec<VideoCodec> {
    let codecs: Vec<VideoCodec> = support().offered().collect();
    assert!(!codecs.is_empty(), "this GPU's AMF lists no codec");
    codecs
}

fn level_and_tier(codec: VideoCodec, header: &[u8]) -> StreamLevel {
    StreamLevel::of_header(codec, header).expect("level and tier")
}

/// The parameter sets a keyframe packet carries in band, with four-byte start codes. AV1 is
/// not offered by the GPU these tests ran on; its sequence header would be checked as NVENC's.
fn in_band_header(codec: VideoCodec, packet: &[u8]) -> Vec<u8> {
    nal::parameter_sets(codec, packet)
}

/// An open encoder with its device, pool and pattern.
struct Rig {
    gpu: Gpu,
    encoder: Encoder,
    pool: Vec<(ID3D11Texture2D, InputId)>,
    pattern: Pattern,
    frame_duration: TimeSpan,
}

impl Rig {
    fn open(config: EncoderConfig) -> Result<Self, EncodeError> {
        Self::with_pattern(config, Pattern::new(config.width, config.height, config.format))
    }

    fn with_pattern(config: EncoderConfig, pattern: Pattern) -> Result<Self, EncodeError> {
        let gpu = Gpu::of(platform::AMD);
        let mut encoder = Encoder::open(&gpu.device, config)?;
        assert_eq!(encoder.backend(), EncoderBackend::Amf);
        let mut pool = Vec::with_capacity(POOL);
        for _ in 0..POOL {
            let texture = gpu.texture(config.width, config.height, config.format);
            let input = encoder.register(&texture)?;
            pool.push((texture, input));
        }
        Ok(Self { gpu, encoder, pool, pattern, frame_duration: config.frame_rate.frame_duration() })
    }

    fn pts(&self, frame: usize) -> Timestamp {
        Timestamp::from_hns(self.frame_duration.as_hns() * i64::try_from(frame).expect("frame"))
    }

    /// Uploads and submits frame `frame`, draining (waiting if needed) until its texture and an
    /// output slot are free; packets go to `on_packet`. A `Busy` answer (AMF's input queue is
    /// full) drains the oldest packet and submits again.
    fn encode_frame(
        &mut self,
        frame: usize,
        keyframe: KeyframeRequest,
        on_packet: &mut impl FnMut(EncodedPacket<'_>),
    ) {
        let (texture, input) = &self.pool[frame % POOL];
        let input = *input;
        let wait = DrainWait::Oldest(TimeSpan::from_millis(1000));
        while self.encoder.input_busy(input) || self.encoder.in_flight() == self.encoder.capacity()
        {
            self.encoder.drain(wait, &mut *on_packet).expect("drain");
        }
        self.gpu.upload(texture, &self.pattern, frame);
        let pts = self.pts(frame);
        while self.encoder.submit(input, pts, keyframe).expect("submit") == SubmitOutcome::Busy {
            self.encoder.drain(wait, &mut *on_packet).expect("drain");
        }
        self.encoder.drain(DrainWait::Never, &mut *on_packet).expect("drain");
    }
}

/// A packet copied out of the drain callback.
struct Packet {
    data: Vec<u8>,
    pts: Timestamp,
    keyframe: bool,
}

fn keep(packets: &mut Vec<Packet>) -> impl FnMut(EncodedPacket<'_>) + '_ {
    |p: EncodedPacket<'_>| {
        packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
    }
}

/// Encodes `frames` frames and returns every packet in output order and the session's header.
fn encode(config: EncoderConfig, frames: usize, forced: &[usize]) -> (Vec<Packet>, Vec<u8>) {
    let mut rig = Rig::open(config).expect("open the encoder");
    let mut packets = Vec::with_capacity(frames);
    let mut on_packet = keep(&mut packets);
    for frame in 0..frames {
        let request =
            if forced.contains(&frame) { KeyframeRequest::Force } else { KeyframeRequest::Auto };
        rig.encode_frame(frame, request, &mut on_packet);
    }
    let sequence_header = rig.encoder.sequence_header().expect("sequence header");
    rig.encoder.finish(&mut on_packet).expect("finish");
    drop(on_packet);
    (packets, sequence_header)
}

/// Checks every packet of `codec`: in submit order (no B pictures reorder them), one picture in
/// one slice, a keyframe where AMF says so, the parameter sets on keyframes only, no access unit
/// delimiter. Returns the frames that are keyframes.
fn check_stream(codec: VideoCodec, packets: &[Packet], frame_duration: TimeSpan) -> Vec<usize> {
    let aud = if codec == VideoCodec::H264 { H264_AUD } else { HEVC_AUD };
    let mut keyframes = Vec::new();
    for (frame, packet) in packets.iter().enumerate() {
        let expected_pts = frame_duration.as_hns() * i64::try_from(frame).expect("frame");
        assert_eq!(packet.pts.as_hns(), expected_pts, "packet {frame} out of submit order");
        let unit = nal::inspect(codec, &packet.data);
        assert_eq!(unit.slices, 1, "{codec:?} packet {frame}: one picture, in one slice");
        assert_eq!(
            unit.idr, packet.keyframe,
            "{codec:?} packet {frame}: AMF and the stream disagree"
        );
        assert_eq!(
            unit.parameter_sets, packet.keyframe,
            "{codec:?} packet {frame}: sets on keys only"
        );
        assert!(
            nal::nals(codec, &packet.data).all(|n| n.kind != aud),
            "{codec:?} packet {frame}: an access unit delimiter"
        );
        if packet.keyframe {
            keyframes.push(frame);
        }
    }
    keyframes
}

/// The profile the first sequence parameter set of `header` names: H.264's `profile_idc` (100
/// is High), HEVC's `general_profile_idc` (1 Main, 2 Main 10).
fn profile(codec: VideoCodec, header: &[u8]) -> u8 {
    let kind = if codec == VideoCodec::H264 { H264_SPS } else { HEVC_SPS };
    let sps = nal::nals(codec, header).find(|n| n.kind == kind).expect("a sequence parameter set");
    match codec {
        // NAL header, then profile_idc.
        VideoCodec::H264 => sps.bytes[1],
        // Two bytes of NAL header, one of ids, then profile space, tier and profile_idc.
        VideoCodec::Hevc | VideoCodec::Av1 => sps.bytes[3] & 0x1f,
    }
}

/// What the AMD adapter's own decoder (AMF) reads of a stream under its `header`: codec,
/// profile, the size and pixel format every frame decodes to, and the frames decoded.
fn read_back(codec: VideoCodec, header: &[u8], packets: &[Packet]) -> String {
    let name = if codec == VideoCodec::H264 { "h264" } else { "hevc" };
    let profile = match (codec, profile(codec, header)) {
        (VideoCodec::H264, 100) => "High".to_owned(),
        (VideoCodec::Hevc, 1) => "Main".to_owned(),
        (VideoCodec::Hevc, 2) => "Main 10".to_owned(),
        (_, other) => format!("profile_idc {other}"),
    };
    let (mut shape, mut frames) = (None, 0_usize);
    let stream = packets.iter().map(|p| p.data.as_slice());
    decode::frames(Gpu::of(platform::AMD).luid, codec, header, stream, |_, frame| {
        let chroma = frame.plane(bsp_media::Plane::U).expect("a chroma plane").width;
        let full = chroma == frame.width();
        let this = (frame.width(), frame.height(), frame.bit_depth(), full);
        assert_eq!(*shape.get_or_insert(this), this, "{codec:?}: every frame one shape");
        frames += 1;
    });
    let (width, height, depth, full) = shape.expect("a frame");
    let chroma = if full { "444" } else { "420" };
    let depth = if depth > 8 { format!("{depth}le") } else { String::new() };
    format!("{name},{profile},{width},{height},yuv{chroma}p{depth},{frames}")
}

/// What this GPU's AMF lists, printed for the report; the rule picks AMF; each listed codec
/// opens; H.264 never records 10-bit.
#[test]
#[ignore = "gpu: AMD"]
fn the_gpu_lists_its_codecs_and_the_rule_picks_amf() {
    let _watchdog = Watchdog::new("codecs", DEADLINE);
    let support = support();
    println!("AMF on this GPU: {support:?}");
    for codec in codecs() {
        let config = EncoderConfig {
            width: 2560,
            height: 1440,
            frame_rate: FrameRate::fps(144),
            ..config(codec, InputFormat::Nv12, cbr(100))
        };
        let rig = Rig::open(config).expect("open");
        let header = rig.encoder.sequence_header().expect("header");
        println!(
            "{codec:?}: opens at 2560x1440 and 144 fps, max {}, header {} bytes, level and tier \
             {:?}, regions {}, completion {:?}",
            rig.encoder.max_size(),
            header.len(),
            level_and_tier(codec, &header),
            rig.encoder.takes_regions(),
            rig.encoder.completion_mode()
        );
    }
    assert!(!support.ten_bit(VideoCodec::H264));
    if support.encodes(VideoCodec::H264) {
        let refused = Rig::open(config(VideoCodec::H264, InputFormat::P010, cbr(20)));
        assert!(
            matches!(refused, Err(EncodeError::TenBitUnsupported(VideoCodec::H264))),
            "H.264 took P010"
        );
    }
}

/// Per codec at 1280 x 720 and 1920 x 1080 at 60 fps and 2560 x 1440 at 144 fps: the stream
/// shape (keyframes on the one-second grid with their sets in band, the same sets
/// out of band, no AUD, no B pictures) and what AMF's decoder reads back: the size, the profile,
/// every frame.
#[test]
#[ignore = "gpu: AMD"]
fn each_size_encodes_the_stream_shape_amf_decodes() {
    let _watchdog = Watchdog::new("sizes", DEADLINE);
    let sizes = [(1280, 720, 60, 10), (1920, 1080, 60, 20), (2560, 1440, 144, 50)];
    for codec in codecs() {
        for (width, height, fps, mbps) in sizes {
            let config = EncoderConfig {
                width,
                height,
                frame_rate: FrameRate::fps(fps),
                ..config(codec, InputFormat::Nv12, cbr(mbps))
            };
            let gop = usize::try_from(fps).unwrap();
            let frames = 2 * gop + 10;
            let (packets, header) = encode(config, frames, &[]);
            assert_eq!(packets.len(), frames);
            let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
            assert_eq!(keyframes, [0, gop, 2 * gop], "{codec:?} {width}x{height}: one-second GOP");
            assert_eq!(nal::parameter_sets(codec, &header), header, "{codec:?}: sets only");
            let units = nal::nals(codec, &header).count();
            assert_eq!(units, if codec == VideoCodec::Hevc { 3 } else { 2 }, "{codec:?}");
            for &frame in &keyframes {
                let in_band = in_band_header(codec, &packets[frame].data);
                assert_eq!(in_band, header, "{codec:?} {width}x{height} keyframe {frame}");
            }
            let expected_profile = if codec == VideoCodec::H264 { 100 } else { 1 };
            assert_eq!(profile(codec, &header), expected_profile, "{codec:?}: High, Main");
            let report = read_back(codec, &header, &packets);
            let name = if codec == VideoCodec::H264 { "h264,High" } else { "hevc,Main" };
            assert_eq!(report, format!("{name},{width},{height},yuv420p,{frames}"), "{codec:?}");
            println!(
                "{codec:?} {width}x{height}@{fps}: AMF decodes {report}, level and tier {:?}",
                level_and_tier(codec, &header)
            );
        }
    }
}

/// The encode time per codec at 1920 x 1080 and 60 fps and at 2560 x 1440 and 144 fps,
/// printed: submit to packet with one frame in flight (the encode itself), and the rate
/// the session keeps with its queue full (frames a second the encoder sustains).
#[test]
#[ignore = "gpu: AMD"]
fn reports_encode_time_at_1080p60_and_1440p144() {
    const FRAMES: usize = 288;
    let _watchdog = Watchdog::new("encode_time", DEADLINE);
    for codec in codecs() {
        for (width, height, fps, mbps) in [(1920, 1080, 60, 20), (2560, 1440, 144, 50)] {
            let config = EncoderConfig {
                width,
                height,
                frame_rate: FrameRate::fps(fps),
                ..config(codec, InputFormat::Nv12, cbr(mbps))
            };
            let mut rig = Rig::open(config).expect("open");
            let wait = DrainWait::Oldest(TimeSpan::from_millis(1000));
            let (mut total, mut worst) = (TimeSpan::ZERO, TimeSpan::ZERO);
            for frame in 0..FRAMES {
                let (texture, input) = &rig.pool[frame % POOL];
                rig.gpu.upload(texture, &rig.pattern, frame);
                let pts = rig.pts(frame);
                let submitted = QpcClock.now();
                rig.encoder.submit(*input, pts, KeyframeRequest::Auto).expect("submit");
                // One query waits a frame period at most (`CompletionMode::Timed`).
                while rig.encoder.drain(wait, |_| {}).expect("drain") == 0 {}
                let latency = QpcClock.now().since(submitted);
                total = total + latency;
                worst = worst.max(latency);
            }
            let started = QpcClock.now();
            for frame in FRAMES..2 * FRAMES {
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut |_| {});
            }
            let took = QpcClock.now().since(started);
            rig.encoder.finish(|_| {}).expect("finish");
            let count = f64::from(u32::try_from(FRAMES).expect("frames"));
            println!(
                "{codec:?} {width}x{height}@{fps}: submit to packet, one frame in flight: mean \
                 {:.2} ms, worst {:.2} ms; queue full: {:.0} frames/s",
                total.as_secs_f64() * 1000.0 / count,
                worst.as_secs_f64() * 1000.0,
                count / took.as_secs_f64()
            );
        }
    }
}

#[test]
#[ignore = "gpu: AMD"]
fn forced_keyframe_and_constant_quality() {
    let _watchdog = Watchdog::new("forced_keyframe", DEADLINE);
    for codec in codecs() {
        let config = config(codec, InputFormat::Nv12, RateControl::Quality(30));
        let (packets, header) = encode(config, 30, &[10]);
        assert_eq!(packets.len(), 30);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        assert_eq!(keyframes, [0, 10], "{codec:?}");
        assert_eq!(in_band_header(codec, &packets[10].data), header, "{codec:?}: forced sets");
    }
}

#[test]
#[ignore = "gpu: AMD"]
fn full_ring_answers_busy_and_takes_nothing() {
    let _watchdog = Watchdog::new("full_ring", DEADLINE);
    for codec in codecs() {
        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr(20))).expect("open");
        let mut count = 0;
        let mut on_packet = |_: EncodedPacket<'_>| count += 1;
        let capacity = rig.encoder.capacity();
        let mut taken = 0;
        for frame in 0..capacity {
            let (texture, input) = &rig.pool[frame];
            rig.gpu.upload(texture, &rig.pattern, frame);
            let pts = rig.pts(frame);
            if rig.encoder.submit(*input, pts, KeyframeRequest::Auto).unwrap()
                == SubmitOutcome::Busy
            {
                assert!(!rig.encoder.input_busy(*input), "a refused frame keeps no mapping");
                break;
            }
            taken += 1;
        }
        let spare = rig.pool[capacity].1;
        let pts = rig.pts(capacity);
        let outcome = rig.encoder.submit(spare, pts, KeyframeRequest::Auto).unwrap();
        assert_eq!(outcome, SubmitOutcome::Busy, "{codec:?}");
        assert!(!rig.encoder.input_busy(spare), "a refused frame keeps no mapping");
        assert_eq!(rig.encoder.in_flight(), taken);
        rig.encoder.finish(&mut on_packet).unwrap();
        assert_eq!(count, taken, "{codec:?}");
        println!("{codec:?}: {taken} of {capacity} frames taken before Busy");
    }
}

/// 10,000 submit and drain steps with a region map on every frame and a change of the regions
/// every 100 frames allocate nothing (PL-03).
#[test]
#[ignore = "gpu: AMD"]
fn steady_state_submit_and_drain_allocate_nothing() {
    const STEPS: usize = 10_000;
    let _watchdog = Watchdog::new("steady_state_allocations", Duration::from_mins(15));
    let centre = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
    let two = SharpRegions::from_slice(&[SharpRegion::CENTRE, regions::OFF_CENTRE]);
    for codec in codecs() {
        let mut config = config(codec, InputFormat::Nv12, cbr(20));
        config.regions = centre;
        let mut rig = Rig::open(config).expect("open");
        let mut packets = 0_usize;
        let mut bytes = 0_usize;
        let mut on_packet = |p: EncodedPacket<'_>| {
            packets += 1;
            bytes += p.data.len();
        };
        for frame in 0..30 {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
        }
        let started = QpcClock.now();
        let ((), allocations) = count_allocations(|| {
            for frame in 30..30 + STEPS {
                if frame % 100 == 0 {
                    rig.encoder.set_regions(if frame % 200 == 0 { two } else { centre });
                }
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
            }
        });
        let took = QpcClock.now().since(started);
        rig.encoder.finish(&mut on_packet).unwrap();
        assert_eq!(packets, 30 + STEPS);
        assert_eq!(allocations, 0, "{codec:?}: submit and drain allocated");
        println!(
            "{codec:?}: {STEPS} frames in steady state with a map and {} region changes, 0 \
             allocations, {bytes} bytes, {took}",
            STEPS / 100
        );
    }
}

/// Megabits per second of each `step` frames of `packets` at `fps`.
#[expect(clippy::cast_precision_loss, reason = "a byte count printed and compared as a rate")]
fn mbps_per_step(packets: &[Packet], step: usize, fps: u32) -> Vec<f64> {
    packets
        .chunks(step)
        .map(|chunk| {
            let bytes: usize = chunk.iter().map(|p| p.data.len()).sum();
            bytes as f64 * 8.0 * f64::from(fps) / chunk.len() as f64 / 1e6
        })
        .collect()
}

/// A new bitrate and a new quality go into the running session without a keyframe; the header
/// after a change is the one the next keyframe carries; a switch of the method needs a reopen.
#[test]
#[ignore = "gpu: AMD"]
fn a_new_rate_control_goes_into_the_running_session() {
    /// Frames per rate control: 1.5 s, so no change falls on a GOP start.
    const STEP: usize = 90;
    let _watchdog = Watchdog::new("rate_control", DEADLINE);
    let ladders = [
        [cbr(40), cbr(8), cbr(30)],
        [RateControl::Quality(22), RateControl::Quality(38), RateControl::Quality(26)],
    ];
    for codec in codecs() {
        for steps in ladders {
            let mut rig = Rig::open(config(codec, InputFormat::Nv12, steps[0])).expect("open");
            let mut packets = Vec::with_capacity(steps.len() * STEP);
            let mut headers = vec![rig.encoder.sequence_header().expect("header")];
            for (step, rate) in steps.into_iter().enumerate() {
                if step > 0 {
                    let change = rig.encoder.set_rate_control(rate).expect("the session takes it");
                    assert_eq!(change, RateChange::InStream, "{codec:?} {rate:?}");
                    assert_eq!(rig.encoder.config().rate_control, rate);
                    headers.push(rig.encoder.sequence_header().expect("header"));
                }
                let mut on_packet = keep(&mut packets);
                for frame in step * STEP..(step + 1) * STEP {
                    rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
                }
            }
            let other = match steps[0] {
                RateControl::Preset(_) | RateControl::Bitrate(_) => RateControl::Quality(30),
                RateControl::Quality(_) => cbr(20),
            };
            let refused = rig.encoder.set_rate_control(other);
            assert!(
                matches!(
                    refused,
                    Err(EncodeError::RateChangeNeedsReopen { backend: EncoderBackend::Amf, .. })
                ),
                "{codec:?}: a method switch: {refused:?}"
            );
            rig.encoder.finish(keep(&mut packets)).expect("finish");

            let keyframes = check_stream(codec, &packets, rig.frame_duration);
            let gop = usize::try_from(FPS).unwrap();
            let grid: Vec<usize> = (0..packets.len()).step_by(gop).collect();
            assert_eq!(keyframes, grid, "{codec:?} {steps:?}: no keyframe at a change");
            // Each keyframe carries the header of the rate control it was encoded under.
            for &frame in &keyframes {
                let header = &headers[frame / STEP];
                let in_band = in_band_header(codec, &packets[frame].data);
                assert_eq!(&in_band, header, "{codec:?} {steps:?}: keyframe {frame}");
            }
            let mbps = mbps_per_step(&packets, STEP, FPS);
            let levels: Vec<StreamLevel> =
                headers.iter().map(|h| level_and_tier(codec, h)).collect();
            let same = headers.windows(2).all(|w| w[0] == w[1]);
            println!(
                "{codec:?}: {steps:?}: {mbps:.1?} Mbit/s, keyframes {keyframes:?}, headers \
                 {levels:?} (the same bytes: {same})"
            );
            assert!(mbps[1] < mbps[0] / 1.5, "{codec:?}: the lower rate was not taken: {mbps:.1?}");
            assert!(
                mbps[2] > mbps[1] * 1.5,
                "{codec:?}: the higher rate was not taken: {mbps:.1?}"
            );
        }
    }
}

/// A bitrate far above the level the open's header names: the session's answer is printed and
/// pinned.
#[test]
#[ignore = "gpu: AMD"]
fn a_bitrate_above_the_opens_level() {
    const STEP: usize = 90;
    let _watchdog = Watchdog::new("rate_above_level", DEADLINE);
    for codec in codecs() {
        let (low, high) = if codec == VideoCodec::H264 { (10, 400) } else { (8, 200) };
        let config = config(codec, InputFormat::Nv12, cbr(low));
        let mut rig = Rig::open(config).expect("open");
        let header = rig.encoder.sequence_header().expect("header");
        let mut packets = Vec::with_capacity(2 * STEP);
        let mut on_packet = keep(&mut packets);
        for frame in 0..STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
        }
        let answer = rig.encoder.set_rate_control(cbr(high));
        let after = rig.encoder.sequence_header().expect("header");
        for frame in STEP..2 * STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
        }
        rig.encoder.finish(&mut on_packet).expect("finish");
        drop(on_packet);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        let next_key = keyframes.iter().copied().find(|&k| k > STEP).expect("a keyframe after");
        assert_eq!(in_band_header(codec, &packets[next_key].data), after, "{codec:?}");
        // Pinned [measured, runtime 1.4.37 on a Radeon iGPU]: neither a refusal nor a new
        // level; AMF takes the bitrate in the stream and keeps the level of the open, so the
        // header names a level below the stream's rate (H.264 rewrites its HRD bytes, HEVC
        // keeps every byte). The engine's header check sees only H.264's new bytes.
        assert!(matches!(answer, Ok(RateChange::InStream)), "{codec:?}: {answer:?}");
        assert_eq!(level_and_tier(codec, &after), level_and_tier(codec, &header), "{codec:?}");
        println!(
            "{codec:?}: {low} Mbit/s opens at {:?}; {high} Mbit/s: {answer:?}, header after {:?} \
             ({} bytes)",
            level_and_tier(codec, &header),
            level_and_tier(codec, &after),
            if after == header { "the same" } else { "other" }
        );
    }
}

/// An open that names the level and tier of an earlier open's header gets that level, at a
/// lower bitrate and at a higher one inside the level; a bitrate far above it is refused with
/// `LevelRefused` or opens at the named level.
#[test]
#[ignore = "gpu: AMD"]
fn an_open_at_an_earlier_opens_level_keeps_it() {
    let _watchdog = Watchdog::new("kept_level", DEADLINE);
    for codec in codecs() {
        let (earlier, inside, above) =
            if codec == VideoCodec::H264 { (30, 50, 400) } else { (8, 20, 200) };
        let at = |(width, height), mbps, level| EncoderConfig {
            width,
            height,
            level,
            ..config(codec, InputFormat::Nv12, cbr(mbps))
        };
        let cases = [
            ("720p60, lower", (1280, 720), 20, 5),
            ("1080p60, higher", (1920, 1080), earlier, inside),
        ];
        for (name, size, first, then) in cases {
            let (_, header) = encode(at(size, first, None), 2, &[]);
            let level = level_and_tier(codec, &header);
            let (_, own) = encode(at(size, then, None), 2, &[]);
            let (packets, kept) = encode(at(size, then, Some(level)), 2, &[]);
            assert_eq!(level_and_tier(codec, &kept), level, "{codec:?} {name}: the named level");
            assert_eq!(in_band_header(codec, &packets[0].data), kept, "{codec:?} {name}");
            println!(
                "{codec:?} {name}: {first} Mbit/s opens at {level:?}; {then} Mbit/s at AMF's own \
                 choice {:?}, at the named level {:?} (header {})",
                level_and_tier(codec, &own),
                level_and_tier(codec, &kept),
                if kept == header { "the same" } else { "other bytes" }
            );
        }
        let (_, header) = encode(at((1920, 1080), earlier, None), 2, &[]);
        let level = level_and_tier(codec, &header);
        match Rig::open(at((1920, 1080), above, Some(level))) {
            Err(refused) => {
                assert!(
                    matches!(refused, EncodeError::LevelRefused { .. }),
                    "{codec:?}: {refused}"
                );
                println!("{codec:?}: {above} Mbit/s at {level:?} is refused: {refused}");
            }
            Ok(rig) => {
                let opened = rig.encoder.sequence_header().expect("header");
                assert_eq!(level_and_tier(codec, &opened), level, "{codec:?}: kept or refused");
                println!("{codec:?}: {above} Mbit/s at {level:?} opens at the named level");
            }
        }
    }
}

/// HEVC from P010 is Main 10 in BT.2020 PQ; a codec without 10-bit refuses P010.
#[test]
#[ignore = "gpu: AMD"]
fn p010_encodes_ten_bit_hevc() {
    let _watchdog = Watchdog::new("p010", DEADLINE);
    let support = support();
    for codec in codecs() {
        let config = config(codec, InputFormat::P010, cbr(20));
        if !support.ten_bit(codec) {
            let refused = Rig::open(config);
            assert!(matches!(refused, Err(EncodeError::TenBitUnsupported(c)) if c == codec));
            println!("P010: no 10-bit {codec:?} here");
            continue;
        }
        let (packets, header) = encode(config, 70, &[]);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        assert_eq!(keyframes, [0, 60]);
        assert_eq!(profile(codec, &header), 2, "{codec:?}: Main 10");
        let report = read_back(codec, &header, &packets);
        assert_eq!(report, format!("hevc,Main 10,{WIDTH},{HEIGHT},yuv420p10le,70"));
        println!("P010: 70 frames of 10-bit {codec:?}: AMF decodes {report}");
    }
}

/// `finish` hands out every frame in flight; `abandon` closes with frames in flight, and a new
/// session opens after it.
#[test]
#[ignore = "gpu: AMD"]
fn finish_and_abandon_with_frames_in_flight() {
    let _watchdog = Watchdog::new("finish_abandon", DEADLINE);
    for codec in codecs() {
        let fill = |rig: &mut Rig| {
            let mut taken = 0;
            for frame in 0..rig.encoder.capacity() {
                let (texture, input) = &rig.pool[frame];
                rig.gpu.upload(texture, &rig.pattern, frame);
                let pts = rig.pts(frame);
                if rig.encoder.submit(*input, pts, KeyframeRequest::Auto).unwrap()
                    == SubmitOutcome::Busy
                {
                    break;
                }
                taken += 1;
            }
            taken
        };
        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr(20))).expect("open");
        let taken = fill(&mut rig);
        let handed = rig.encoder.finish(|_| {}).expect("finish");
        assert_eq!(handed, taken, "{codec:?}: finish hands out every frame in flight");

        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr(20))).expect("open");
        let max = rig.encoder.max_size();
        assert!(max.width >= WIDTH && max.height >= HEIGHT, "max {max}");
        let in_flight = fill(&mut rig);
        let Rig { encoder, gpu, pool, .. } = rig;
        let started = QpcClock.now();
        encoder.abandon();
        let took = QpcClock.now().since(started);
        drop((pool, gpu));
        let (packets, _) = encode(config(codec, InputFormat::Nv12, cbr(20)), 10, &[]);
        assert_eq!(packets.len(), 10);
        println!(
            "{codec:?}: finish {handed} frames; abandon with {in_flight} in flight: {took}, max {max}"
        );
    }
}
