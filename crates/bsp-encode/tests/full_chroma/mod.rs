//! 4:4:4 on the GPU: what a chroma sample per pixel buys at the same bitrate, and what
//! it costs.
//!
//! One RGB scene is encoded as HEVC 4:2:0 and as HEVC 4:4:4 at the same constant bitrate: a
//! picture that pans like a game's, under a block of red digits on a dark ground and a thin red
//! crosshair, which stay where they are like a HUD. Each stream is decoded by NVDEC on the
//! adapter that encoded it (`crate::decode`; never a decoder on the CPU) into
//! full-resolution Y, Cb and Cr planes, the 4:2:0 chroma scaled up bilinearly from the centre of
//! each block as a player does ([`upsample`]), and compared with the planes of the scene: the PSNR
//! per plane over the digits, the crosshair and the whole picture. Crops at four times their size
//! and the printed table go to `tmp/chroma444-proof/`, or to the folder `BSP_CHROMA_PROOF` names.

use std::path::{Path, PathBuf};

use bsp_media::{Plane, VideoConfig};

use super::*;

/// The bitrates of the proof: the default of the settings, and one that starves the scene.
const PROOF_MBPS: [u32; 2] = [100, 20];
/// Two GOPs; the second one is measured, after the rate control settled.
const FRAMES: usize = 2 * FPS as usize;
/// The measured frames: every twelfth of the second half of the first GOP.
const SAMPLES: [usize; 6] = [72, 84, 96, 108, 120, 132];
const PROOF_DEADLINE: Duration = Duration::from_mins(15);

const W: usize = WIDTH as usize;
const H: usize = HEIGHT as usize;
/// The frames of the scene before it repeats.
const SCENE_FRAMES: usize = 8;

/// Left, top, right, bottom of the digits' dark panel.
const TEXT: [usize; 4] = [160, 120, 800, 360];
/// The square around the crosshair at the picture's centre.
const CROSS: [usize; 4] = [W / 2 - 24, H / 2 - 24, W / 2 + 24, H / 2 + 24];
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

