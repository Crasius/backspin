//! Sharper regions on the GPU: what a QP delta map does to the picture inside and
//! outside a region at the same bitrate, per codec; that the regions change between two frames
//! of a running session; and that a frame with a map allocates nothing.
//!
//! The picture is `Pattern::scene`, which costs more bits than [`PROOF_MBPS`] buys, so the
//! quantizer is what limits the quality and a delta shows. Each stream is decoded on the GPU that
//! encoded it (`crate::decode`) and compared with the frames that went in: the PSNR of the
//! luma inside the region and of the rest. The crops at the region's corner go to
//! `tmp/region-proof/`, or to the folder `BSP_REGION_PROOF` names.

use std::path::{Path, PathBuf};

use bsp_encode::nvenc_qp_delta;
use bsp_encode::regions::MarkedRegion;
use bsp_model::settings::{SharpRegion, Sharpness};
use bsp_model::units::FrameSize;

use super::*;

/// The bitrate of the proof: low for the scene at 2560 x 1440 and 144 fps.
const PROOF_MBPS: u32 = 20;
/// Two GOPs; the second one is measured, after the rate control settled.
const FRAMES: usize = 2 * FPS as usize;
/// The measured frames of a GOP that starts at frame 0: every twelfth of its second half.
const SAMPLES: [usize; 6] = [72, 84, 96, 108, 120, 132];
const PROOF_DEADLINE: Duration = Duration::from_mins(15);

const SIZE: FrameSize = FrameSize::new(WIDTH, HEIGHT);
const LUMA_LEN: usize = WIDTH as usize * HEIGHT as usize;

/// A region off the centre and its mirror image, which no map marks: a map that landed
/// anywhere else than on its region shows in the mirror.
const OFF_CENTRE: SharpRegion =
    SharpRegion { x: 1_000, y: 1_500, width: 3_000, height: 3_000, strength: Sharpness::High };
const MIRROR: SharpRegion = SharpRegion { x: 6_000, y: 5_500, ..OFF_CENTRE };

fn proof_folder() -> PathBuf {
    let folder = std::env::var_os("BSP_REGION_PROOF").map_or_else(
        || {
            Path::new(
                &std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
            )
            .join("../../tmp/region-proof")
        },
        PathBuf::from,
    );
    std::fs::create_dir_all(&folder).expect("the proof folder");
    folder
}

fn scene_rig(codec: VideoCodec, mbps: u32) -> Rig {
    let rate = RateControl::Bitrate(Bitrate::from_mbps(mbps));
    let config = config(codec, InputFormat::Nv12, rate);
    Rig::with_pattern(config, Pattern::scene(WIDTH, HEIGHT)).expect("open the encoder")
}

fn name(codec: VideoCodec) -> String {
    format!("{codec:?}").to_lowercase()
}

/// A crop of 192 x 144 pixels of `luma` around `region`'s top left corner at three times its
/// size, the inside and the outside of the region side by side, as a grey PNG in `folder`.
fn corner_crop(folder: &Path, name: &str, luma: &[u8], region: SharpRegion) {
    const SCALE: usize = 3;
    let [left, top, ..] = region.pixels(SIZE).map(|v| usize::try_from(v).expect("pixel"));
    let (x, y) = (left.saturating_sub(96), top.saturating_sub(72));
    let width = usize::try_from(WIDTH).expect("width");
    let mut crop = Vec::with_capacity(192 * 144 * SCALE * SCALE);
    for row in 0..144 * SCALE {
        let line = &luma[(y + row / SCALE) * width + x..][..192];
        crop.extend(line.iter().flat_map(|&sample| [sample; SCALE]));
    }
    write_png(
        &folder.join(format!("{name}.png")),
        (192 * SCALE, 144 * SCALE),
        png::ColorType::Grayscale,
        &crop,
    );
}

/// The summed squared error and the pixel count of `decoded` against `source` inside `region`.
fn squared_error(decoded: &[u8], source: &[u8], region: [u32; 4]) -> (u64, u64) {
    let [left, top, right, bottom] = region.map(|v| usize::try_from(v).expect("pixel"));
    let width = usize::try_from(WIDTH).expect("width");
    let mut sum = 0_u64;
    for y in top..bottom {
        let row = y * width;
        let pairs = decoded[row + left..row + right].iter().zip(&source[row + left..row + right]);
        sum += pairs.map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum::<u64>();
    }
    (sum, u64::try_from((right - left) * (bottom - top)).expect("count"))
}

#[expect(clippy::cast_precision_loss, reason = "sums of squared errors printed as a PSNR")]
fn psnr((sum, count): (u64, u64)) -> f64 {
    if sum == 0 {
        return 99.0;
    }
    10.0 * (255.0_f64.powi(2) * count as f64 / sum as f64).log10()
}

