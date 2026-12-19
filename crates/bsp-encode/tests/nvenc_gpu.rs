//! GPU tests of the NVENC encoder on synthetic frames (rule `testing`; ignored by default, they
//! need an NVIDIA GPU with NVENC and must not run while a game uses the GPU). Every test runs
//! once per codec the GPU encodes ([`codecs`]) and names the codec in what it prints:
//!
//! `cargo test -p bsp-encode --test nvenc_gpu -- --ignored --test-threads=1 --nocapture`
//!
//! Each test makes its own D3D11 device on the NVIDIA adapter, its own textures and a moving
//! gradient; nothing captures a screen or a window. What a test reads back of its stream it
//! decodes with NVDEC on the same adapter (module `decode`). The tests of the sharper regions
//! are the module `regions`.

mod decode;
mod full_chroma;
mod platform;
mod regions;

use std::path::Path;
use std::time::Duration;

use bsp_encode::obu::{self, ObuType};
use bsp_encode::{
    DrainWait, EncodeError, EncodedPacket, Encoder, EncoderConfig, InputFormat, InputId,
    KeyframeRequest, StreamLevel, SubmitOutcome, nal,
};
use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, EncoderBackend};
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_testkit::{CountingAllocator, Watchdog, count_allocations};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use platform::{Gpu, Pattern};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const WIDTH: u32 = 2560;
const HEIGHT: u32 = 1440;
const FPS: u32 = 144;
/// Textures in the pool: one more than the frames in flight, so the next one is always free.
const POOL: usize = bsp_encode::DEFAULT_QUEUE_DEPTH + 1;
const DEADLINE: Duration = Duration::from_secs(120);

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
        backend: EncoderBackend::Nvenc,
    }
}

fn cbr_100_mbps() -> RateControl {
    RateControl::Bitrate(Bitrate::from_mbps(100))
}

/// What the NVIDIA GPU's encoder offers: the backend rule picks NVENC for it.
fn support() -> EncodeSupport {
    let support = bsp_encode::encode_support(&Gpu::of(platform::NVIDIA).device)
        .expect("NVENC answers its codecs");
    assert_eq!(support.backend, EncoderBackend::Nvenc, "the rule's backend of an NVIDIA GPU");
    support
}

/// The codecs the tests run for: every one the GPU encodes.
fn codecs() -> Vec<VideoCodec> {
    let codecs: Vec<VideoCodec> = support().offered().collect();
    assert!(!codecs.is_empty(), "this GPU's NVENC lists no codec");
    codecs
}

/// The level and tier of a session's header, as the session keeps them.
fn level_and_tier(codec: VideoCodec, header: &[u8]) -> StreamLevel {
    StreamLevel::of_header(codec, header).expect("level and tier")
}

