//! Sharper regions on AMF: what the importance map does to the picture inside
//! and outside a region at the same bitrate, per codec; that a constant quality takes none; and
//! that the regions change between two frames of a running session without a keyframe.
//!
//! The picture is `Pattern::scene`, which costs more bits than [`PROOF_MBPS`] buys, so the
//! quantiser limits the quality and a map shows. Each stream is decoded on the adapter that
//! encoded it (`crate::decode`) and compared with the frames that went in: the PSNR of the luma
//! inside the region and of the rest.

use bsp_model::settings::Sharpness;
use bsp_model::units::FrameSize;

use super::*;

/// The bitrate of the proof: low for the scene at 1920 x 1080 and 60 fps.
const PROOF_MBPS: u32 = 6;
/// The quality of the constant-quality check.
const PROOF_QUALITY: u8 = 32;
/// Two GOPs; the second one is measured, after the rate control settled.
const FRAMES: usize = 2 * FPS as usize;
/// The measured frames of a GOP: every fifth of its second half.
const SAMPLES: [usize; 6] = [30, 35, 40, 45, 50, 55];
const PROOF_DEADLINE: Duration = Duration::from_mins(15);

const SIZE: FrameSize = FrameSize::new(WIDTH, HEIGHT);
const LUMA_LEN: usize = WIDTH as usize * HEIGHT as usize;

/// A region off the centre and its mirror image, which no map marks.
pub const OFF_CENTRE: SharpRegion =
    SharpRegion { x: 1_000, y: 1_500, width: 3_000, height: 3_000, strength: Sharpness::High };
const MIRROR: SharpRegion = SharpRegion { x: 6_000, y: 5_500, ..OFF_CENTRE };