/// The PSNR of the luma inside each of `regions` and outside all of them, over `frames` of the
/// stream; frame `n` of the stream shows frame `n` of the scene.
fn quality(
    pattern: &Pattern,
    decoded: &[Vec<u8>],
    frames: &[usize],
    regions: &[SharpRegion],
) -> (Vec<f64>, f64) {
    let mut inside = vec![(0_u64, 0_u64); regions.len()];
    let mut all = (0_u64, 0_u64);
    for (picture, &frame) in decoded.iter().zip(frames) {
        let source = pattern.luma(frame, LUMA_LEN);
        let (sum, count) = squared_error(picture, source, [0, 0, WIDTH, HEIGHT]);
        all = (all.0 + sum, all.1 + count);
        for (total, region) in inside.iter_mut().zip(regions) {
            let (sum, count) = squared_error(picture, source, region.pixels(SIZE));
            *total = (total.0 + sum, total.1 + count);
        }
    }
    let marked = inside.iter().fold((0, 0), |acc, part| (acc.0 + part.0, acc.1 + part.1));
    let rest = (all.0 - marked.0, all.1 - marked.1);
    (inside.into_iter().map(psnr).collect(), psnr(rest))
}

/// One row of the proof: a stream of the scene with `delta` on `region`'s blocks (0: no map).
struct Row {
    mbps: f64,
    region: f64,
    rest: f64,
}

fn proof_row(
    folder: &Path,
    (codec, mbps): (VideoCodec, u32),
    label: &str,
    region: SharpRegion,
    delta: i8,
) -> Row {
    let mut rig = scene_rig(codec, mbps);
    assert!(delta == 0 || rig.encoder.takes_regions(), "{codec:?}: NVENC took no QP delta map");
    rig.encoder.set_qp_regions(std::iter::once(MarkedRegion { region, value: delta }));
    let mut packets = Vec::with_capacity(FRAMES);
    let mut keep = |p: EncodedPacket<'_>| {
        packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
    };
    for frame in 0..FRAMES {
        rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
    }
    let header = rig.encoder.sequence_header().expect("sequence header");
    rig.encoder.finish(&mut keep).expect("finish");
    assert_eq!(packets.len(), FRAMES);
    let second = FPS as usize;
    let mbps = mbps_per_step(&packets[second..], second)[0];
    let frames = SAMPLES.map(|n| second + n);
    let stream = packets.iter().map(|p| p.data.as_slice());
    let decoded = decode::luma(rig.gpu.luid, codec, &header, stream, &frames);
    let (inside, rest) = quality(&rig.pattern, &decoded, &frames, &[region]);
    corner_crop(folder, &format!("{}-{label}", name(codec)), &decoded[5], region);
    Row { mbps, region: inside[0], rest }
}

/// The proof: at the same bitrate each strength step makes the centre region sharper,
/// and the rest pays for it. Prints the table and writes a crop per row.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and NVDEC and no game running"]
fn each_step_sharpens_the_region_at_the_same_bitrate() {
    let _watchdog = Watchdog::new("region proof", PROOF_DEADLINE);
    let folder = proof_folder();
    let region = SharpRegion::CENTRE;
    println!("| codec | step | delta | Mbit/s | region PSNR dB | rest PSNR dB |");
    for codec in codecs() {
        let off = proof_row(&folder, (codec, PROOF_MBPS), "off", region, 0);
        println!("| {codec:?} | off | 0 | {:.1} | {:.2} | {:.2} |", off.mbps, off.region, off.rest);
        let mut last = off.region;
        for step in Sharpness::ALL {
            let delta = nvenc_qp_delta(codec, step);
            let label = step.label().to_lowercase();
            let row = proof_row(&folder, (codec, PROOF_MBPS), &label, region, delta);
            println!(
                "| {codec:?} | {label} | {delta} | {:.1} | {:.2} ({:+.2}) | {:.2} ({:+.2}) |",
                row.mbps,
                row.region,
                row.region - off.region,
                row.rest,
                row.rest - off.rest
            );
            assert!(row.region > last + 0.2, "{codec:?} {label}: the region is not sharper");
            assert!(row.rest < off.rest + 0.1, "{codec:?} {label}: the rest did not pay");
            // One second of a constant bitrate swings by what one large frame weighs; a map that
            // cost bitrate would show as a size that grows with every step.
            let drift = (row.mbps - off.mbps).abs() / off.mbps;
            assert!(
                drift < 0.2,
                "{codec:?} {label}: {:.1} against {:.1} Mbit/s",
                row.mbps,
                off.mbps
            );
            last = row.region;
        }
    }
    println!("crops: {}", folder.display());
}