/// The header a keyframe packet carries in band: AV1's sequence header OBU, or the parameter
/// sets of HEVC and H.264 with four-byte start codes.
fn in_band_header(codec: VideoCodec, packet: &[u8]) -> Vec<u8> {
    match codec {
        VideoCodec::Av1 => {
            obu::sequence_header(packet).expect("parseable OBUs").unwrap_or_default().to_vec()
        }
        VideoCodec::Hevc | VideoCodec::H264 => nal::parameter_sets(codec, packet),
    }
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

    /// An open encoder that is fed `pattern`'s frames.
    fn with_pattern(config: EncoderConfig, pattern: Pattern) -> Result<Self, EncodeError> {
        let gpu = Gpu::of(platform::NVIDIA);
        let mut encoder = Encoder::open(&gpu.device, config)?;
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
    /// output slot are free; packets go to `on_packet`.
    fn encode_frame(
        &mut self,
        frame: usize,
        keyframe: KeyframeRequest,
        on_packet: &mut impl FnMut(EncodedPacket<'_>),
    ) {
        let (texture, input) = &self.pool[frame % POOL];
        let input = *input;
        while self.encoder.input_busy(input) || self.encoder.in_flight() == self.encoder.capacity()
        {
            self.encoder
                .drain(DrainWait::Oldest(TimeSpan::from_millis(1000)), &mut *on_packet)
                .expect("drain");
        }
        self.gpu.upload(texture, &self.pattern, frame);
        let pts = self.pts(frame);
        let outcome = self.encoder.submit(input, pts, keyframe).expect("submit");
        assert_eq!(outcome, SubmitOutcome::Submitted, "frame {frame} not taken");
        self.encoder.drain(DrainWait::Never, &mut *on_packet).expect("drain");
    }
}

/// A packet copied out of the drain callback.
struct Packet {
    data: Vec<u8>,
    pts: Timestamp,
    keyframe: bool,
}

/// Encodes `frames` frames and returns every packet in output order.
fn encode(config: EncoderConfig, frames: usize, forced: &[usize]) -> (Vec<Packet>, Vec<u8>) {
    let mut rig = Rig::open(config).expect("open the encoder");
    let mut packets = Vec::with_capacity(frames);
    let mut keep = |p: EncodedPacket<'_>| {
        packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
    };
    for frame in 0..frames {
        let request =
            if forced.contains(&frame) { KeyframeRequest::Force } else { KeyframeRequest::Auto };
        rig.encode_frame(frame, request, &mut keep);
    }
    let sequence_header = rig.encoder.sequence_header().expect("sequence header");
    rig.encoder.finish(&mut keep).expect("finish");
    (packets, sequence_header)
}

/// Writes `pixels`, `size.1` rows of `size.0` pixels of `colour` at 8 bits, as a PNG file.
fn write_png(path: &Path, size: (usize, usize), colour: png::ColorType, pixels: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create the PNG"));
    let (width, height) =
        (u32::try_from(size.0).expect("width"), u32::try_from(size.1).expect("h"));
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(colour);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the PNG header");
    writer.write_image_data(pixels).expect("the PNG's pixels");
    writer.finish().expect("finish the PNG");
}

/// Checks the structure of every packet of `codec`: one frame, a keyframe where NVENC says so,
/// the sequence header or parameter sets on keyframes only. Returns the frames that are
/// keyframes.
fn check_stream(codec: VideoCodec, packets: &[Packet], frame_duration: TimeSpan) -> Vec<usize> {
    let mut keyframes = Vec::new();
    for (frame, packet) in packets.iter().enumerate() {
        let expected_pts = frame_duration.as_hns() * i64::try_from(frame).expect("frame");
        assert_eq!(packet.pts.as_hns(), expected_pts, "packet {frame} out of submit order");
        // (frames, keyframe, header in band, random access point)
        let (frames, key, header, start) = if codec == VideoCodec::Av1 {
            let unit = obu::inspect(&packet.data).expect("parseable AV1 temporal unit");
            (unit.frames, unit.key_frame, unit.sequence_header, unit.is_random_access_point())
        } else {
            let unit = nal::inspect(codec, &packet.data);
            (unit.slices, unit.idr, unit.parameter_sets, unit.is_random_access_point())
        };
        assert_eq!(frames, 1, "{codec:?} packet {frame}: one frame, in one slice");
        assert_eq!(key, packet.keyframe, "{codec:?} packet {frame}: NVENC and the stream disagree");
        assert_eq!(header, packet.keyframe, "{codec:?} packet {frame}: a header on keyframes only");
        if packet.keyframe {
            assert!(start);
            keyframes.push(frame);
        }
    }
    keyframes
}

/// What this GPU's NVENC lists: printed for the report, and each listed codec opens.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn the_gpu_lists_its_codecs_and_opens_each() {
    let _watchdog = Watchdog::new("codecs", DEADLINE);
    let support = support();
    println!("NVENC on this GPU: {support:?}");
    for codec in codecs() {
        let rig = Rig::open(config(codec, InputFormat::Nv12, cbr_100_mbps())).expect("open");
        let header = rig.encoder.sequence_header().expect("header");
        println!(
            "{codec:?}: opens at {WIDTH}x{HEIGHT} and {FPS} fps, max {}, header {} bytes, level \
             and tier {:?}",
            rig.encoder.max_size(),
            header.len(),
            level_and_tier(codec, &header)
        );
    }
    // H.264 records 8-bit only, whatever the GPU reports (bsp-encode's setup, module doc).
    assert!(!support.ten_bit(VideoCodec::H264));
    if support.encodes(VideoCodec::H264) {
        let refused = Rig::open(config(VideoCodec::H264, InputFormat::P010, cbr_100_mbps()));
        assert!(
            matches!(refused, Err(EncodeError::TenBitUnsupported(VideoCodec::H264))),
            "H.264 took P010"
        );
    }
}

