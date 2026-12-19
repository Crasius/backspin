//! The thumbnail pass: its level choice (pure), and on the GPU (ignored in the normal run:
//! `cargo test -p bsp-gpu thumbnail -- --ignored --nocapture`) that one colour stays one colour
//! while a small mark or a dark ramp does not, an HDR frame's tone map, the allocation-free
//! steady state and its GPU time.

use std::time::Duration;

use bsp_testkit::{Watchdog, count_allocations};

use bsp_model::units::HdrLevels;

use super::*;
use crate::{AdapterChoice, PoolTexture, ToneState};

#[test]
fn the_thumbnail_is_the_first_level_with_both_sides_within_160_pixels() {
    let level = |w, h| thumbnail_level(FrameSize::new(w, h));
    assert_eq!(level(2560, 1440), (4, FrameSize::new(160, 90)));
    assert_eq!(level(1920, 1080), (4, FrameSize::new(120, 67)), "halves round down");
    assert_eq!(level(3840, 2160), (5, FrameSize::new(120, 67)));
    assert_eq!(level(3440, 1440), (5, FrameSize::new(107, 45)), "the longer side decides");
    assert_eq!(level(1080, 1920), (4, FrameSize::new(67, 120)), "a portrait window");
    assert_eq!(level(160, 90), (0, FrameSize::new(160, 90)), "small enough already");
    assert_eq!(level(4000, 1), (5, FrameSize::new(125, 1)), "a side never goes below 1");
    assert_eq!(level(0, 0), (0, FrameSize::new(1, 1)));
}

fn device() -> GpuDevice {
    GpuDevice::new(AdapterChoice::HighPerformance).expect("a D3D11 device on the GPU")
}

/// A capture texture of tightly packed BGRA8 pixels, each from `bgr`.
fn texture(
    device: &GpuDevice,
    size: FrameSize,
    bgr: impl Fn(u32, u32) -> [u8; 3],
) -> CaptureTexture {
    let mut bgra = Vec::with_capacity(size.width as usize * size.height as usize * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            let [b, g, r] = bgr(x, y);
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
    }
    let texture = CaptureTexture::create(device, size, CaptureFormat::Bgra8).unwrap();
    texture.upload_bgra(device, &bgra);
    texture
}

/// The lowest and highest value of each colour channel (B, G, R) in `view`.
fn channel_range(view: FrameView<'_>) -> ([u8; 3], [u8; 3]) {
    let (mut low, mut high) = ([u8::MAX; 3], [0_u8; 3]);
    let width = view.width as usize * 4;
    for row in view.data.chunks(view.stride) {
        for pixel in row[..width].as_chunks::<4>().0 {
            for c in 0..3 {
                low[c] = low[c].min(pixel[c]);
                high[c] = high[c].max(pixel[c]);
            }
        }
    }
    (low, high)
}

