//! The GPU times of the conversion and of the region pass, whose budget is 100 us (rule `detect`,
//! DT-04): `cargo test --release -p bsp-gpu --lib measure_tests -- --ignored --nocapture`.

use bsp_model::detect::{ColourClass, Constraint, RegionSpec};
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;

use crate::gpu_tests::{
    HDR, capture_texture, device, finals_banner, frame, hud_pixel, read_masks, scrgb_of_byte,
    scrgb_texture,
};
use crate::{
    CaptureTexture, Converter, GpuDevice, OutputFormat, OutputPool, RegionStats, ToneState,
};

/// The tone state a timing run sets before each frame, if any.
type ToneAt = fn(u16) -> Option<ToneState>;

#[test]
#[ignore = "measure: the conversion's GPU time; a D3D11 device on the high-performance adapter"]
fn conversion_gpu_time_at_1440p() {
    let device = device();
    let src = FrameSize::new(2560, 1440);
    let bgra = frame(src, hud_pixel(src));
    let sdr = capture_texture(&device, src, &bgra);
    // The same picture's light as an HDR capture, with highlights up to 4x the white.
    let hdr = scrgb_texture(&device, src, HDR, |x, y| {
        let at = (y * src.width + x) as usize * 4;
        let boost = if (x / 64 + y / 64) % 5 == 0 { 4.0 } else { 1.0 };
        [bgra[at + 2], bgra[at + 1], bgra[at]]
            .map(|byte| boost * scrgb_of_byte(byte, HDR.sdr_white_nits))
    });
    // The FP16 source in the tone map's two states, and easing: a new state, so new constants,
    // every frame (module `tone`, Peak and state).
    let easing = |frame: u16| Some(ToneState::between(f32::from(frame) / 600.0));
    let runs: [(&str, &CaptureTexture, ToneAt); 4] = [
        ("BGRA8", &sdr, |_| None),
        ("FP16 SDR state", &hdr, |_| Some(ToneState::SDR)),
        ("FP16 HDR state", &hdr, |_| Some(ToneState::HDR)),
        ("FP16 easing", &hdr, easing),
    ];
    for (source, surface, tone) in runs {
        for format in [OutputFormat::Nv12, OutputFormat::Ayuv] {
            let mut converter = Converter::new(&device, format).unwrap();
            for dst in [FrameSize::new(2560, 1440), FrameSize::new(1920, 1080)] {
                let outputs = OutputPool::new(&device, dst, format, 1).unwrap();
                let output = outputs.acquire().unwrap();
                for frame in 0..=600 {
                    // The last frame reads the timers of all before it.
                    if frame == 600 {
                        device.finish();
                    }
                    if let Some(state) = tone(frame) {
                        converter.set_tone(state);
                    }
                    converter.convert(&device, surface, output.texture()).unwrap();
                    device.flush();
                }
                let mean = converter.take_mean_gpu_us().expect("timer samples");
                println!("conversion {source} {src} -> {dst} {format:?}: {mean} us mean GPU time");
            }
        }
    }
}

/// The colour classes of the shipped THE FINALS profile (`crates/game-the-finals/hud/en`): their
/// constraint counts set the shader's work per cell. bsp-gpu cannot load the profile (rule
/// `rust`, Workspace); the engine's `detector_gpu_cost` test runs the profile itself.
fn finals_classes() -> [ColourClass; 3] {
    let rule = |weights, threshold| Constraint { weights, threshold };
    [
        ColourClass {
            name: "text".to_owned(),
            contrast: None,
            constraints: vec![rule([0, 0, 0, 0, 1], 200), rule([0, 0, 0, -1, 1], -35)],
        },
        ColourClass {
            name: "enemy".to_owned(),
            contrast: None,
            constraints: vec![
                rule([1, -1, 0, 0, 0], 140),
                rule([0, 0, 1, 0, 0], 40),
                rule([0, 0, -1, 0, 0], -120),
                rule([0, -1, 0, 0, 0], -80),
            ],
        },
        ColourClass {
            name: "team".to_owned(),
            contrast: None,
            constraints: vec![
                rule([0, 0, 1, 0, 0], 150),
                rule([-1, 0, 1, 0, 0], 100),
                rule([0, 1, 0, 0, 0], 110),
                rule([-1, 0, 0, 0, 0], -80),
            ],
        },
    ]
}

/// Ticks per measurement (DT-04's budget holds for the mean of at least 200).
const TICKS: i64 = 240;

/// The mean GPU time of [`TICKS`] passes over `source`, each read before the next.
fn mean_gpu_us(device: &GpuDevice, source: &CaptureTexture, region: RegionSpec) -> u32 {
    let mut stats = RegionStats::new(device, &[region], &finals_classes()).unwrap();
    let mut masks = stats.masks();
    for i in 0..TICKS {
        stats.submit(device, source, Timestamp::from_hns(i)).unwrap();
        read_masks(device, &mut stats, &mut masks);
    }
    // The last pass's timer is read at the next submit.
    stats.submit(device, source, Timestamp::from_hns(TICKS)).unwrap();
    read_masks(device, &mut stats, &mut masks);
    stats.take_mean_gpu_us().expect("timer samples")
}

#[test]
#[ignore = "measure: the region pass's GPU time; a D3D11 device on the high-performance adapter"]
fn region_pass_gpu_time_with_the_finals_banner_at_1440p_and_2160p() {
    let device = device();
    for size in [FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)] {
        let bgra = frame(size, hud_pixel(size));
        let sdr = capture_texture(&device, size, &bgra);
        // The same picture's light as an HDR capture: every texel read is tone-mapped.
        let hdr = scrgb_texture(&device, size, HDR, |x, y| {
            let at = (y * size.width + x) as usize * 4;
            [bgra[at + 2], bgra[at + 1], bgra[at]]
                .map(|byte| scrgb_of_byte(byte, HDR.sdr_white_nits))
        });
        for (source, surface) in [("BGRA8", &sdr), ("FP16", &hdr)] {
            // 127 rows: the most the pass held before (65,024 cells); 158: the shipped grid.
            for grid_h in [127, 158] {
                let mean = mean_gpu_us(&device, surface, finals_banner(grid_h));
                println!(
                    "region pass {source} at {size}, banner 512x{grid_h}, 3 classes, \
                     {TICKS} ticks: {mean} us mean GPU time"
                );
            }
        }
    }
}