/// What a delta buys per codec, for the choice of the steps (`nvenc_qp_delta`): the same rows for
/// a ladder of deltas in each codec's own units, at the proof's bitrate and at three times it.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and NVDEC and no game running"]
fn prints_what_a_delta_buys_per_codec() {
    let _watchdog = Watchdog::new("delta ladder", PROOF_DEADLINE);
    let folder = proof_folder();
    println!("| codec | target Mbit/s | delta | Mbit/s | region PSNR dB | rest PSNR dB |");
    for codec in codecs() {
        let ladder: &[i8] = match codec {
            VideoCodec::Av1 => &[0, -8, -16, -32, -64, -120],
            VideoCodec::Hevc | VideoCodec::H264 => &[0, -2, -4, -8, -14, -20],
        };
        for mbps in [PROOF_MBPS, 3 * PROOF_MBPS] {
            for &delta in ladder {
                let label = format!("delta{}-{mbps}", delta.unsigned_abs());
                let row = proof_row(&folder, (codec, mbps), &label, SharpRegion::CENTRE, delta);
                println!(
                    "| {codec:?} | {mbps} | {delta} | {:.1} | {:.2} | {:.2} |",
                    row.mbps, row.region, row.rest
                );
            }
        }
    }
}

/// The regions change between two frames of a running session (`Encoder::set_regions`): one
/// second without, one with a region off the centre, one without again. The stream stays one
/// stream under its header with keyframes at the GOP starts only, the region is sharper in the
/// second of its map alone, and its mirror image never is: the map lies on its blocks.
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and NVDEC and no game running"]
fn regions_change_between_two_frames_of_the_running_session() {
    let _watchdog = Watchdog::new("region change", PROOF_DEADLINE);
    let second = FPS as usize;
    let regions = SharpRegions::from_slice(&[OFF_CENTRE]);
    for codec in codecs() {
        let mut rig = scene_rig(codec, PROOF_MBPS);
        let header = rig.encoder.sequence_header().expect("sequence header");
        let mut packets = Vec::with_capacity(3 * second);
        let mut keep = |p: EncodedPacket<'_>| {
            packets.push(Packet { data: p.data.to_vec(), pts: p.pts, keyframe: p.keyframe });
        };
        for (step, list) in
            [SharpRegions::NONE, regions, SharpRegions::NONE].into_iter().enumerate()
        {
            rig.encoder.set_regions(list);
            assert_eq!(rig.encoder.config().regions, list);
            for frame in step * second..(step + 1) * second {
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut keep);
            }
        }
        assert_eq!(rig.encoder.sequence_header().expect("sequence header"), header);
        rig.encoder.finish(&mut keep).expect("finish");
        let frame_duration = rig.frame_duration;
        let keyframes = check_stream(codec, &packets, frame_duration);
        assert_eq!(keyframes, [0, second, 2 * second], "{codec:?}: the GOP's keyframes only");

        let parts: Vec<[usize; 6]> =
            (0..3).map(|step| SAMPLES.map(|n| step * second + n)).collect();
        let stream = packets.iter().map(|p| p.data.as_slice());
        let decoded = decode::luma(rig.gpu.luid, codec, &header, stream, parts.as_flattened());
        let mut marked = Vec::new();
        for (frames, decoded) in parts.iter().zip(decoded.chunks(SAMPLES.len())) {
            let (inside, rest) = quality(&rig.pattern, decoded, frames, &[OFF_CENTRE, MIRROR]);
            marked.push((inside[0], inside[1], rest));
        }
        println!("{codec:?}: (region, mirror, rest) PSNR dB without, with, without: {marked:.2?}");
        let [before, with, after] = [marked[0], marked[1], marked[2]];
        assert!(with.0 > before.0 + 1.0 && with.0 > after.0 + 1.0, "{codec:?}: {marked:.2?}");
        assert!(with.1 < before.1 + 0.3, "{codec:?}: the mirror got sharper: {marked:.2?}");
    }
}

/// A frame with a map, and a change of the regions, allocate nothing (PL-03).
#[test]
#[ignore = "gpu: needs an NVIDIA GPU with NVENC and no game running"]
fn frames_with_a_map_and_a_change_of_regions_allocate_nothing() {
    let _watchdog = Watchdog::new("region allocations", DEADLINE);
    let centre = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
    let two = SharpRegions::from_slice(&[SharpRegion::CENTRE, OFF_CENTRE]);
    for codec in codecs() {
        let mut config = config(codec, InputFormat::Nv12, cbr_100_mbps());
        config.regions = centre;
        let mut rig = Rig::open(config).expect("open");
        let mut packets = 0_usize;
        let mut on_packet = |_: EncodedPacket<'_>| packets += 1;
        for frame in 0..30 {
            rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
        }
        let ((), allocations) = count_allocations(|| {
            for frame in 30..1030 {
                if frame % 100 == 0 {
                    rig.encoder.set_regions(if frame % 200 == 0 { two } else { centre });
                }
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
            }
        });
        rig.encoder.finish(&mut on_packet).unwrap();
        assert_eq!(packets, 1030);
        assert_eq!(allocations, 0, "{codec:?}: frames with a map allocated");
        println!("{codec:?}: 1000 frames with a map and 10 region changes, 0 allocations");
    }
}
