//! The detector's frame step on the GPU (`super`): bsp-detect's synthetic crops, drawn into a
//! BGRA8 capture texture at the profile's banner region, through the real region pass and the
//! detector. They need a D3D11 device, so the default test run skips them; run them when no game
//! runs: `cargo test -p bsp-engine -- --ignored detector_gpu --nocapture`.

use bsp_gpu::CapturePool;
use bsp_model::detect::{FrameView, PixelLayout, reduce};
use bsp_model::event::EventSource;
use bsp_model::units::{CaptureFormat, FrameSize};

use super::*;
use crate::platform::surface::{await_gpu, bgra_surface};

/// The profile's resolution, where the banner region's cells are about 2 x 2 pixels.
const FRAME: FrameSize = FrameSize::new(2560, 1440);

/// A dark noise pixel of no class, like the background of `Crop::noise`.
fn dark(state: &mut u32) -> [u8; 3] {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    let base = u8::try_from(*state % 100).unwrap() + 20;
    let tint = u8::try_from((*state >> 8) % 20).unwrap();
    [base + tint, base, base + tint / 2]
}

/// `crop`'s cells painted into a BGRA8 frame of `size` at the profile's banner region (rules 1
/// and 2 of `bsp_model::detect`): a cell in the colour of its colour class, a cell of none and
/// the rest of the frame in dark noise. Each cell's mean then has exactly the crop's colour
/// classes; a class with a contrast follows from the painted cells around a cell.
fn banner_frame(profile: &Profile, crop: &ClassMasks, size: FrameSize) -> Vec<u8> {
    let width = usize::try_from(size.width).unwrap();
    let mut state = 0x9e37_79b9_u32;
    let pixels = width * usize::try_from(size.height).unwrap();
    let mut rgb: Vec<[u8; 3]> = (0..pixels).map(|_| dark(&mut state)).collect();
    let region = profile.banner().unwrap().region;
    let (x0, y0, x1, y1) = region.pixel_box(size.width, size.height);
    // The cell `i` of `n` over `len` pixels from `start`, at least one pixel wide.
    let cell = |i: u16, n: u16, start: u32, len: u32| {
        let from = start + u32::from(i) * len / u32::from(n);
        let to = (start + (u32::from(i) + 1) * len / u32::from(n)).max(from + 1);
        usize::try_from(from).unwrap()..usize::try_from(to).unwrap()
    };
    for cy in 0..region.grid_h {
        let rows = cell(cy, region.grid_h, y0, y1 - y0);
        for cx in 0..region.grid_w {
            let coloured = |&c: &u8| {
                profile.classes()[usize::from(c)].contrast.is_none() && crop.get(c, cx, cy)
            };
            let Some(class) = (0..crop.classes()).find(coloured) else { continue };
            let colour = colour_of(profile, class);
            let columns = cell(cx, region.grid_w, x0, x1 - x0);
            for y in rows.clone() {
                rgb[y * width + columns.start..y * width + columns.end].fill(colour);
            }
        }
    }
    rgb.into_iter().flat_map(|[r, g, b]| [b, g, r, 255]).collect()
}

/// What the CPU reference reads in the frame `bgra`: the masks of every region of the profile.
fn reference(profile: &Profile, bgra: &[u8], size: FrameSize) -> Vec<ClassMasks> {
    let classes = u8::try_from(profile.classes().len()).unwrap();
    let frame = FrameView {
        width: size.width,
        height: size.height,
        stride: usize::try_from(size.width).unwrap() * 4,
        layout: PixelLayout::Bgra8,
        data: bgra,
    };
    let reduced = |region: &bsp_model::detect::RegionSpec| {
        let mut out = ClassMasks::new(region.grid_w, region.grid_h, classes);
        reduce(frame, region, profile.classes(), &mut out);
        out
    };
    profile.regions().iter().map(reduced).collect()
}

/// Whether `masks` holds `crop`'s cells of every colour class in the banner region.
fn holds_the_colours_of(profile: &Profile, masks: &[ClassMasks], crop: &ClassMasks) -> bool {
    let coloured = |&c: &u8| profile.classes()[usize::from(c)].contrast.is_none();
    (0..crop.classes())
        .filter(coloured)
        .all(|c| (0..crop.grid_h()).all(|y| masks[0].row(c, y) == crop.row(c, y)))
}

fn gpu() -> Arc<GpuDevice> {
    Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).expect("a D3D11 device on the GPU"))
}

/// A capture lease holding `bgra`, copied in as the WGC callback copies a frame.
fn capture(device: &GpuDevice, pool: &CapturePool, bgra: &[u8]) -> bsp_gpu::Lease<CaptureTexture> {
    let surface = bgra_surface(device, FRAME, bgra);
    let lease = pool.acquire().expect("a free capture texture");
    lease.texture().copy_from_surface(device, &surface).unwrap();
    lease
}

/// `passes` passes of `bgra`, one per slot, through the engine's detector on the GPU, each read
/// before the next: the events and the masks of the last pass.
fn on_gpu(bgra: &[u8], passes: i64) -> (Vec<Event>, Vec<ClassMasks>) {
    let device = gpu();
    let pool = CapturePool::new(&device, FRAME, CaptureFormat::Bgra8, 1).unwrap();
    let lease = capture(&device, &pool, bgra);
    let (wiring, links) = wiring(CONTROL_MESSAGES, manual_clock());
    let mut detector =
        setup(&finals(), finals_hud(), |profile| GpuRegions::open(&device, profile), wiring)
            .unwrap();
    for k in 0..passes {
        assert!(detector.submit_due(lease.texture(), pass_at(k)));
        await_gpu(&device);
        assert!(detector.poll(), "the pass finished on the GPU");
    }
    (detected(&links.events), detector.masks)
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn detector_gpu_fires_on_a_synthetic_banner_in_a_capture_texture() {
    let profile = finals_profile();
    let crop = crops(&profile).swap_remove(ELIMINATED);
    let bgra = banner_frame(&profile, &crop, FRAME);
    let (events, masks) = on_gpu(&bgra, 10);
    assert_eq!(masks, reference(&profile, &bgra, FRAME), "the pass reads what the CPU reads");
    assert!(holds_the_colours_of(&profile, &masks, &crop), "and the cells that were painted");
    let action = &profile.banner().unwrap().actions[ELIMINATED];
    let seen: Vec<_> = events.iter().map(|e| (e.kind, e.source, e.time)).collect();
    assert_eq!(
        seen,
        [(action.event, EventSource::Detector, pass_at(0))],
        "fires once, stamped with the first frame"
    );
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn detector_gpu_stays_quiet_on_a_noise_frame() {
    let profile = finals_profile();
    let crop = crops(&profile).swap_remove(NOISE);
    let bgra = banner_frame(&profile, &crop, FRAME);
    let (events, masks) = on_gpu(&bgra, 20);
    assert_eq!(masks, reference(&profile, &bgra, FRAME));
    assert!(holds_the_colours_of(&profile, &masks, &crop));
    assert!(events.is_empty(), "{events:?}");
}

/// What the region pass and the tick cost.
#[path = "detect_measure.rs"]
mod measure;
