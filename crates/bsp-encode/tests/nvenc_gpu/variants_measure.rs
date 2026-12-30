//! What NVENC's presets and their parts cost a game and what they are worth: the measurement
//! behind `NvencChoice::OURS` (`bsp_encode`'s `nvenc::setup`, Preset and tuning). NVENC runs part
//! of an encode (a second pass, the adaptive quantizer's statistics) on the graphics engine a game
//! draws with, and which part is not documented, so it is measured.
//!
//! - **What it submits** and **what it costs a load**: every choice encodes [`PACED`] of
//!   1440p144 at 100 Mbit/s from textures filled before, at the pace of a recording. Alone, the
//!   kernel's count of this process's packets per engine is printed; beside a GPU-bound load
//!   (`bsp_testkit::gpu`, [`LOAD`]) the load's rate against its rate alone before and after, in
//!   [`ROUNDS`] rounds, so a drift of the clocks shows as a spread.
//! - **What it is worth**: every choice encodes the frames of a file into a stream beside it,
//!   which ffmpeg compares with the file (VMAF, PSNR). The file is raw NV12, named by
//!   [`SOURCE`]; no footage lies in the repository.
//!
//! `cargo test --release -p bsp-encode --test nvenc_gpu variants -- --ignored --nocapture
//! --test-threads 1`, never while a game runs.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bsp_encode::NvencChoice;
use bsp_testkit::gpu::{GpuLoad, GpuLoadConfig, ProcessGpu};

use super::*;

/// `<file>|<width>|<height>|<fps>|<Mbit/s>` of the source; the streams go beside the file.
const SOURCE: &str = "BSP_ENCODE_SOURCE";
/// The codec measured, by its label; AV1 without it.
const CODEC: &str = "BSP_ENCODE_CODEC";
/// The choices measured, by name with `;` between them; all of them without it.
const ONLY: &str = "BSP_ENCODE_ONLY";
/// The size of the paced frames, `<width>x<height>`; 1440p without it.
const SIZE: &str = "BSP_ENCODE_SIZE";
/// The load: iterations of 5 ms, back to back.
const LOAD: &str = "200:1";
const PACED: Duration = Duration::from_secs(2);
const ROUNDS: usize = 3;
/// Input textures of the paced runs, one per frame of the scene.
const TEXTURES: usize = 8;

/// The recorder's choice and the others, each with its name.
fn choices() -> Vec<(String, NvencChoice)> {
    let ours = NvencChoice::OURS;
    let mut all = vec![("ours".to_owned(), ours)];
    for (name, passes) in [("one pass", 0), ("quarter pass", 1), ("full pass", 2)] {
        all.push((name.to_owned(), NvencChoice { multi_pass: Some(passes), ..ours }));
    }
    let no_aq = NvencChoice { spatial_aq: Some(false), temporal_aq: Some(false), ..ours };
    all.push(("no AQ".to_owned(), no_aq));
    all.push(("one pass, no AQ".to_owned(), NvencChoice { multi_pass: Some(0), ..no_aq }));
    all.push(("AQ".to_owned(), NvencChoice { spatial_aq: Some(true), ..ours }));
    let both = NvencChoice { spatial_aq: Some(true), temporal_aq: Some(true), ..ours };
    all.push(("AQ and temporal AQ".to_owned(), both));
    all.push(("no QP map".to_owned(), NvencChoice { qp_map: false, ..ours }));
    for preset in [1, 2, 3, 5, 6, 7] {
        all.push((format!("P{preset}"), NvencChoice { preset, ..ours }));
    }
    if let Ok(only) = std::env::var(ONLY) {
        all.retain(|(name, _)| only.split(';').any(|wanted| wanted == name));
    }
    assert!(!all.is_empty(), "{ONLY} names no choice");
    all
}

fn codec() -> VideoCodec {
    let Ok(label) = std::env::var(CODEC) else { return VideoCodec::Av1 };
    let of_label = |codec: &VideoCodec| codec.label() == label;
    codecs().into_iter().find(of_label).expect("a codec this GPU encodes")
}

/// The size of the paced frames ([`SIZE`]).
fn size() -> (u32, u32) {
    let Ok(text) = std::env::var(SIZE) else { return (WIDTH, HEIGHT) };
    let (width, height) = text.split_once('x').expect("<width>x<height>");
    (width.parse().expect("a width"), height.parse().expect("a height"))
}