/// Writes what NVENC produced into `tmp/codecs-probe/` for the fixtures of bsp-encode's and
/// bsp-media's unit tests: per codec the header of a 2560 x 1440 session at 144 fps, and a short
/// 320 x 180 stream (header, then each packet with a four-byte big-endian length).
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running; writes tmp/codecs-probe"]
fn writes_what_nvenc_produced_for_the_fixtures() {
    let _watchdog = Watchdog::new("fixtures", DEADLINE);
    let folder = std::path::Path::new(
        &std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
    )
    .join("../../tmp/codecs-probe");
    std::fs::create_dir_all(&folder).unwrap();
    // HEVC a second time in 4:4:4 where this GPU encodes it: the small stream only.
    let full_chroma = support().full_chroma.has(VideoCodec::Hevc);
    let streams = codecs()
        .into_iter()
        .map(|codec| (codec, InputFormat::Nv12))
        .chain(full_chroma.then_some((VideoCodec::Hevc, InputFormat::Ayuv)));
    for (codec, format) in streams {
        let mut name = format!("{codec:?}").to_lowercase();
        if format == InputFormat::Nv12 {
            let rig = Rig::open(config(codec, format, cbr_100_mbps())).expect("open");
            let header = rig.encoder.sequence_header().expect("header");
            std::fs::write(folder.join(format!("{name}_1440p144_sets.bin")), &header).unwrap();
        } else {
            name.push_str("444");
        }
        let small = EncoderConfig {
            codec,
            width: 320,
            height: 180,
            frame_rate: FrameRate::fps(30),
            rate_control: RateControl::Bitrate(Bitrate::from_mbps(1)),
            format,
            queue_depth: bsp_encode::DEFAULT_QUEUE_DEPTH,
            regions: SharpRegions::NONE,
            level: None,
            backend: EncoderBackend::Nvenc,
        };
        let (packets, header) = encode(small, 36, &[]);
        let mut stream = Vec::new();
        let mut put = |bytes: &[u8]| {
            stream.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_be_bytes());
            stream.extend_from_slice(bytes);
        };
        put(&header);
        for packet in &packets {
            put(&packet.data);
        }
        let keys = packets.iter().filter(|p| p.keyframe).count();
        std::fs::write(folder.join(format!("{name}_320x180_36.bin")), &stream).unwrap();
        println!(
            "{codec:?}: header {} bytes, 36 packets, {keys} keyframes, {} bytes",
            header.len(),
            stream.len()
        );
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn encodes_300_frames_with_a_keyframe_every_second() {
    let _watchdog = Watchdog::new("encodes_300_frames", DEADLINE);
    for codec in codecs() {
        let config = config(codec, InputFormat::Nv12, cbr_100_mbps());
        let (packets, header) = encode(config, 300, &[]);
        assert_eq!(packets.len(), 300);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        assert_eq!(keyframes, [0, 144, 288], "{codec:?}: keyframes exactly every 144 frames");

        // The out-of-band header (MP4's av1C, hvcC or avcC) is one whole sequence header OBU, or
        // the parameter sets and nothing else: the same bytes as in band on every keyframe.
        let units = match codec {
            VideoCodec::Av1 => {
                let obus: Vec<_> = obu::obus(&header).map(Result::unwrap).collect();
                assert_eq!(obus.len(), 1);
                assert_eq!(obus[0].kind, ObuType::SequenceHeader);
                1
            }
            VideoCodec::Hevc | VideoCodec::H264 => {
                assert_eq!(nal::parameter_sets(codec, &header), header, "{codec:?}: sets only");
                nal::nals(codec, &header).count()
            }
        };
        assert_eq!(units, [1, 3, 2][codec as usize], "{codec:?}: units of the header");
        for &frame in &keyframes {
            let in_band = in_band_header(codec, &packets[frame].data);
            assert_eq!(in_band, header, "{codec:?} keyframe {frame}");
        }

        // What a packet opens with: AV1's temporal delimiter, a four-byte start code otherwise.
        let opens_as_expected = |p: &Packet| match codec {
            VideoCodec::Av1 => {
                let first = obu::obus(&p.data).next().map(Result::unwrap);
                first.is_some_and(|o| o.kind == ObuType::TemporalDelimiter)
            }
            VideoCodec::Hevc | VideoCodec::H264 => p.data.starts_with(&[0, 0, 0, 1]),
        };
        let opening = packets.iter().filter(|p| opens_as_expected(p)).count();
        let bytes: usize = packets.iter().map(|p| p.data.len()).sum();
        let seconds = 300.0 / f64::from(FPS);
        #[expect(clippy::cast_precision_loss, reason = "a byte count printed as a rate")]
        let mbps = bytes as f64 * 8.0 / seconds / 1e6;
        println!(
            "{codec:?}: 300 frames, {bytes} bytes ({mbps:.1} Mbit/s), {opening}/300 packets open \
             with a temporal delimiter (AV1) or a four-byte start code, header {} bytes, level \
             and tier {:?}",
            header.len(),
            level_and_tier(codec, &header)
        );
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn full_ring_answers_busy_and_takes_nothing() {
    let _watchdog = Watchdog::new("full_ring_answers_busy", DEADLINE);
    for codec in codecs() {
        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr_100_mbps())).expect("open");
        let mut count = 0;
        let mut on_packet = |_: EncodedPacket<'_>| count += 1;
        let capacity = rig.encoder.capacity();
        for frame in 0..capacity {
            let (texture, input) = &rig.pool[frame];
            rig.gpu.upload(texture, &rig.pattern, frame);
            let pts = rig.pts(frame);
            let outcome = rig.encoder.submit(*input, pts, KeyframeRequest::Auto).unwrap();
            assert_eq!(outcome, SubmitOutcome::Submitted);
        }
        let spare = rig.pool[capacity].1;
        let pts = rig.pts(capacity);
        let outcome = rig.encoder.submit(spare, pts, KeyframeRequest::Auto).unwrap();
        assert_eq!(outcome, SubmitOutcome::Busy, "{codec:?}");
        assert!(!rig.encoder.input_busy(spare), "a refused frame keeps no mapping");
        assert_eq!(rig.encoder.in_flight(), capacity);
        rig.encoder.finish(&mut on_packet).unwrap();
        assert_eq!(count, capacity, "{codec:?}");
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn steady_state_submit_and_drain_allocate_nothing() {
    let _watchdog = Watchdog::new("steady_state_allocations", DEADLINE);
    for codec in codecs() {
        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr_100_mbps())).expect("open");
        let mut packets = 0_usize;
        let mut bytes = 0_usize;
        let mut on_packet = |p: EncodedPacket<'_>| {
            packets += 1;
            bytes += p.data.len();
        };
        for frame in 0..30 {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
        }
        let ((), allocations) = count_allocations(|| {
            for frame in 30..1030 {
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
            }
        });
        rig.encoder.finish(&mut on_packet).unwrap();
        assert_eq!(packets, 1030);
        assert_eq!(allocations, 0, "{codec:?}: submit and drain allocated over 1000 frames");
        println!("{codec:?}: 1000 frames in steady state, 0 allocations, {bytes} bytes in total");
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn reports_submit_to_packet_latency() {
    const FRAMES: usize = 288;
    let _watchdog = Watchdog::new("latency", DEADLINE);
    for codec in codecs() {
        let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr_100_mbps())).expect("open");
        let clock = QpcClock;
        let mut total = TimeSpan::ZERO;
        let mut worst = TimeSpan::ZERO;
        let mut handed_out = 0;
        for frame in 0..FRAMES {
            let (texture, input) = &rig.pool[frame % POOL];
            rig.gpu.upload(texture, &rig.pattern, frame);
            let pts = rig.pts(frame);
            let submitted = clock.now();
            rig.encoder.submit(*input, pts, KeyframeRequest::Auto).unwrap();
            // One frame in flight: the wait is the encode itself.
            let wait = DrainWait::Oldest(TimeSpan::from_millis(1000));
            handed_out += rig.encoder.drain(wait, |_| {}).unwrap();
            let latency = clock.now().since(submitted);
            total = total + latency;
            worst = worst.max(latency);
        }
        assert_eq!(handed_out, FRAMES);
        let mean_ms = total.as_secs_f64() * 1000.0 / f64::from(u32::try_from(FRAMES).unwrap());
        println!(
            "{codec:?}: submit to packet, one frame in flight, {FRAMES} frames at \
             {WIDTH}x{HEIGHT}: mean {mean_ms:.2} ms, worst {:.2} ms, completion {:?}",
            worst.as_secs_f64() * 1000.0,
            rig.encoder.completion_mode()
        );
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn forced_keyframe_and_constant_quality() {
    let _watchdog = Watchdog::new("forced_keyframe", DEADLINE);
    for codec in codecs() {
        let config = config(codec, InputFormat::Nv12, RateControl::Quality(30));
        let (packets, _) = encode(config, 30, &[10]);
        assert_eq!(packets.len(), 30);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        assert_eq!(keyframes, [0, 10], "{codec:?}");
    }
}

/// Constant quality at its finest level spends what the picture needs up to
/// `RecordingSettings::QUALITY_CEILING`. Regression: with no maximum the driver held HEVC at
/// 32 Mbit/s whatever the level, so Quality 1 recorded what level 28 records.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn constant_quality_reaches_past_the_drivers_default_maximum() {
    let _watchdog = Watchdog::new("quality_ceiling", DEADLINE);
    let ceiling = bsp_model::settings::RecordingSettings::QUALITY_CEILING.as_bps();
    let ceiling_mbps = f64::from(ceiling) / 1e6;
    for codec in codecs() {
        let fine = config(codec, InputFormat::Nv12, RateControl::Quality(1));
        let (packets, _) = encode(fine, 2 * FPS as usize, &[]);
        let fine_mbps = mbps_per_step(&packets, FPS as usize);
        let coarse = config(codec, InputFormat::Nv12, RateControl::Quality(40));
        let (packets, _) = encode(coarse, 2 * FPS as usize, &[]);
        let coarse_mbps = mbps_per_step(&packets, FPS as usize);
        println!("{codec:?}: level 1 {fine_mbps:.1?} Mbit/s, level 40 {coarse_mbps:.1?} Mbit/s");
        for (fine, coarse) in fine_mbps.iter().zip(&coarse_mbps) {
            assert!(*fine > 40.0, "{codec:?}: level 1 held low: {fine_mbps:.1?}");
            assert!(*fine > coarse * 2.0, "{codec:?}: the level was not taken");
            // A second's bytes may pass the VBR maximum by its buffer, not by a quarter.
            assert!(*fine < ceiling_mbps * 1.25, "{codec:?}: past the ceiling: {fine_mbps:.1?}");
        }
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn p010_encodes_ten_bit_or_reports_it_unsupported() {
    let _watchdog = Watchdog::new("p010", DEADLINE);
    let support = support();
    for codec in codecs() {
        let config = config(codec, InputFormat::P010, cbr_100_mbps());
        match Rig::open(config) {
            Err(EncodeError::TenBitUnsupported(refused)) => {
                assert_eq!(refused, codec);
                assert!(!support.ten_bit(codec), "{codec:?}: listed as 10-bit, refused");
                println!("P010: no 10-bit {codec:?} here");
            }
            Err(other) => panic!("{codec:?}: P010 open failed: {other}"),
            Ok(rig) => {
                drop(rig);
                assert!(support.ten_bit(codec), "{codec:?}: opened, not listed as 10-bit");
                let (packets, _) = encode(config, 30, &[]);
                let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
                assert_eq!(keyframes, [0]);
                println!("P010: 30 frames encoded as 10-bit {codec:?}");
            }
        }
    }
}

#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn abandon_closes_with_frames_in_flight_and_the_max_size_covers_the_open_one() {
    let _watchdog = Watchdog::new("abandon", DEADLINE);
    let codec = VideoCodec::Av1;
    let mut rig = Rig::open(config(codec, InputFormat::Nv12, cbr_100_mbps())).expect("open");
    let max = rig.encoder.max_size();
    assert!(max.width >= WIDTH && max.height >= HEIGHT, "max {max}");
    for frame in 0..rig.encoder.capacity() {
        let (texture, input) = &rig.pool[frame];
        rig.gpu.upload(texture, &rig.pattern, frame);
        let pts = rig.pts(frame);
        let outcome = rig.encoder.submit(*input, pts, KeyframeRequest::Auto).unwrap();
        assert_eq!(outcome, SubmitOutcome::Submitted);
    }
    let Rig { encoder, gpu, pool, .. } = rig;
    let started = QpcClock.now();
    encoder.abandon();
    let took = QpcClock.now().since(started);
    drop((pool, gpu));
    println!("abandon with frames in flight: {took}, AV1 max {max}");
    // A second encoder opens on a new device: the abandoned session left nothing behind.
    let (packets, _) = encode(config(codec, InputFormat::Nv12, cbr_100_mbps()), 10, &[]);
    assert_eq!(packets.len(), 10);
}

/// Megabits per second of each `step` frames of `packets`.
#[expect(clippy::cast_precision_loss, reason = "a byte count printed and compared as a rate")]
fn mbps_per_step(packets: &[Packet], step: usize) -> Vec<f64> {
    packets
        .chunks(step)
        .map(|chunk| {
            let bytes: usize = chunk.iter().map(|p| p.data.len()).sum();
            bytes as f64 * 8.0 * f64::from(FPS) / chunk.len() as f64 / 1e6
        })
        .collect()
}

/// A new rate control goes into the running session (`Encoder::set_rate_control`): a lower
/// bitrate, constant quality and a bitrate again. The packets stay one stream in submit order
/// under the sequence header of the open, a change the session took in the stream puts no
/// keyframe at its frame, and the bytes follow the bitrate. The open at 200 Mbit/s names the high
/// tier and 8 Mbit/s alone the main tier \[measured\], so the header stays only because the
/// session keeps the level and tier of its open. The open is at constant quality's maximum
/// (`RecordingSettings::QUALITY_CEILING`): a level opened for less refuses constant quality in
/// HEVC \[measured at 100 Mbit/s\], as it refuses any bitrate above it.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn a_new_rate_control_goes_into_the_running_session() {
    /// Frames per rate control: 2.3 s, so no change falls on a GOP start.
    const STEP: usize = 330;
    let _watchdog = Watchdog::new("rate_control", DEADLINE);
    let cbr = |mbps| RateControl::Bitrate(Bitrate::from_mbps(mbps));
    // H.264 opened at 200 Mbit/s spends about 51 on the pattern at its lowest (measured), so the
    // last step goes well above that.
    let steps = [cbr(200), cbr(8), RateControl::Quality(30), cbr(150)];
    for codec in codecs() {
        let config = config(codec, InputFormat::Nv12, steps[0]);
        let mut rig = Rig::open(config).expect("open the encoder");
        let sequence_header = rig.encoder.sequence_header().expect("sequence header");
        let mut packets = Vec::with_capacity(steps.len() * STEP);
        let mut keep = |p: EncodedPacket<'_>| {
            packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
        };
        let mut changes = Vec::new();
        for (step, rate) in steps.into_iter().enumerate() {
            if step > 0 {
                let change = rig.encoder.set_rate_control(rate);
                changes.push(change.expect("the session takes the rate"));
                assert_eq!(rig.encoder.config().rate_control, rate);
                let header = rig.encoder.sequence_header().expect("sequence header");
                assert_eq!(header, sequence_header, "{codec:?}: the header stays: {rate:?}");
            }
            for frame in step * STEP..(step + 1) * STEP {
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
            }
        }
        rig.encoder.finish(&mut keep).expect("finish");

        assert_eq!(packets.len(), steps.len() * STEP);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        for (change, at) in changes.iter().zip((1..).map(|step| step * STEP)) {
            let reset = *change == bsp_encode::RateChange::WithKeyframe;
            assert_eq!(
                keyframes.contains(&at),
                reset,
                "{codec:?} frame {at}: {change:?}, keyframes {keyframes:?}"
            );
        }
        for &frame in &keyframes {
            let in_band = in_band_header(codec, &packets[frame].data);
            assert_eq!(in_band, sequence_header, "{codec:?} keyframe {frame}");
        }
        let mbps = mbps_per_step(&packets, STEP);
        let level = level_and_tier(codec, &sequence_header);
        println!(
            "{codec:?}: rate control {steps:?}: {changes:?}, {mbps:.1?} Mbit/s, level and tier \
             {level:?}, keyframes {keyframes:?}"
        );
        // The pattern's floor (H.264 opened at 200 Mbit/s: about 51) keeps the 8 Mbit/s step
        // above its target.
        assert!(mbps[1] < mbps[0] / 2.0, "{codec:?}: the lower bitrate was not taken: {mbps:.1?}");
        assert!(mbps[3] > mbps[1] * 2.0, "{codec:?}: the higher bitrate was not taken: {mbps:.1?}");
    }
}

