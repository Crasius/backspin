//! 4:4:4 on the GPU: a full-chroma HEVC session with live rate changes and sharper regions.
//!
//! Its input is an RGB scene: a picture that pans like a game's, under a block of red digits on a
//! dark ground and a thin red crosshair, which stay where they are like a HUD.

use super::*;

const W: usize = WIDTH as usize;
const H: usize = HEIGHT as usize;
/// The frames of the scene before it repeats.
const SCENE_FRAMES: usize = 8;

/// Left, top, right, bottom of the digits' dark panel.
const TEXT: [usize; 4] = [160, 120, 800, 360];
/// Four flat patches (red, green, blue, white), 64 pixels each, from this corner to the right.
const PATCHES: [usize; 2] = [160, 1200];
const PATCH_COLOURS: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];

/// The digits 0 to 9, five by seven pixels, a row per byte.
const DIGITS: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
    [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
];

const RED: [u8; 3] = [255, 40, 40];
const DARK: [u8; 3] = [18, 18, 22];

fn hash(x: usize, y: usize, seed: usize) -> usize {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

fn byte(value: usize) -> u8 {
    u8::try_from(value.min(255)).expect("a byte")
}

/// Whether the digits' panel shows a stroke at `(x, y)` inside it: rows of the ten digits, the
/// upper rows one pixel a stroke, the lower rows two.
fn stroke(x: usize, y: usize) -> bool {
    let scale = if y < 96 { 1 } else { 2 };
    let (cell_w, cell_h) = (8 * scale, 12 * scale);
    let (cx, cy) = ((x % cell_w) / scale, (y % cell_h) / scale);
    let digit = (x / cell_w + y / cell_h) % 10;
    (1..6).contains(&cx) && (2..9).contains(&cy) && DIGITS[digit][cy - 2] >> (5 - cx) & 1 == 1
}

/// Frame `k` of the scene as RGB, a pixel after the other.
fn scene_rgb(k: usize) -> Vec<[u8; 3]> {
    let mut frame = vec![[0_u8; 3]; W * H];
    for (y, row) in frame.as_chunks_mut::<W>().0.iter_mut().enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            // The moving picture: two layers of shaded, tinted blocks, stripes and lines that pan
            // against each other under a little noise (as `Pattern::scene`).
            let (ax, ay) = (x + 4 * k, y + 2 * k);
            let near = hash(ax / 24, ay / 24, 0) % 48 + ((ax / 3 + ay / 5) % 2) * 12;
            let (bx, by) = (x + 3 * (SCENE_FRAMES - k), y + k);
            let line = if (bx + by) % 16 == 0 { 30 } else { 0 };
            let far = hash(bx / 40, by / 40, 1) % 40 + line + ((bx + by) / 8) % 32;
            let luma = 40 + near + far + hash(x, y, k + 2) % 5;
            let tint = hash(ax / 24, ay / 24, 7);
            *pixel = [
                byte(luma + tint % 40),
                byte(luma + (tint >> 8) % 40),
                byte(luma + (tint >> 16) % 40),
            ];
            let inside = |r: [usize; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
            if inside(TEXT) {
                *pixel = if stroke(x - TEXT[0], y - TEXT[1]) { RED } else { DARK };
            }
            // The crosshair: one-pixel arms of twelve pixels with a gap of four at the centre.
            let (dx, dy) = (x.abs_diff(W / 2), y.abs_diff(H / 2));
            if (dx == 0 && (4..16).contains(&dy)) || (dy == 0 && (4..16).contains(&dx)) {
                *pixel = [255, 0, 0];
            }
            let patch = (x.wrapping_sub(PATCHES[0])) / 64;
            if patch < 4 && (PATCHES[1]..PATCHES[1] + 64).contains(&y) && x >= PATCHES[0] {
                *pixel = PATCH_COLOURS[patch];
            }
        }
    }
    frame
}

/// BT.709 limited range, as bsp-gpu's conversion writes it: `[Y, Cb, Cr]` unrounded.
fn yuv(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| v / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
}

fn code(value: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a code value rounded into 0..=255"
    )]
    let code = value.round().clamp(0.0, 255.0) as u8;
    code
}