/// Submits `source` and polls until its thumbnail arrives (the watchdog guards the loop).
fn thumbnail_range(
    device: &GpuDevice,
    pass: &mut Thumbnails,
    source: &CaptureTexture,
    tag: i64,
) -> ([u8; 3], [u8; 3]) {
    pass.submit(device, source, Timestamp::from_hns(tag)).unwrap();
    loop {
        if let Some((at, range)) = pass.poll(device, channel_range).unwrap() {
            assert_eq!(at, Timestamp::from_hns(tag));
            return range;
        }
        std::hint::spin_loop();
    }
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn one_colour_stays_one_colour_and_a_small_mark_or_a_dark_ramp_does_not() {
    let _watchdog = Watchdog::new("thumbnail contents", Duration::from_secs(120));
    let device = device();
    let mut pass = Thumbnails::new(&device).unwrap();
    let size = FrameSize::new(2560, 1440);
    let grey = texture(&device, size, |_, _| [37, 41, 43]);
    assert_eq!(thumbnail_range(&device, &mut pass, &grey, 1), ([37, 41, 43], [37, 41, 43]));
    let black = texture(&device, size, |_, _| [0, 0, 0]);
    assert_eq!(thumbnail_range(&device, &mut pass, &black, 2), ([0; 3], [0; 3]));
    // An 8 x 8 white mark on black inside one 16 x 16 block: a quarter of its pixels.
    let mark = texture(&device, size, |x, y| {
        if (1200..1208).contains(&x) && (704..712).contains(&y) { [255; 3] } else { [0; 3] }
    });
    let (low, high) = thumbnail_range(&device, &mut pass, &mark, 3);
    println!("8 x 8 mark on black at {size}: {low:?}..{high:?}");
    assert!(high.iter().all(|&v| v >= 32) && low == [0; 3], "{low:?}..{high:?}");
    // A night scene: values 2 to 40 across the frame.
    let ramp = texture(&device, size, |x, _| {
        let v = u8::try_from(2 + x * 38 / (size.width - 1)).unwrap();
        [v, v, v]
    });
    let (low, high) = thumbnail_range(&device, &mut pass, &ramp, 4);
    println!("ramp 2..40 at {size}: {low:?}..{high:?}");
    assert!(high[0] - low[0] >= 30, "{low:?}..{high:?}");
    // Another size: the chain follows it, the pending results of the old size are counted.
    let small = texture(&device, FrameSize::new(1280, 720), |_, _| [9, 9, 9]);
    assert_eq!(thumbnail_range(&device, &mut pass, &small, 5), ([9; 3], [9; 3]));
    assert_eq!(pass.dropped(), 0, "every result was read before the next submit");
}

/// An HDR frame's thumbnail holds the bytes of its tone map, the clip's SDR picture: a
/// grey below the knee its SDR level, a highlight past the display's peak SDR's white, black
/// black; a BGRA8 frame after it is read as before.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn an_hdr_frame_gives_the_thumbnail_of_its_tone_map() {
    let _watchdog = Watchdog::new("thumbnail hdr", Duration::from_secs(120));
    let device = device();
    let mut pass = Thumbnails::new(&device).unwrap();
    let size = FrameSize::new(2560, 1440);
    let levels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    let white = f32::from(levels.sdr_white_nits) / 80.0;
    let format = CaptureFormat::Rgba16Float(levels);
    let uniform = |scrgb: f32| {
        let texture = CaptureTexture::create(&device, size, format).unwrap();
        let pixels = vec![[scrgb; 3]; (size.width * size.height) as usize];
        texture.upload_scrgb(&device, &pixels);
        texture
    };
    let grey = crate::tone::sdr_from_scrgb([f64::from(0.2 * white); 3], levels, ToneState::SDR)[0];
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
    let grey = (grey * 255.0).round() as u8;
    let (low, high) = thumbnail_range(&device, &mut pass, &uniform(0.2 * white), 1);
    assert_eq!(low, high, "one colour");
    assert!(low.iter().all(|v| v.abs_diff(grey) <= 1), "{low:?} against {grey}");
    assert_eq!(
        thumbnail_range(&device, &mut pass, &uniform(10.0 * white), 2),
        ([255; 3], [255; 3])
    );
    assert_eq!(thumbnail_range(&device, &mut pass, &uniform(0.0), 3), ([0; 3], [0; 3]));
    let sdr = texture(&device, size, |_, _| [37, 41, 43]);
    assert_eq!(thumbnail_range(&device, &mut pass, &sdr, 4), ([37, 41, 43], [37, 41, 43]));
}

/// The brightest of `view`'s alpha bytes (module doc, Brightest channel).
fn brightest(view: FrameView<'_>) -> u8 {
    let width = view.width as usize * 4;
    let rows = view.data.chunks(view.stride).take(view.height as usize);
    rows.flat_map(|row| row[..width].as_chunks::<4>().0.iter().map(|pixel| pixel[3]))
        .max()
        .unwrap_or(0)
}

/// The latch's signal: an HDR frame's alpha bytes are its blocks' brightest channel in
/// hundredths of the SDR white, taken before the tone map, so the same in either state; a BGRA8
/// frame's are 0.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn the_alpha_byte_is_the_blocks_brightest_channel_in_hundredths_of_the_white() {
    let _watchdog = Watchdog::new("thumbnail brightest", Duration::from_secs(120));
    let device = device();
    let mut pass = Thumbnails::new(&device).unwrap();
    let size = FrameSize::new(2560, 1440);
    let levels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    let white = f32::from(levels.sdr_white_nits) / 80.0;
    let format = CaptureFormat::Rgba16Float(levels);
    let mut tag = 0;
    let mut alpha = |pass: &mut Thumbnails, texture: &CaptureTexture| {
        tag += 1;
        pass.submit(&device, texture, Timestamp::from_hns(tag)).unwrap();
        loop {
            if let Some((_, alpha)) = pass.poll(&device, brightest).unwrap() {
                return alpha;
            }
            std::hint::spin_loop();
        }
    };
    let light = |pixels: &[[f32; 3]]| {
        let texture = CaptureTexture::create(&device, size, format).unwrap();
        texture.upload_scrgb(&device, pixels);
        texture
    };
    let uniform = |rgb: [f32; 3]| light(&vec![rgb; (size.width * size.height) as usize]);
    // Rounded up from the shader's fast float math: an exact hundredth may read one more.
    let near = |got: u8, want: u8| got == want || got == want + 1;
    for state in [ToneState::SDR, ToneState::HDR] {
        pass.set_tone(state);
        let half = alpha(&mut pass, &uniform([0.5 * white; 3]));
        assert!(near(half, 50), "{state:?}: {half}");
        // 1.09 times the white (FP16 holds 1.0898): below the engine's 1.10.
        assert_eq!(alpha(&mut pass, &uniform([1.09 * white; 3])), 109, "{state:?}");
        // The brightest channel decides: an orange at twice the white.
        let orange = alpha(&mut pass, &uniform([2.0 * white, white, 0.0]));
        assert!(near(orange, 200), "{state:?}: {orange}");
        assert_eq!(alpha(&mut pass, &uniform([10.0 * white; 3])), 255, "{state:?}");
    }
    // A highlight of 8 x 8 texels in one 16 x 16 block on black: a quarter of the block's mean.
    let mut pixels = vec![[0.0; 3]; (size.width * size.height) as usize];
    for y in 704..712 {
        for x in 1200..1208 {
            pixels[(y * size.width + x) as usize] = [4.0 * white; 3];
        }
    }
    let quarter = alpha(&mut pass, &light(&pixels));
    assert!(near(quarter, 100), "a quarter of four times the white: {quarter}");
    let sdr = texture(&device, size, |_, _| [255; 3]);
    assert_eq!(alpha(&mut pass, &sdr), 0, "BGRA8");
}