/// The scene's Y, Cb and Cr planes at full resolution: what a perfect recording would show.
fn planes(rgb: &[[u8; 3]]) -> [Vec<u8>; 3] {
    let mut planes = [vec![0; W * H], vec![0; W * H], vec![0; W * H]];
    for (i, pixel) in rgb.iter().enumerate() {
        let yuv = yuv(pixel.map(f32::from));
        for (plane, value) in planes.iter_mut().zip(yuv) {
            plane[i] = code(value);
        }
    }
    planes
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

fn proof_folder() -> PathBuf {
    let folder = std::env::var_os("BSP_CHROMA_PROOF").map_or_else(
        || {
            Path::new(
                &std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
            )
            .join("../../tmp/chroma444-proof")
        },
        PathBuf::from,
    );
    std::fs::create_dir_all(&folder).expect("the proof folder");
    folder
}

/// What the stream's header says: the HEVC profile (1 Main, 4 Range Extensions), the chroma
/// format and bit depth, the colour description and the range.
fn describe(header: &[u8]) -> String {
    let info = VideoConfig::from_encoder(VideoCodec::Hevc, header).expect("the header").info();
    let sps = nal::nals(VideoCodec::Hevc, header).find(|n| n.kind == nal::HEVC_SPS);
    // Two bytes of NAL header, one of ids, then profile space, tier and profile_idc.
    let profile = sps.expect("a sequence parameter set").bytes[3] & 0x1f;
    format!(
        "profile {profile}, {:?} {}-bit, {:?}, full range {}",
        info.chroma, info.bit_depth, info.color, info.full_range
    )
}

/// A 4:2:0 chroma plane of `W / 2` x `H / 2` samples at full resolution, bilinear from the centre
/// of each 2 x 2 block as a player scales it: a full-resolution sample lies a quarter of a chroma
/// sample from the nearer one, so it weighs that one 3 to 1 against the next one, per axis.
fn upsample(plane: &[u8]) -> Vec<u8> {
    let (chroma_w, chroma_h) = (W / 2, H / 2);
    // The nearer and the farther chroma sample of full-resolution sample `x` of `n`.
    let pair = |x: usize, n: usize| {
        let near = x / 2;
        let far = if x.is_multiple_of(2) { near.saturating_sub(1) } else { (near + 1).min(n - 1) };
        (near, far)
    };
    // Rows first, at four times the value.
    let mut rows = vec![0_u16; chroma_w * H];
    for (y, row) in rows.chunks_exact_mut(chroma_w).enumerate() {
        let (near, far) = pair(y, chroma_h);
        for (x, value) in row.iter_mut().enumerate() {
            let sample = |r: usize| u16::from(plane[r * chroma_w + x]);
            *value = 3 * sample(near) + sample(far);
        }
    }
    let mut full = vec![0_u8; W * H];
    for (out, row) in full.as_chunks_mut::<W>().0.iter_mut().zip(rows.chunks_exact(chroma_w)) {
        for (x, value) in out.iter_mut().enumerate() {
            let (near, far) = pair(x, chroma_w);
            *value = u8::try_from((3 * row[near] + row[far] + 8) / 16).expect("a sample");
        }
    }
    full
}

/// The Y, Cb and Cr planes of `SAMPLES` of the stream at full resolution (module doc).
fn decoded(luid: u64, packets: &[Packet]) -> Vec<[Vec<u8>; 3]> {
    let header = in_band_header(VideoCodec::Hevc, &packets[0].data);
    let mut planes = Vec::with_capacity(SAMPLES.len());
    let stream = packets.iter().map(|p| p.data.as_slice());
    decode::frames(luid, VideoCodec::Hevc, &header, stream, |index, frame| {
        if !SAMPLES.contains(&index) {
            return;
        }
        assert_eq!(frame.bit_depth(), 8, "an 8-bit stream");
        let plane = |which| frame.plane(which).expect("a plane");
        let full = |which| {
            let chroma = plane(which);
            if chroma.width == W { chroma.data.to_vec() } else { upsample(chroma.data) }
        };
        planes.push([plane(Plane::Y).data.to_vec(), full(Plane::U), full(Plane::V)]);
    });
    assert_eq!(planes.len(), SAMPLES.len(), "the measured frames");
    planes
}

/// `[Y, Cb, Cr]` back to RGB: the inverse of [`yuv`].
fn rgb(yuv: [u8; 3]) -> [u8; 3] {
    let [y, cb, cr] = yuv.map(f32::from);
    let (y, cb, cr) = ((y - 16.0) / 219.0, (cb - 128.0) / 224.0, (cr - 128.0) / 224.0);
    let (r, b) = (y + 1.5748 * cr, y + 1.8556 * cb);
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    [r, g, b].map(|v| code(v * 255.0))
}

/// A crop of `region` of a decoded frame's `planes` at four times its size, as an RGB PNG next to
/// the proof's table.
fn crop(folder: &Path, name: &str, planes: &[Vec<u8>; 3], region: [usize; 4]) {
    const SCALE: usize = 4;
    let [left, top, right, bottom] = region;
    let mut pixels = Vec::with_capacity((right - left) * (bottom - top) * 3 * SCALE * SCALE);
    for y in (top..bottom).flat_map(|y| [y; SCALE]) {
        for x in (left..right).flat_map(|x| [x; SCALE]) {
            let at = y * W + x;
            pixels.extend(rgb([planes[0][at], planes[1][at], planes[2][at]]));
        }
    }
    let size = ((right - left) * SCALE, (bottom - top) * SCALE);
    write_png(&folder.join(format!("{name}.png")), size, png::ColorType::Rgb, &pixels);
}

#[expect(clippy::cast_precision_loss, reason = "sums of squared errors printed as a PSNR")]
fn psnr(decoded: &[u8], source: &[u8], region: [usize; 4]) -> f64 {
    let [left, top, right, bottom] = region;
    let mut sum = 0_u64;
    for y in top..bottom {
        let row = y * W;
        let pairs = decoded[row + left..row + right].iter().zip(&source[row + left..row + right]);
        sum += pairs.map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum::<u64>();
    }
    if sum == 0 {
        return 99.0;
    }
    let count = (right - left) * (bottom - top);
    10.0 * (255.0_f64.powi(2) * count as f64 / sum as f64).log10()
}

/// One encode of the scene: its packets and the mean and worst time from submit to packet with
/// one frame in flight, in milliseconds.
fn encode_scene(format: InputFormat, mbps: u32, frames: &[Vec<u8>]) -> (Vec<Packet>, f64, f64) {
    let rate = RateControl::Bitrate(Bitrate::from_mbps(mbps));
    let config = config(VideoCodec::Hevc, format, rate);
    let pitch = if format == InputFormat::Nv12 { WIDTH } else { WIDTH * 4 };
    let pattern = Pattern::frames(pitch, frames);
    let mut rig = Rig::with_pattern(config, pattern).expect("open the encoder");
    let clock = QpcClock;
    let mut packets = Vec::with_capacity(FRAMES);
    let (mut total, mut worst) = (TimeSpan::ZERO, TimeSpan::ZERO);
    for frame in 0..FRAMES {
        let (texture, input) = &rig.pool[frame % POOL];
        rig.gpu.upload(texture, &rig.pattern, frame);
        let pts = rig.pts(frame);
        let submitted = clock.now();
        rig.encoder.submit(*input, pts, KeyframeRequest::Auto).expect("submit");
        let wait = DrainWait::Oldest(TimeSpan::from_millis(1000));
        let keep = |p: EncodedPacket<'_>| {
            packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
        };
        rig.encoder.drain(wait, keep).expect("drain");
        let latency = clock.now().since(submitted);
        total = total + latency;
        worst = worst.max(latency);
    }
    rig.encoder.finish(&mut |_: EncodedPacket<'_>| {}).expect("finish");
    assert_eq!(packets.len(), FRAMES);
    let mean = total.as_secs_f64() * 1000.0 / f64::from(u32::try_from(FRAMES).expect("frames"));
    (packets, mean, worst.as_secs_f64() * 1000.0)
}

/// The proof (module doc).
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with HEVC 4:4:4 NVENC and NVDEC and no game running"]
fn full_chroma_keeps_red_text_and_a_crosshair_at_the_same_bitrate() {
    let _watchdog = Watchdog::new("chroma-proof", PROOF_DEADLINE);
    if !support().full_chroma.has(VideoCodec::Hevc) {
        println!("this GPU's NVENC has no HEVC 4:4:4: nothing to prove here");
        return;
    }
    let folder = proof_folder();
    let luid = Gpu::of(platform::NVIDIA).luid;
    let scene: Vec<Vec<[u8; 3]>> = (0..SCENE_FRAMES).map(scene_rgb).collect();
    let sources: Vec<[Vec<u8>; 3]> =
        SAMPLES.iter().map(|n| planes(&scene[n % SCENE_FRAMES])).collect();
    let mut by_format: [Vec<Vec<u8>>; 2] = Default::default();
    for frame in &scene {
        for (list, input) in by_format.iter_mut().zip(inputs(frame)) {
            list.push(input);
        }
    }
    let formats = [(InputFormat::Nv12, "420"), (InputFormat::Ayuv, "444")];
    let mut table = String::from(
        "| Mbit/s | Input | Stream Mbit/s | Encode ms mean / worst | Digits Y / Cb / Cr dB | \
         Crosshair Y / Cb / Cr dB | Picture Y / Cb / Cr dB | Stream |\n|---|---|---|---|---|---|---|---|\n",
    );
    for mbps in PROOF_MBPS {
        for ((format, label), frames) in formats.into_iter().zip(&by_format) {
            let (packets, mean, worst) = encode_scene(format, mbps, frames);
            let bytes: usize = packets.iter().map(|p| p.data.len()).sum();
            let frames_out = decoded(luid, &packets);
            let whole = [0, 0, W, H];
            let of = |region: [usize; 4]| -> String {
                let per_plane: Vec<String> = (0..3)
                    .map(|plane| {
                        let sum: f64 = frames_out
                            .iter()
                            .zip(&sources)
                            .map(|(out, source)| psnr(&out[plane], &source[plane], region))
                            .sum();
                        #[expect(clippy::cast_precision_loss, reason = "a mean over six frames")]
                        let mean = sum / SAMPLES.len() as f64;
                        format!("{mean:.1}")
                    })
                    .collect();
                per_plane.join(" / ")
            };
            // What the flat patches decode to, against what the conversion writes.
            let flat = |index: usize| -> String {
                let at = (PATCHES[1] + 32) * W + PATCHES[0] + index * 64 + 32;
                let got: Vec<u8> = frames_out[0].iter().map(|plane| plane[at]).collect();
                let want: Vec<u8> = sources[0].iter().map(|plane| plane[at]).collect();
                format!("{got:?} for {want:?}")
            };
            println!(
                "{label} at {mbps} Mbit/s: red {}, green {}, blue {}, white {}",
                flat(0),
                flat(1),
                flat(2),
                flat(3)
            );
            let name = format!("hevc-{label}-{mbps}mbps");
            let digits = [TEXT[0], TEXT[1], TEXT[0] + 240, TEXT[1] + 150];
            crop(&folder, &format!("{name}-digits"), &frames_out[3], digits);
            crop(&folder, &format!("{name}-crosshair"), &frames_out[3], CROSS);
            #[expect(clippy::cast_precision_loss, reason = "a byte count printed as a rate")]
            let stream_mbps = bytes as f64 * 8.0 * f64::from(FPS) / FRAMES as f64 / 1e6;
            let row = format!(
                "| {mbps} | {label} | {stream_mbps:.1} | {mean:.2} / {worst:.2} | {} | {} | {} | {} |\n",
                of(TEXT),
                of(CROSS),
                of(whole),
                describe(&in_band_header(VideoCodec::Hevc, &packets[0].data))
            );
            print!("{row}");
            table.push_str(&row);
        }
    }
    std::fs::write(folder.join("table.md"), &table).expect("write the table");
    println!("{table}");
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