/// Constant quality runs with its maximum (`RecordingSettings::QUALITY_CEILING`), so a session
/// opened at the Balanced preset may refuse the switch to it, as it refuses a higher bitrate: HEVC
/// does \[measured\]; the settings hold such a switch for Apply (`ui_settings`'s
/// `logic::live`). The session encodes on at the rate it had.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn constant_quality_above_the_opens_level_may_be_refused() {
    let _watchdog = Watchdog::new("quality_refused", DEADLINE);
    for codec in codecs() {
        let balanced = RateControl::Preset(bsp_model::settings::RatePreset::Balanced);
        let mut rig =
            Rig::open(config(codec, InputFormat::Nv12, balanced)).expect("open the encoder");
        let mut packets = 0_usize;
        let mut count = |_: EncodedPacket<'_>| packets += 1;
        for frame in 0..30 {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut count);
        }
        let switched = rig.encoder.set_rate_control(RateControl::Quality(30));
        println!("{codec:?} opened at {balanced:?}: constant quality {switched:?}");
        if codec == VideoCodec::Hevc {
            assert!(
                matches!(switched, Err(EncodeError::RateChangeNeedsReopen { .. })),
                "HEVC took constant quality above its level: {switched:?}"
            );
            assert_eq!(rig.encoder.config().rate_control, balanced);
        }
        for frame in 30..60 {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut count);
        }
        rig.encoder.finish(&mut count).expect("finish");
        assert_eq!(packets, 60, "{codec:?}: the session encoded on");
    }
}