fn scene_rig(codec: VideoCodec, rate_control: RateControl) -> Rig {
    let config = config(codec, InputFormat::Nv12, rate_control);
    Rig::with_pattern(config, Pattern::scene(WIDTH, HEIGHT)).expect("open the encoder")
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

/// The PSNR of the luma inside each of `regions` and outside all of them, over `frames`.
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

/// One row of the proof.
struct Row {
    mbps: f64,
    region: f64,
    rest: f64,
}

/// A stream of the scene under `rate_control` with `regions` from the open.
fn proof_row(codec: VideoCodec, rate_control: RateControl, region: SharpRegion, on: bool) -> Row {
    let mut rig = scene_rig(codec, rate_control);
    assert!(!on || rig.encoder.takes_regions(), "{codec:?}: AMF takes no importance map");
    rig.encoder.set_regions(if on {
        SharpRegions::from_slice(&[region])
    } else {
        SharpRegions::NONE
    });
    let mut packets = Vec::with_capacity(FRAMES);
    let mut on_packet = keep(&mut packets);
    for frame in 0..FRAMES {
        rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
    }
    let header = rig.encoder.sequence_header().expect("sequence header");
    rig.encoder.finish(&mut on_packet).expect("finish");
    drop(on_packet);
    assert_eq!(packets.len(), FRAMES);
    let second = FPS as usize;
    let mbps = mbps_per_step(&packets[second..], second, FPS)[0];
    let frames = SAMPLES.map(|n| second + n);
    let stream = packets.iter().map(|p| p.data.as_slice());
    let decoded = decode::luma(rig.gpu.luid, codec, &header, stream, &frames);
    let (inside, rest) = quality(&rig.pattern, &decoded, &frames, &[region]);
    Row { mbps, region: inside[0], rest }
}

/// Per codec at a bitrate: each strength step on the centre region against no map. Prints the
/// table. The stream holds its size, the region gets sharper with every step
/// and by at least 0.5 dB, and at the strongest step the rest pays for it. \[measured\] At the low
/// step AMF's rate control spends 15 to 18 % more in the measured second, so the rest of H.264
/// gained 0.14 dB there, and its low step came within 0.13 dB of the medium one; the steps above it
/// hold the bitrate and the rest pays.
#[test]
#[ignore = "gpu: AMD"]
fn each_step_sharpens_the_region_at_the_same_bitrate() {
    let _watchdog = Watchdog::new("region proof", PROOF_DEADLINE);
    let region = SharpRegion::CENTRE;
    let rate = cbr(PROOF_MBPS);
    println!("| codec | step | Mbit/s | region PSNR dB | rest PSNR dB |");
    // The whole table is printed first, then what broke the proof.
    let mut misses = Vec::new();
    for codec in codecs() {
        let off = proof_row(codec, rate, region, false);
        println!("| {codec:?} | off | {:.1} | {:.2} | {:.2} |", off.mbps, off.region, off.rest);
        let mut last = off.region;
        for step in Sharpness::ALL {
            let label = step.label().to_lowercase();
            let marked = SharpRegion { strength: step, ..region };
            let row = proof_row(codec, rate, marked, true);
            println!(
                "| {codec:?} | {label} | {:.1} | {:.2} ({:+.2}) | {:.2} ({:+.2}) |",
                row.mbps,
                row.region,
                row.region - off.region,
                row.rest,
                row.rest - off.rest
            );
            if row.region <= last || row.region < off.region + 0.5 {
                misses.push(format!("{codec:?} {label}: the region is not sharper"));
            }
            if step == Sharpness::High && row.rest >= off.rest {
                misses.push(format!("{codec:?} {label}: the rest did not pay"));
            }
            // One second of a constant bitrate swings by what one large frame weighs.
            let drift = (row.mbps - off.mbps).abs() / off.mbps;
            if drift >= 0.2 {
                misses.push(format!("{codec:?} {label}: {:.1} against {:.1}", row.mbps, off.mbps));
            }
            last = row.region;
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

/// A constant quality takes no regions (`AmfSession`'s module doc, Regions): the importance map
/// gained nothing there, and a session that cannot honour them says so.
#[test]
#[ignore = "gpu: AMD"]
fn a_constant_quality_takes_no_regions() {
    let _watchdog = Watchdog::new("regions in CQP", DEADLINE);
    for codec in codecs() {
        let rig = scene_rig(codec, RateControl::Quality(PROOF_QUALITY));
        assert!(!rig.encoder.takes_regions(), "{codec:?}: CQP took regions");
        let rig = scene_rig(codec, cbr(PROOF_MBPS));
        assert!(rig.encoder.takes_regions(), "{codec:?}: a bitrate took no regions");
    }
}

/// The regions change between two frames of a running session: 1.5 s without, 1 s with a
/// region off the centre, 1 s without again, each change half a second into a GOP. The stream
/// keeps its keyframes on the GOP grid and its header, the region is sharper in the part of its
/// map alone, and its mirror image never is: the map lies on its blocks.
#[test]
#[ignore = "gpu: AMD"]
fn regions_change_between_two_frames_of_the_running_session() {
    let _watchdog = Watchdog::new("region change", PROOF_DEADLINE);
    let second = FPS as usize;
    let regions = SharpRegions::from_slice(&[OFF_CENTRE]);
    for codec in codecs() {
        let mut rig = scene_rig(codec, cbr(PROOF_MBPS));
        let header = rig.encoder.sequence_header().expect("sequence header");
        let bounds = [0, second * 3 / 2, second * 5 / 2, second * 7 / 2];
        let mut packets = Vec::with_capacity(bounds[3]);
        let mut on_packet = keep(&mut packets);
        let lists = [SharpRegions::NONE, regions, SharpRegions::NONE];
        for (step, list) in lists.into_iter().enumerate() {
            rig.encoder.set_regions(list);
            assert_eq!(rig.encoder.config().regions, list);
            for frame in bounds[step]..bounds[step + 1] {
                rig.encode_frame(frame, KeyframeRequest::Auto, &mut on_packet);
            }
        }
        assert_eq!(rig.encoder.sequence_header().expect("sequence header"), header);
        rig.encoder.finish(&mut on_packet).expect("finish");
        drop(on_packet);
        let keyframes = check_stream(codec, &packets, rig.frame_duration);
        assert_eq!(keyframes, [0, second, 2 * second, 3 * second], "{codec:?}: the GOP's only");
        for &frame in &keyframes {
            assert_eq!(in_band_header(codec, &packets[frame].data), header, "{codec:?} {frame}");
        }

        // The last second of each part: the rate control settled on the change.
        let parts: Vec<[usize; 6]> =
            (0..3).map(|step| SAMPLES.map(|n| bounds[step + 1] - second + n)).collect();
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