/// An encoder fed at a recording's pace from textures filled before.
struct Paced {
    encoder: Encoder,
    inputs: Vec<InputId>,
    _textures: Vec<ID3D11Texture2D>,
    period: Duration,
    frame: usize,
}

impl Paced {
    fn open(gpu: &Gpu, choice: NvencChoice, scene: &Pattern) -> Self {
        let (width, height) = size();
        let config =
            EncoderConfig { width, height, ..config(codec(), InputFormat::Nv12, cbr_100_mbps()) };
        // The recorder's textures have these rows (`padding`), and the scene fills them too.
        let rows = height.next_multiple_of(padding::BLOCK);
        let mut encoder =
            Encoder::open_nvenc(&gpu.device, config, choice).expect("open the encoder");
        let textures: Vec<ID3D11Texture2D> = (0..TEXTURES)
            .map(|frame| {
                let texture = gpu.texture(width, rows, InputFormat::Nv12);
                gpu.upload(&texture, scene, frame);
                texture
            })
            .collect();
        let inputs = textures.iter().map(|t| encoder.register(t).expect("register")).collect();
        let period = Duration::from_secs(1) / FPS;
        Self { encoder, inputs, _textures: textures, period, frame: 0 }
    }

    /// Encodes for `span` at the pace and returns the frames and the bytes that came out.
    #[expect(clippy::disallowed_methods, reason = "the pace of a recording is the clock's")]
    fn run(&mut self, span: Duration) -> (u64, usize) {
        let (mut frames, mut bytes) = (0, 0);
        let start = Instant::now();
        let mut due = start;
        while due.duration_since(start) < span {
            let mut take = |packet: EncodedPacket<'_>| bytes += packet.data.len();
            while self.encoder.in_flight() == self.encoder.capacity() {
                self.encoder.drain(DrainWait::Oldest(NO_BOUND), &mut take).expect("drain");
            }
            self.encoder.drain(DrainWait::Never, &mut take).expect("drain");
            let pts = Timestamp::from_hns(i64::try_from(self.frame).expect("frame") * 69_444);
            let input = self.inputs[self.frame % TEXTURES];
            let taken = self.encoder.submit(input, pts, KeyframeRequest::Auto).expect("submit");
            assert_eq!(taken, SubmitOutcome::Submitted);
            self.frame += 1;
            frames += 1;
            due += self.period;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        (frames, bytes)
    }
}

#[test]
#[ignore = "measure: what each NVENC choice submits to the GPU's engines; GPU, NVENC"]
fn variants_print_what_each_submits_per_frame() {
    let gpu = Gpu::of(platform::NVIDIA);
    let (width, height) = size();
    let scene = Pattern::scene(width, height.next_multiple_of(padding::BLOCK));
    for (name, choice) in choices() {
        let mut paced = Paced::open(&gpu, choice, &scene);
        paced.run(Duration::from_secs(1));
        let before = ProcessGpu::read(gpu.luid).expect("this process's GPU use");
        let (frames, bytes) = paced.run(PACED);
        let used = ProcessGpu::read(gpu.luid).expect("this process's GPU use").since(&before);
        println!(
            "{:?} {name}: {frames} frames, {} kB each\n{}",
            codec(),
            bytes / 1000 / usize::try_from(frames).expect("frames"),
            used.describe(frames)
        );
    }
}

#[test]
#[ignore = "measure: what each NVENC choice costs a GPU-bound load; GPU, NVENC, minutes"]
fn variants_print_what_each_costs_a_load() {
    let gpu = Gpu::of(platform::NVIDIA);
    let (width, height) = size();
    let scene = Pattern::scene(width, height.next_multiple_of(padding::BLOCK));
    let load = GpuLoad::start(GpuLoadConfig::parse(LOAD).expect("a load")).expect("the load runs");
    let alone = || {
        load.phase("alone");
        #[expect(clippy::disallowed_methods, reason = "the measurement's phase lasts this long")]
        std::thread::sleep(PACED);
        load.phase("between").rate()
    };
    // The clocks settle under the load.
    alone();
    let choices = choices();
    let mut lost = vec![Vec::new(); choices.len()];
    let mut before = alone();
    for _ in 0..ROUNDS {
        for ((_, choice), lost) in choices.iter().zip(&mut lost) {
            let mut paced = Paced::open(&gpu, *choice, &scene);
            paced.run(Duration::from_secs(1));
            load.phase("encoding");
            paced.run(PACED);
            let beside = load.phase("between").rate();
            drop(paced);
            let after = alone();
            lost.push(100.0 * (1.0 - beside / f64::midpoint(before, after)));
            before = after;
        }
    }
    for ((name, _), lost) in choices.iter().zip(&lost) {
        let mean = lost.iter().sum::<f64>() / f64::from(u32::try_from(lost.len()).expect("few"));
        println!("{:?} {name}: the load loses {mean:.2} % ({lost:.2?})", codec());
    }
    load.stop().expect("the load ran to its end");
}

/// The source of [`SOURCE`].
struct Source {
    file: PathBuf,
    size: (u32, u32),
    fps: u32,
    mbps: u32,
}

impl Source {
    fn named() -> Self {
        let text = std::env::var(SOURCE).expect("BSP_ENCODE_SOURCE names the frames");
        let mut parts = text.split('|');
        let mut next = || parts.next().expect("<file>|<width>|<height>|<fps>|<Mbit/s>");
        let file = PathBuf::from(next());
        let mut number = || next().parse().expect("a number");
        Self { file, size: (number(), number()), fps: number(), mbps: number() }
    }
}

/// Writes `packets` as ffmpeg reads them: AV1 in an IVF file, the others as they are.
fn write_stream(path: &Path, codec: VideoCodec, source: &Source, packets: &[Packet]) {
    let mut out = BufWriter::new(File::create(path).expect("create the stream"));
    let mut put = |bytes: &[u8]| out.write_all(bytes).expect("write the stream");
    if codec == VideoCodec::Av1 {
        let short = |n: u32| u16::try_from(n).expect("a size").to_le_bytes();
        put(b"DKIF\0\0 \0AV01");
        put(&short(source.size.0));
        put(&short(source.size.1));
        put(&source.fps.to_le_bytes());
        put(&1_u32.to_le_bytes());
        put(&u64::try_from(packets.len()).expect("frames").to_le_bytes());
    }
    for (frame, packet) in packets.iter().enumerate() {
        if codec == VideoCodec::Av1 {
            put(&u32::try_from(packet.data.len()).expect("a packet").to_le_bytes());
            put(&u64::try_from(frame).expect("frame").to_le_bytes());
        }
        put(&packet.data);
    }
}

#[test]
#[ignore = "measure: writes the stream each NVENC choice makes of a file; GPU, NVENC"]
fn variants_write_their_streams_of_a_file() {
    let (source, codec) = (Source::named(), codec());
    let (width, height) = source.size;
    let frame_len = usize::try_from(width * height * 3 / 2).expect("a frame");
    let gpu = Gpu::of(platform::NVIDIA);
    let config = EncoderConfig {
        width,
        height,
        frame_rate: FrameRate::fps(source.fps),
        ..config(codec, InputFormat::Nv12, RateControl::Bitrate(Bitrate::from_mbps(source.mbps)))
    };
    for (name, choice) in choices() {
        let mut encoder =
            Encoder::open_nvenc(&gpu.device, config, choice).expect("open the encoder");
        let texture = gpu.texture(width, height, InputFormat::Nv12);
        let input = encoder.register(&texture).expect("register");
        let mut frames = BufReader::new(File::open(&source.file).expect("the source"));
        let (mut frame, mut packets) = (vec![0; frame_len], Vec::new());
        let mut keep = |p: EncodedPacket<'_>| {
            packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
        };
        let mut count = 0_i64;
        // The end of the file ends the frames.
        while frames.read_exact(&mut frame).is_ok() {
            gpu.upload_bytes(&texture, &frame, width);
            let pts = Timestamp::from_hns(config.frame_rate.frame_duration().as_hns() * count);
            let taken = encoder.submit(input, pts, KeyframeRequest::Auto).expect("submit");
            assert_eq!(taken, SubmitOutcome::Submitted);
            while encoder.in_flight() > 0 {
                encoder.drain(DrainWait::Oldest(NO_BOUND), &mut keep).expect("drain");
            }
            count += 1;
        }
        encoder.finish(&mut keep).expect("finish");
        let kind = if codec == VideoCodec::Av1 { "ivf" } else { "es" };
        let stem = source.file.file_stem().expect("a name").to_string_lossy().into_owned();
        let label = name.replace([' ', ','], "-");
        let path = source.file.with_file_name(format!(
            "{stem}.{}.{}.{label}.{kind}",
            codec.label(),
            source.mbps
        ));
        write_stream(&path, codec, &source, &packets);
        let bytes: usize = packets.iter().map(|p| p.data.len()).sum();
        println!("{}: {count} frames, {bytes} bytes", path.display());
    }
}