/// A bitrate above what the level and tier of the open allow is refused, in the stream and with
/// the reset (`bsp_encode`'s setup, Level): the session encodes on at the rate it had, under its
/// sequence header, and takes a lower bitrate afterwards. The refused reset still makes the
/// next frame a keyframe \[measured\], which the stream takes like any other.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn a_bitrate_above_the_opens_level_is_refused_and_the_session_goes_on() {
    const STEP: usize = 330;
    let _watchdog = Watchdog::new("rate_refused", DEADLINE);
    let cbr = |mbps| RateControl::Bitrate(Bitrate::from_mbps(mbps));
    for codec in codecs() {
        // Far enough apart that each codec's level table puts them on two levels or tiers, and
        // the lowest one above what the test pattern costs at the coarsest quantizer (H.264
        // spends about 19 Mbit/s on it whatever it is asked for).
        let (low, high, lowest) = match codec {
            VideoCodec::Av1 | VideoCodec::Hevc => (cbr(20), cbr(100), cbr(8)),
            VideoCodec::H264 => (cbr(60), cbr(400), cbr(30)),
        };
        let config = config(codec, InputFormat::Nv12, low);
        let mut rig = Rig::open(config).expect("open the encoder");
        let sequence_header = rig.encoder.sequence_header().expect("sequence header");
        let mut packets = Vec::with_capacity(3 * STEP);
        let mut keep = |p: EncodedPacket<'_>| {
            packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
        };
        for frame in 0..STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
        }
        let answer = rig.encoder.set_rate_control(high);
        let level = level_and_tier(codec, &sequence_header);
        let Err(refused) = answer else {
            // The level of the open allows the higher bitrate too: nothing to refuse here.
            let header = rig.encoder.sequence_header().expect("sequence header");
            assert_eq!(header, sequence_header, "{codec:?}: the header stays");
            println!("{codec:?}: level and tier {level:?} take {high:?} after {low:?}: {answer:?}");
            continue;
        };
        assert!(
            matches!(
                refused,
                EncodeError::RateChangeNeedsReopen { backend: EncoderBackend::Nvenc, .. }
            ),
            "{refused}"
        );
        assert_eq!(rig.encoder.config().rate_control, low, "the session keeps its rate control");
        for frame in STEP..2 * STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
        }
        let lower =
            rig.encoder.set_rate_control(lowest).expect("a lower bitrate after the refusal");
        for frame in 2 * STEP..3 * STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
        }
        let after = rig.encoder.sequence_header().expect("sequence header");
        assert_eq!(after, sequence_header, "{codec:?}: the session's header stays");
        rig.encoder.finish(&mut keep).expect("finish");

        assert_eq!(packets.len(), 3 * STEP);
        let keyframes = check_stream(codec, &packets, config.frame_rate.frame_duration());
        for &frame in &keyframes {
            let in_band = in_band_header(codec, &packets[frame].data);
            assert_eq!(in_band, sequence_header, "{codec:?} keyframe {frame}");
        }
        let mbps = mbps_per_step(&packets, STEP);
        println!(
            "{codec:?}: refused: {refused}; then {lower:?}; {mbps:.1?} Mbit/s, level and tier \
             {level:?}, keyframes {keyframes:?}"
        );
        assert!(mbps[1] < mbps[0] * 1.5, "{codec:?}: the refused bitrate was taken: {mbps:.1?}");
        assert!(mbps[2] < mbps[1] / 1.5, "{codec:?}: the lower bitrate was not taken: {mbps:.1?}");
    }
}