/// The frame as the two inputs: NV12 (chroma the mean of each 2x2 block, as bsp-gpu's 4:2:0
/// conversion makes it) and AYUV (bytes Cr, Cb, luma, alpha, as its 4:4:4 conversion does).
fn inputs(rgb: &[[u8; 3]]) -> [Vec<u8>; 2] {
    let mut nv12 = vec![0_u8; W * H * 3 / 2];
    let mut ayuv = vec![0_u8; W * H * 4];
    for (i, pixel) in rgb.iter().enumerate() {
        let [y, u, v] = yuv(pixel.map(f32::from)).map(code);
        nv12[i] = y;
        ayuv[i * 4..i * 4 + 4].copy_from_slice(&[v, u, y, 255]);
    }
    for by in 0..H / 2 {
        for bx in 0..W / 2 {
            let mut mean = [0.0_f32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let pixel = rgb[(by * 2 + dy) * W + bx * 2 + dx];
                for (sum, value) in mean.iter_mut().zip(pixel) {
                    *sum += f32::from(value) / 4.0;
                }
            }
            let [_, u, v] = yuv(mean).map(code);
            let at = W * H + by * W + bx * 2;
            nv12[at] = u;
            nv12[at + 1] = v;
        }
    }
    [nv12, ayuv]
}

/// What a 4:4:4 session keeps of the 4:2:0 one's abilities: another bitrate and constant
/// quality in the running session under the header of its open, the sharper regions
/// between two frames, and a steady state that allocates nothing with a map on every frame.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with HEVC 4:4:4 NVENC and no game running"]
fn a_full_chroma_session_takes_rate_changes_and_regions_and_allocates_nothing() {
    use bsp_model::settings::{SharpRegion, Sharpness};

    const STEP: usize = 200;
    let _watchdog = Watchdog::new("chroma-session", DEADLINE);
    if !support().full_chroma.has(VideoCodec::Hevc) {
        println!("this GPU's NVENC has no HEVC 4:4:4: nothing to check here");
        return;
    }
    // Every other codec refuses AYUV, whatever its cap says: none of them plays back in hardware.
    let frames: Vec<Vec<u8>> =
        (0..SCENE_FRAMES).map(|k| inputs(&scene_rgb(k))[1].clone()).collect();
    let pattern = || Pattern::frames(WIDTH * 4, &frames);
    for codec in [VideoCodec::Av1, VideoCodec::H264] {
        let refused =
            Rig::with_pattern(config(codec, InputFormat::Ayuv, cbr_100_mbps()), pattern());
        assert!(
            matches!(refused, Err(EncodeError::FullChromaUnsupported(refused)) if refused == codec),
            "{codec:?} took AYUV"
        );
    }
    let cbr = |mbps| RateControl::Bitrate(Bitrate::from_mbps(mbps));
    // Opened at constant quality's maximum, so the level takes the switch to it (`nvenc_gpu`,
    // the live rate change).
    let config = config(VideoCodec::Hevc, InputFormat::Ayuv, cbr(200));
    let mut rig = Rig::with_pattern(config, pattern()).expect("open");
    assert!(rig.encoder.takes_regions(), "a 4:4:4 session opens with the QP delta map");
    let header = rig.encoder.sequence_header().expect("header");
    let mut packets = Vec::with_capacity(4 * STEP);
    let mut keep = |p: EncodedPacket<'_>| {
        packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
    };
    for frame in 0..STEP {
        rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
    }
    let lower = rig.encoder.set_rate_control(cbr(20)).expect("a lower bitrate in the session");
    for frame in STEP..2 * STEP {
        rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
    }
    let quality = rig.encoder.set_rate_control(RateControl::Quality(30)).expect("constant quality");
    let centre = SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE };
    rig.encoder.set_regions(SharpRegions::from_slice(&[centre]));
    for frame in 2 * STEP..3 * STEP {
        rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
    }
    assert_eq!(rig.encoder.sequence_header().expect("header"), header, "the header stays");
    let mut steady = 0_usize;
    let mut count = |_: EncodedPacket<'_>| steady += 1;
    let ((), allocations) = count_allocations(|| {
        for frame in 3 * STEP..4 * STEP {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut count);
        }
    });
    rig.encoder.finish(&mut count).expect("finish");
    assert_eq!(allocations, 0, "submit and drain with a region map allocated");
    assert_eq!(packets.len() + steady, 4 * STEP);
    let keyframes = check_stream(VideoCodec::Hevc, &packets, config.frame_rate.frame_duration());
    let mbps = mbps_per_step(&packets, STEP);
    println!(
        "HEVC 4:4:4: {lower:?} then {quality:?} with the Centre region, {mbps:.1?} Mbit/s per \
         {STEP} frames, keyframes {keyframes:?}, level and tier {:?}, {STEP} frames with a map: \
         0 allocations",
        level_and_tier(VideoCodec::Hevc, &header)
    );
    assert!(mbps[1] < mbps[0] / 2.0, "the lower bitrate was not taken: {mbps:.1?}");
}
