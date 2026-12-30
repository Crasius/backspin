//! The rows below the picture in an input texture (`bsp_encode`'s `nvenc::inputs`, Rows).

use bsp_testkit::gpu::ProcessGpu;

use super::*;

/// The rows bsp-gpu's output textures have a multiple of.
pub const BLOCK: u32 = 64;
const FRAMES: usize = 40;
/// Input textures, filled before the first submit: an upload is work on the graphics engine too.
const TEXTURES: usize = 8;

/// The stream of [`FRAMES`] frames whose textures have `rows` rows, those below the picture filled
/// with noise, and the packets this process submitted to the graphics engine meanwhile.
fn encoded(gpu: &Gpu, config: EncoderConfig, scene: &Pattern, rows: u32) -> (Vec<Vec<u8>>, u32) {
    let sizes = [config.width, config.height, rows].map(|n| usize::try_from(n).expect("a size"));
    let mut encoder = Encoder::open(&gpu.device, config).expect("open the encoder");
    let inputs: Vec<(ID3D11Texture2D, InputId)> = (0..TEXTURES)
        .map(|frame| {
            let texture = gpu.texture(config.width, rows, config.format);
            gpu.upload_bytes(&texture, &with_noise(scene.frame(frame), sizes), config.width);
            let input = encoder.register(&texture).expect("register");
            (texture, input)
        })
        .collect();
    let mut packets = Vec::with_capacity(FRAMES);
    let mut keep = |p: EncodedPacket<'_>| packets.push(p.data.to_vec());
    let mut before = None;
    for frame in 0..FRAMES + TEXTURES {
        // The uploads are done once the first frames are; what follows is the encoder's own.
        if frame == TEXTURES {
            before = Some(ProcessGpu::read(gpu.luid).expect("this process's GPU use"));
        }
        let pts = config.frame_rate.frame_duration().as_hns() * i64::try_from(frame).expect("few");
        let (_, input) = inputs[frame % TEXTURES];
        let taken = encoder.submit(input, Timestamp::from_hns(pts), KeyframeRequest::Auto);
        assert_eq!(taken.expect("submit"), SubmitOutcome::Submitted);
        while encoder.in_flight() > 0 {
            encoder.drain(DrainWait::Oldest(NO_BOUND), &mut keep).expect("drain");
        }
    }
    let now = ProcessGpu::read(gpu.luid).expect("this process's GPU use");
    let used = now.since(&before.expect("frames after the first"));
    encoder.finish(&mut keep).expect("finish");
    // Node 0 is the engine Direct3D draws with, and its first packet type a render packet.
    (packets, used.nodes[0].queue[0])
}

/// An NV12 frame of `width` x `height` as one of `rows` rows.
fn with_noise(frame: &[u8], [width, height, rows]: [usize; 3]) -> Vec<u8> {
    let (luma, chroma) = frame.split_at(width * height);
    let noise =
        |count: usize| (0..count * width).map(|at| u8::try_from(at * 31 % 251).expect("u8"));
    let mut out = luma.to_vec();
    out.extend(noise(rows - height));
    out.extend_from_slice(chroma);
    out.extend(noise((rows - height) / 2));
    out
}

/// A game loses rate to every pass on the engine it draws with. The heights are those of monitors
/// whose last block of 64 rows is a quarter, a half and more than a half full.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn rows_below_the_picture_spare_the_graphics_engine_and_change_no_byte() {
    let gpu = Gpu::of(platform::NVIDIA);
    for (width, height) in [(1280, 720), (2560, 1440), (1920, 1080)] {
        let scene = Pattern::scene(width, height);
        for codec in codecs() {
            let config =
                EncoderConfig { width, height, ..config(codec, InputFormat::Nv12, cbr_100_mbps()) };
            let (exact, passes) = encoded(&gpu, config, &scene, height);
            let (padded, spared) = encoded(&gpu, config, &scene, height.next_multiple_of(BLOCK));
            println!("{codec:?} {width}x{height}: {passes} passes exact, {spared} padded");
            assert_eq!(spared, 0, "{codec:?} {width}x{height}: passes on the graphics engine");
            assert!(exact == padded, "{codec:?} {width}x{height}: the padding shows in the stream");
        }
    }
}