/// An open that names the level and tier of an earlier open's header gets that header byte for
/// byte (`EncoderConfig::level`; bsp-encode's setup, Level), at a bitrate below the earlier one
/// (the e2e's case: 1280 x 720 at 60 fps, 20 then 5 Mbit/s, where NVENC's own choice may cross
/// a tier) and at a higher one the level allows (1920 x 1080 at 60 fps, 8 then 20 Mbit/s; H.264
/// 30 then 60, the pattern's floor). A bitrate far above the level (100 Mbit/s; H.264 400) is
/// refused at the initialize or opens with the named header or another one: the test prints
/// which and asserts only that a refusal is the one the engine falls back
/// on (`EncodeError::LevelRefused`).
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn an_open_at_an_earlier_opens_level_repeats_its_header() {
    let _watchdog = Watchdog::new("kept_level", DEADLINE);
    let cbr = |mbps| RateControl::Bitrate(Bitrate::from_mbps(mbps));
    for codec in codecs() {
        let (earlier, inside, above) = match codec {
            VideoCodec::Av1 | VideoCodec::Hevc => (8, 20, 100),
            VideoCodec::H264 => (30, 60, 400),
        };
        let cases = [
            ("720p60, lower", (1280, 720), 20, 5),
            ("1080p60, higher inside the level", (1920, 1080), earlier, inside),
        ];
        for (name, (width, height), first, then) in cases {
            let at = |mbps, level| EncoderConfig {
                width,
                height,
                frame_rate: FrameRate::fps(60),
                level,
                ..config(codec, InputFormat::Nv12, cbr(mbps))
            };
            let (_, header) = encode(at(first, None), 2, &[]);
            let level = level_and_tier(codec, &header);
            let (_, own) = encode(at(then, None), 2, &[]);
            let (packets, kept) = encode(at(then, Some(level)), 2, &[]);
            assert_eq!(kept, header, "{codec:?} {name}: the named level's header");
            assert_eq!(in_band_header(codec, &packets[0].data), header, "{codec:?} {name}");
            println!(
                "{codec:?} {name}: {first} Mbit/s opens at {level:?}; {then} Mbit/s at NVENC's \
                 own choice {:?} (header {}), at the named level the same header",
                level_and_tier(codec, &own),
                if own == header { "the same" } else { "another" }
            );
        }
        let at = |mbps, level| EncoderConfig {
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::fps(60),
            level,
            ..config(codec, InputFormat::Nv12, cbr(mbps))
        };
        let (_, header) = encode(at(earlier, None), 2, &[]);
        let level = level_and_tier(codec, &header);
        match Rig::open(at(above, Some(level))) {
            Err(refused) => {
                assert!(
                    matches!(refused, EncodeError::LevelRefused { .. }),
                    "{codec:?}: {refused}"
                );
                println!("{codec:?}: {above} Mbit/s at {level:?} (1080p60) is refused: {refused}");
            }
            Ok(rig) => {
                let opened = rig.encoder.sequence_header().expect("header");
                println!(
                    "{codec:?}: {above} Mbit/s at {level:?} (1080p60) opens, its header names \
                     {:?} ({} header)",
                    level_and_tier(codec, &opened),
                    if opened == header { "the same" } else { "another" }
                );
            }
        }
    }
}

/// NVDEC on the same adapter, the vendor's own reader of the stream, decodes every frame
/// of each codec at the size of the session.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and NVDEC and no game running"]
fn nvdec_reads_every_frame_of_the_stream() {
    const FRAMES: usize = 300;
    let _watchdog = Watchdog::new("read back", DEADLINE);
    let luid = Gpu::of(platform::NVIDIA).luid;
    for codec in codecs() {
        let config = config(codec, InputFormat::Nv12, cbr_100_mbps());
        let (packets, header) = encode(config, FRAMES, &[]);
        let mut read = Vec::with_capacity(FRAMES);
        let stream = packets.iter().map(|p| p.data.as_slice());
        decode::frames(luid, codec, &header, stream, |index, frame| {
            assert_eq!((frame.width(), frame.height()), (WIDTH as usize, HEIGHT as usize));
            read.push(index);
        });
        assert_eq!(read, (0..FRAMES).collect::<Vec<_>>(), "{codec:?}: every frame in order");
        println!("{codec:?}: NVDEC reads {} frames of {WIDTH}x{HEIGHT}", read.len());
    }
}