/// Regression: a NaN or infinite FP16 texel made its block's linear sum NaN, and the block's
/// mean mapped to black (module `tone`, Broken texels).
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn a_broken_hdr_texel_does_not_black_out_its_block() {
    let _watchdog = Watchdog::new("thumbnail broken texel", Duration::from_secs(120));
    let device = device();
    let mut pass = Thumbnails::new(&device).unwrap();
    let size = FrameSize::new(2560, 1440);
    let levels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    let grey = 0.2 * f32::from(levels.sdr_white_nits) / 80.0;
    let texture =
        CaptureTexture::create(&device, size, CaptureFormat::Rgba16Float(levels)).unwrap();
    let mut pixels = vec![[grey; 3]; (size.width * size.height) as usize];
    // One texel of each kind in three blocks of 16 x 16.
    pixels[0] = [f32::NAN, grey, grey];
    pixels[40] = [f32::INFINITY; 3];
    pixels[80] = [grey, f32::NEG_INFINITY, grey];
    texture.upload_scrgb(&device, &pixels);
    let want = crate::tone::sdr_from_scrgb([f64::from(grey); 3], levels, ToneState::SDR)[0];
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
    let want = (want * 255.0).round() as u8;
    let (low, high) = thumbnail_range(&device, &mut pass, &texture, 1);
    // A block that lost one texel of 256 to black is at most a byte or two darker.
    assert!(low.iter().all(|&v| want.saturating_sub(v) <= 2), "{low:?} against {want}");
    assert!(high.iter().all(|v| v.abs_diff(want) <= 1), "{high:?} against {want}");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn submit_and_poll_allocate_nothing_in_steady_state() {
    let _watchdog = Watchdog::new("thumbnail allocations", Duration::from_secs(120));
    let device = device();
    let mut pass = Thumbnails::new(&device).unwrap();
    let source = texture(&device, FrameSize::new(1920, 1080), |x, y| {
        [u8::try_from(x % 256).unwrap(), u8::try_from(y % 256).unwrap(), 7]
    });
    let mut step = |i: i64| {
        pass.submit(&device, &source, Timestamp::from_hns(i)).unwrap();
        let _read = pass.poll(&device, channel_range).unwrap();
        let _mean = pass.take_mean_gpu_us();
    };
    for i in 0..20 {
        step(i);
    }
    let ((), allocations) = count_allocations(|| {
        for i in 20..2_020 {
            step(i);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter; prints GPU times"]
fn thumbnail_gpu_time_at_1440p_and_2160p() {
    let _watchdog = Watchdog::new("thumbnail timing", Duration::from_secs(120));
    let device = device();
    let levels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    for size in [FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)] {
        let sdr = texture(&device, size, |x, y| [u8::try_from((x ^ y) % 256).unwrap(), 50, 90]);
        // An HDR frame: every texel is tone-mapped, so the light's values do not matter.
        let hdr =
            CaptureTexture::create(&device, size, CaptureFormat::Rgba16Float(levels)).unwrap();
        let light =
            |x: u32, y: u32| [f32::from(u8::try_from((x ^ y) % 256).unwrap()) / 25.0, 1.0, 2.0];
        let pixels: Vec<[f32; 3]> =
            (0..size.height).flat_map(|y| (0..size.width).map(move |x| light(x, y))).collect();
        hdr.upload_scrgb(&device, &pixels);
        let runs = [
            ("BGRA8", &sdr, ToneState::SDR),
            ("FP16 SDR state", &hdr, ToneState::SDR),
            ("FP16 HDR state", &hdr, ToneState::HDR),
        ];
        for (source, frame, state) in runs {
            let mut pass = Thumbnails::new(&device).unwrap();
            pass.set_tone(state);
            for tag in 0..240 {
                thumbnail_range(&device, &mut pass, frame, tag);
            }
            // The last pass's timer is read at the next submit.
            thumbnail_range(&device, &mut pass, frame, 240);
            let mean = pass.take_mean_gpu_us().expect("timer samples");
            println!("thumbnail pass {source} at {size}, 240 passes: {mean} us mean GPU time");
        }
    }
}
