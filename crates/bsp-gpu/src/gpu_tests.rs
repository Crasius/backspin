//! The crate's GPU tests: the conversion against a CPU BT.709 reference, an HDR capture's
//! conversion against the CPU tone map (module `tone`), the region pass against
//! `bsp_model::detect::reduce` on SDR and HDR captures, the allocation-free steady state. Each
//! needs a
//! D3D11 device on the high-performance adapter, so each is ignored in the normal run:
//! `cargo test -p bsp-gpu -- --ignored`.

use std::sync::Arc;

use bsp_model::detect::{
    ClassMasks, ColourClass, Constraint, Contrast, FrameView, PixelLayout, RegionSpec, reduce,
};
use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize, HdrLevels};
use bsp_testkit::count_allocations;

use crate::platform::fence::{Fence, PATIENCE};
use crate::{
    Adapter, AdapterChoice, CaptureTexture, Converter, GpuDevice, Lease, MAX_REGIONS, OutputFormat,
    OutputPool, OutputTexture, Reads, RegionStats, ToneState,
};

pub(super) fn device() -> GpuDevice {
    GpuDevice::new(AdapterChoice::HighPerformance).expect("a D3D11 device on the GPU")
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn the_app_has_one_device_on_a_card_for_as_long_as_anybody_uses_it() {
    let luid = Adapter::find(AdapterChoice::HighPerformance).unwrap().info().luid;
    let window = GpuDevice::shared(luid).unwrap();
    let player = std::thread::spawn(move || GpuDevice::shared(luid).unwrap()).join().unwrap();
    assert!(Arc::ptr_eq(&window, &player), "a second device on the card");
    let gone = Arc::downgrade(&window);
    drop((window, player));
    assert!(gone.upgrade().is_none(), "a device nobody uses stayed");
    assert_eq!(GpuDevice::shared(luid).unwrap().luid(), luid);
}

/// What a test holds in [`Reads`], each with a pass over a texture of its own size.
struct Reading {
    device: Arc<GpuDevice>,
    converter: Converter,
    source: CaptureTexture,
    target: Lease<OutputTexture>,
    reads: Reads<Arc<()>>,
}

impl Reading {
    /// With `most` queries.
    fn new(most: usize) -> Self {
        let device = Arc::new(device());
        let size = FrameSize::new(640, 360);
        let pool = OutputPool::new(&device, size, OutputFormat::Nv12, 1).unwrap();
        Self {
            converter: Converter::new(&device, OutputFormat::Nv12).unwrap(),
            source: capture_texture(&device, size, &frame(size, pattern)),
            target: pool.acquire().unwrap(),
            reads: Reads::new(Arc::clone(&device), most).unwrap(),
            device,
        }
    }

    /// Queues a pass that reads `thing`.
    fn read(&mut self, thing: &Arc<()>) {
        let target = self.target.texture();
        self.converter.convert(&self.device, &self.source, target).unwrap();
        self.reads.hold(Arc::clone(thing));
    }

    /// Looks after each time the card is past everything until `left` things are out: the answer to
    /// a query comes a moment after the fence.
    fn settle(&mut self, left: usize) {
        while self.reads.len() > left {
            Fence::new(&self.device).unwrap().catch_up(&self.device, PATIENCE).unwrap();
            self.reads.give_back();
        }
    }
}

/// Regression: a captured surface went back to Windows when the pass over it was queued, before the
/// card had read it; and one beyond the number of queries stayed until another came.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn a_thing_the_card_reads_is_kept_until_the_card_is_past_the_pass() {
    let mut reading = Reading::new(2);
    let things = [(); 4].map(|()| Arc::new(()));
    let out = || things.each_ref().map(|thing| Arc::strong_count(thing) == 2);
    // Nothing is sent to the card before a flush, so it has read none of them.
    for thing in &things {
        reading.read(thing);
    }
    reading.reads.give_back();
    assert_eq!(out(), [true; 4]);
    reading.settle(2);
    assert_eq!(out(), [false, false, true, true], "the oldest first");
    // Nothing else is queued: the first query that is free is theirs by itself.
    reading.settle(0);
    reading.read(&things[0]);
    reading.reads.finish().unwrap();
    assert!(reading.reads.is_empty() && !out()[0], "the end waits for the card");
}

/// Regression: a mark that nothing sent to the card never came back, and one that was sent was not
/// answered before other work came. With no encoder that took a picture, the last surfaces of a
/// capture stayed out and its pool waited for them.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn with_nothing_else_to_send_the_card_gets_the_work_and_is_asked_itself() {
    let mut reading = Reading::new(2);
    let mut fence = Fence::new(&reading.device).unwrap();
    for thing in [Arc::new(()), Arc::new(())] {
        reading.read(&thing);
        let queued = fence.queue_mark().unwrap();
        reading.reads.ask();
        fence.wait(queued, PATIENCE).expect("the card got the work");
        reading.reads.ask();
        assert!(reading.reads.is_empty() && Arc::strong_count(&thing) == 1);
    }
}

/// A frame of tightly packed BGRA8 bytes, each pixel from `rgb`.
pub(super) fn frame(size: FrameSize, rgb: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut bgra = Vec::with_capacity(size.width as usize * size.height as usize * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            let [r, g, b] = rgb(x, y);
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
    }
    bgra
}

/// Ramps, a wrap and a checkerboard: every channel and the chroma vary across the frame.
fn pattern(x: u32, y: u32) -> [u8; 3] {
    let checker = if (x / 8 + y / 8).is_multiple_of(2) { 40 } else { 220 };
    [byte(x % 256), byte((y * 3) % 256), checker]
}

fn byte(v: u32) -> u8 {
    u8::try_from(v).unwrap()
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a byte")]
fn code(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

pub(super) fn capture_texture(device: &GpuDevice, size: FrameSize, bgra: &[u8]) -> CaptureTexture {
    let texture = CaptureTexture::create(device, size, CaptureFormat::Bgra8).unwrap();
    texture.upload_bgra(device, bgra);
    texture
}

/// The CPU reference: each output pixel the mean of its `factor`^2 source block, BT.709 limited
/// range, chroma from the mean of each 2x2 output block, rounded to the nearest code.
fn bt709_reference(dst: FrameSize, factor: u32) -> (Vec<u8>, Vec<u8>) {
    let pixel = |x: u32, y: u32| -> [f64; 3] {
        let mut sum = [0.0; 3];
        for dy in 0..factor {
            for dx in 0..factor {
                let rgb = pattern(x * factor + dx, y * factor + dy);
                for (acc, v) in sum.iter_mut().zip(rgb) {
                    *acc += f64::from(v) / 255.0;
                }
            }
        }
        sum.map(|s| s / f64::from(factor * factor))
    };
    let luma = |[r, g, b]: [f64; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mut luma_plane = Vec::new();
    for y in 0..dst.height {
        for x in 0..dst.width {
            luma_plane.push(code(16.0 + 219.0 * luma(pixel(x, y))));
        }
    }
    let mut chroma_plane = Vec::new();
    for cy in 0..dst.height / 2 {
        for cx in 0..dst.width / 2 {
            let mut mean = [0.0; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                for (acc, v) in mean.iter_mut().zip(pixel(cx * 2 + dx, cy * 2 + dy)) {
                    *acc += v / 4.0;
                }
            }
            let y = luma(mean);
            chroma_plane.push(code(128.0 + 224.0 * (mean[2] - y) / 1.8556));
            chroma_plane.push(code(128.0 + 224.0 * (mean[0] - y) / 1.5748));
        }
    }
    (luma_plane, chroma_plane)
}

fn max_difference(name: &str, got: &[u8], want: &[u8]) -> u8 {
    assert_eq!(got.len(), want.len(), "{name} plane size");
    got.iter().zip(want).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn conversion_matches_the_cpu_bt709_reference_within_one_code_value() {
    let device = device();
    let mut converter = Converter::new(&device, OutputFormat::Nv12).unwrap();
    let cases = [
        (FrameSize::new(640, 360), FrameSize::new(640, 360), 1),
        (FrameSize::new(641, 361), FrameSize::new(640, 360), 1),
        (FrameSize::new(1280, 720), FrameSize::new(640, 360), 2),
    ];
    for (src, dst, factor) in cases {
        // A surface larger than the picture in it, as after a window became smaller.
        let surface_size = FrameSize::new(src.width + 16, src.height + 8);
        let surface = capture_texture(&device, surface_size, &frame(surface_size, pattern));
        let format = CaptureFormat::Bgra8;
        let capture = CaptureTexture::of_surface(&device, surface.texture(), src, format).unwrap();
        let outputs = OutputPool::new(&device, dst, OutputFormat::Nv12, 1).unwrap();
        let output = outputs.acquire().unwrap();
        converter.convert(&device, &capture, output.texture()).unwrap();
        let (luma, chroma) = output.texture().read_planes(&device);
        let (want_luma, want_chroma) = bt709_reference(dst, factor);
        let luma_diff = max_difference("luma", &luma, &want_luma);
        let chroma_diff = max_difference("chroma", &chroma, &want_chroma);
        println!("{src} -> {dst}: max luma diff {luma_diff}, max chroma diff {chroma_diff}");
        assert!(luma_diff <= 1 && chroma_diff <= 1, "{src} -> {dst}");
    }
}

/// A window that became smaller leaves the frames in flight on larger surfaces, and what lies past
/// the picture there is an older one. At 3:2 the taps of the last pixels reach past the picture.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn what_lies_past_the_picture_is_never_mixed_into_its_edge() {
    let device = device();
    let (src, dst) = (FrameSize::new(960, 540), FrameSize::new(640, 360));
    let larger = FrameSize::new(src.width + 16, src.height + 8);
    let alone = capture_texture(&device, src, &frame(src, pattern));
    let past = |x, y| if x < src.width && y < src.height { pattern(x, y) } else { [255; 3] };
    let surface = capture_texture(&device, larger, &frame(larger, past));
    let format = CaptureFormat::Bgra8;
    let cut = CaptureTexture::of_surface(&device, surface.texture(), src, format).unwrap();
    let mut converter = Converter::new(&device, OutputFormat::Nv12).unwrap();
    let outputs = OutputPool::new(&device, dst, OutputFormat::Nv12, 1).unwrap();
    let mut planes = |source| {
        let output = outputs.acquire().unwrap();
        converter.convert(&device, source, output.texture()).unwrap();
        output.texture().read_planes(&device)
    };
    let (want, got) = (planes(&alone), planes(&cut));
    assert!(want == got, "the picture's edge shows what lies past it");
}

/// Regression: a window that changed its shape in a session was drawn over the whole output. It lies
/// in the middle in its own shape, and around it the output is black.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn a_picture_of_another_shape_lies_between_black_bars() {
    let device = device();
    let dst = FrameSize::new(640, 360);
    // Bars above and below with every pixel 1:1, and at the sides at half the size.
    let cases = [
        (FrameSize::new(640, 200), 1, FrameSize::new(640, 200), (0, 80)),
        (FrameSize::new(400, 720), 2, FrameSize::new(200, 360), (220, 0)),
    ];
    for (src, factor, picture, (left, top)) in cases {
        let capture = capture_texture(&device, src, &frame(src, pattern));
        let mut planes = [OutputFormat::Nv12, OutputFormat::Ayuv].map(|format| {
            let outputs = OutputPool::new(&device, dst, format, 1).unwrap();
            let output = outputs.acquire().unwrap();
            let mut converter = Converter::new(&device, format).unwrap();
            converter.convert(&device, &capture, output.texture()).unwrap();
            output.texture().read_planes(&device)
        });
        // Each plane with its bytes a sample, the output pixels a sample covers, its black and what
        // the picture is there.
        let (luma, chroma) = bt709_reference(picture, factor);
        let packed = bt709_packed_reference(picture, factor);
        let [(got_luma, got_chroma), (got_packed, _)] = &mut planes;
        for (name, got, want, black, side) in [
            ("luma", got_luma, luma, &[16][..], 1),
            ("chroma", got_chroma, chroma, &[128, 128], 2),
            ("packed", got_packed, packed, &[128, 128, 16, 255], 1),
        ] {
            let bytes = black.len();
            let row = (dst.width / side) as usize * bytes;
            let (width, height) = (picture.width / side, picture.height / side);
            let (left, top) = ((left / side) as usize * bytes, (top / side) as usize);
            let mut shown = Vec::new();
            for line in 0..height as usize {
                let from = (top + line) * row + left;
                let part = &mut got[from..from + width as usize * bytes];
                shown.extend_from_slice(part);
                part.chunks_exact_mut(bytes).for_each(|sample| sample.copy_from_slice(black));
            }
            let diff = max_difference(name, &shown, &want);
            assert!(diff <= 1, "{src}: {name} of the picture, {diff}");
            let is_black = got.chunks_exact(bytes).all(|sample| sample == black);
            assert!(is_black, "{src}: {name} around it");
        }
    }
}

/// The CPU reference of the 4:4:4 pass: each output pixel the mean of its `factor`^2 source
/// block, BT.709 limited range, as the AYUV bytes Cr, Cb, luma, alpha.
fn bt709_packed_reference(dst: FrameSize, factor: u32) -> Vec<u8> {
    let pixel = |x: u32, y: u32| -> [f64; 3] {
        let mut mean = [0.0; 3];
        for (dx, dy) in (0..factor).flat_map(|dy| (0..factor).map(move |dx| (dx, dy))) {
            let rgb = pattern(x * factor + dx, y * factor + dy);
            for (acc, v) in mean.iter_mut().zip(rgb) {
                *acc += f64::from(v) / 255.0 / f64::from(factor * factor);
            }
        }
        mean
    };
    let mut packed = Vec::new();
    for (x, y) in (0..dst.height).flat_map(|y| (0..dst.width).map(move |x| (x, y))) {
        let [r, g, b] = pixel(x, y);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        packed.extend_from_slice(&[
            code(128.0 + 224.0 * (r - luma) / 1.5748),
            code(128.0 + 224.0 * (b - luma) / 1.8556),
            code(16.0 + 219.0 * luma),
            255,
        ]);
    }
    packed
}

/// The 4:4:4 pass writes each output pixel's own luma and chroma, the colour math of
/// the 4:2:0 pass, into the AYUV texture's bytes Cr, Cb, luma, alpha.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn full_chroma_conversion_matches_the_cpu_bt709_reference_within_one_code_value() {
    let device = device();
    device.writes_full_chroma().expect("this GPU writes AYUV");
    let mut converter = Converter::new(&device, OutputFormat::Ayuv).unwrap();
    let cases = [
        (FrameSize::new(640, 360), FrameSize::new(640, 360), 1),
        (FrameSize::new(1280, 720), FrameSize::new(640, 360), 2),
    ];
    for (src, dst, factor) in cases {
        let capture = capture_texture(&device, src, &frame(src, pattern));
        let outputs = OutputPool::new(&device, dst, OutputFormat::Ayuv, 1).unwrap();
        let output = outputs.acquire().unwrap();
        converter.convert(&device, &capture, output.texture()).unwrap();
        let (packed, rest) = output.texture().read_planes(&device);
        assert_eq!(rest, Vec::<u8>::new(), "AYUV is one plane");
        let want = bt709_packed_reference(dst, factor);
        let diff = max_difference("packed", &packed, &want);
        println!("4:4:4 {src} -> {dst}: max diff {diff}");
        assert!(diff <= 1, "{src} -> {dst}");
    }
    // A converter writes only the format it was made for.
    let nv12 = OutputPool::new(&device, FrameSize::new(640, 360), OutputFormat::Nv12, 1).unwrap();
    let capture = capture_texture(&device, cases[0].0, &frame(cases[0].0, pattern));
    let refused = converter.convert(&device, &capture, nv12.acquire().unwrap().texture());
    assert!(refused.is_err());
}

/// A 200-nit SDR white on a 1000-nit display.
pub(super) const HDR: HdrLevels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };

/// An FP16 capture texture of `size` with `levels`, each pixel's scRGB value from `rgb`.
pub(super) fn scrgb_texture(
    device: &GpuDevice,
    size: FrameSize,
    levels: HdrLevels,
    rgb: impl Fn(u32, u32) -> [f32; 3],
) -> CaptureTexture {
    let pixels: Vec<[f32; 3]> = (0..size.height)
        .flat_map(|y| (0..size.width).map(move |x| (x, y)))
        .map(|(x, y)| rgb(x, y))
        .collect();
    let texture = CaptureTexture::create(device, size, CaptureFormat::Rgba16Float(levels)).unwrap();
    texture.upload_scrgb(device, &pixels);
    texture
}

/// The scRGB value whose tone map is the BGRA8 byte `byte` on a display whose white is `white`
/// nits and whose peak is that white (no roll-off): the byte's linear light scaled to the white.
#[expect(clippy::cast_possible_truncation, reason = "f32 for the texture")]
pub(super) fn scrgb_of_byte(byte: u8, white: u16) -> f32 {
    let encoded = f64::from(byte) / 255.0;
    let linear =
        if encoded <= 0.04045 { encoded / 12.92 } else { ((encoded + 0.055) / 1.055).powf(2.4) };
    (linear * f64::from(white) / 80.0) as f32
}

/// An HDR capture's light in multiples of the SDR white, each in an 8 x 8 block, through
/// the 4:2:0 and the 4:4:4 conversion in the HDR state against the CPU tone map within one code
/// value; black stays
/// black, a tone below the knee keeps its SDR code, highlights rise to the peak, which is SDR's
/// white, and stop there; a wide-gamut green and an orange highlight keep their hue.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn an_hdr_capture_converts_to_the_tone_mapped_sdr_codes() {
    let device = device();
    let white = f32::from(HDR.sdr_white_nits) / 80.0;
    // (case, scRGB)
    let cases: [(&str, [f32; 3]); 8] = [
        ("black", [0.0; 3]),
        ("0.2 white", [0.2 * white; 3]),
        ("white", [white; 3]),
        ("2x white", [2.0 * white; 3]),
        ("4x white", [4.0 * white; 3]),
        ("10x white", [10.0 * white; 3]),
        ("wide-gamut green", [-0.3 * white, 0.6 * white, -0.05 * white]),
        ("2x white orange", [2.0 * white, 1.0 * white, 0.0]),
    ];
    let size = FrameSize::new(8 * 8, 8);
    let texture =
        scrgb_texture(&device, size, HDR, |x, _| cases[usize::try_from(x / 8).unwrap()].1);
    // The CPU tone map's (luma, cb, cr) codes of each case.
    let want: Vec<[u8; 3]> = cases
        .iter()
        .map(|(_, rgb)| {
            let [r, g, b] = crate::tone::sdr_from_scrgb(rgb.map(f64::from), HDR, ToneState::HDR);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
                .map(code)
        })
        .collect();
    for format in [OutputFormat::Nv12, OutputFormat::Ayuv] {
        let mut converter = Converter::new(&device, format).unwrap();
        converter.set_tone(ToneState::HDR);
        let outputs = OutputPool::new(&device, size, format, 1).unwrap();
        let output = outputs.acquire().unwrap();
        converter.convert(&device, &texture, output.texture()).unwrap();
        let (first, second) = output.texture().read_planes(&device);
        // Each block's codes at its pixel (4, 4), chroma of its 2 x 2 block there.
        let got: Vec<[u8; 3]> = (0..cases.len())
            .map(|block| {
                let x = block * 8 + 4;
                match format {
                    OutputFormat::Nv12 => {
                        let row = size.width as usize;
                        let pair = 2 * row + x;
                        [first[4 * row + x], second[pair], second[pair + 1]]
                    }
                    OutputFormat::Ayuv => {
                        let at = (4 * size.width as usize + x) * 4;
                        [first[at + 2], first[at + 1], first[at]]
                    }
                }
            })
            .collect();
        for ((name, _), (got, want)) in cases.iter().zip(got.iter().zip(&want)) {
            println!("{format:?} {name}: {got:?}, CPU {want:?}");
            let close = got.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 1);
            assert!(close, "{format:?} {name}: {got:?} against {want:?}");
        }
        assert_eq!(got[0], [16, 128, 128], "{format:?}: black");
        let luma: Vec<u8> = got[1..6].iter().map(|codes| codes[0]).collect();
        assert!(luma.windows(2).all(|pair| pair[0] < pair[1] || pair[1] == 235), "{luma:?}");
        // 4x the white lies just below the peak and may round to 235 already.
        assert!(luma[..3].iter().all(|&y| y < 235) && luma[4] == 235, "{format:?}: {luma:?}");
        let [_, cb, cr] = got[6];
        assert!(cb < 128 && cr < 128, "{format:?}: green stays green: {:?}", got[6]);
        let [_, cb, cr] = got[7];
        assert!(cb < 128 && cr > 128, "{format:?}: orange stays orange: {:?}", got[7]);
    }
}

/// The latch: while the engine has seen no HDR content (the SDR state, the converter's
/// first), an FP16 capture of an SDR picture, its light at the display's SDR white, converts to the
/// codes of the BGRA8 capture of the same picture within one code value, as Windows' own BGRA8
/// capture would give; in the HDR state the same frame's white is rolled off.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn an_sdr_picture_in_an_hdr_capture_converts_as_its_bgra8_capture_until_the_latch() {
    let device = device();
    let size = FrameSize::new(640, 360);
    let sdr = capture_texture(&device, size, &frame(size, pattern));
    let pixel = |x: u32, y: u32| pattern(x, y).map(|byte| scrgb_of_byte(byte, HDR.sdr_white_nits));
    let hdr = scrgb_texture(&device, size, HDR, pixel);
    // A white frame: the codes the states differ on most.
    let white = f32::from(HDR.sdr_white_nits) / 80.0;
    let white = scrgb_texture(&device, size, HDR, |_, _| [white; 3]);
    for format in [OutputFormat::Nv12, OutputFormat::Ayuv] {
        let mut converter = Converter::new(&device, format).unwrap();
        let outputs = OutputPool::new(&device, size, format, 1).unwrap();
        let output = outputs.acquire().unwrap();
        let planes = |source: &CaptureTexture, converter: &mut Converter| {
            converter.convert(&device, source, output.texture()).unwrap();
            let (first, second) = output.texture().read_planes(&device);
            [first, second].concat()
        };
        let want = planes(&sdr, &mut converter);
        let got = planes(&hdr, &mut converter);
        let diff = max_difference("planes", &got, &want);
        println!("{format:?}: FP16 SDR picture against BGRA8, max diff {diff}");
        assert!(diff <= 1, "{format:?}: {diff}");
        let luma_at = |planes: &[u8]| match format {
            OutputFormat::Nv12 => planes[0],
            OutputFormat::Ayuv => planes[2],
        };
        let unlatched = luma_at(&planes(&white, &mut converter));
        assert_eq!(unlatched, 235, "{format:?}: the SDR state's white");
        converter.set_tone(ToneState::HDR);
        let rolled = luma_at(&planes(&white, &mut converter));
        assert!(rolled.abs_diff(212) <= 1, "{format:?}: the HDR state's white {rolled}");
    }
}

/// Regression: a NaN or infinite FP16 texel made the mean of every scaling footprint it fell in
/// NaN, and those output pixels black (module `tone`, Broken texels). A broken texel's tap now
/// counts as black: its pixels darken by at most that tap's share, never to black.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn a_broken_hdr_texel_does_not_black_out_its_output_pixels() {
    let device = device();
    let grey = 0.2 * f32::from(HDR.sdr_white_nits) / 80.0;
    let (source, out) = (FrameSize::new(64, 64), FrameSize::new(16, 16));
    let texture = scrgb_texture(&device, source, HDR, |x, y| match (x, y) {
        (5, 5) => [f32::NAN, grey, grey],
        (40, 40) => [f32::INFINITY; 3],
        (21, 50) => [grey, f32::NEG_INFINITY, grey],
        _ => [grey; 3],
    });
    let [r, g, b] = crate::tone::sdr_from_scrgb([f64::from(grey); 3], HDR, ToneState::SDR);
    let want = code(16.0 + 219.0 * (0.2126 * r + 0.7152 * g + 0.0722 * b));
    for format in [OutputFormat::Nv12, OutputFormat::Ayuv] {
        let mut converter = Converter::new(&device, format).unwrap();
        let outputs = OutputPool::new(&device, out, format, 1).unwrap();
        let output = outputs.acquire().unwrap();
        converter.convert(&device, &texture, output.texture()).unwrap();
        let (first, _) = output.texture().read_planes(&device);
        let luma: Vec<u8> = match format {
            OutputFormat::Nv12 => first[..(out.width * out.height) as usize].to_vec(),
            OutputFormat::Ayuv => first.chunks(4).map(|pixel| pixel[2]).collect(),
        };
        let darkest = luma.iter().copied().min().unwrap();
        println!("{format:?}: darkest luma {darkest}, grey {want}");
        assert!(darkest >= 16 + (want - 16) / 2, "{format:?}: {darkest} against {want}");
        assert!(luma.iter().all(|&y| y <= want + 1), "{format:?}: {luma:?}");
    }
}

/// The region pass reads an HDR capture as the SDR bytes of its tone map. On a display
/// whose peak is its white the map below the white is the identity, so an FP16 frame made of a
/// BGRA8 frame's light gives that frame's masks bit for bit.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn region_pass_reads_an_hdr_capture_as_its_sdr_bytes() {
    let device = device();
    let classes = [crimson(), white(), near_threshold(), always()];
    let regions = regions();
    let mut stats = RegionStats::new(&device, &regions, &classes).unwrap();
    let mut masks = stats.masks();
    let size = FrameSize::new(2560, 1440);
    let bgra = frame(size, hud_pixel(size));
    let flat = HdrLevels { sdr_white_nits: 240, peak_nits: 240 };
    let pixel = |x: u32, y: u32| {
        let at = (y * size.width + x) as usize * 4;
        [bgra[at + 2], bgra[at + 1], bgra[at]].map(|byte| scrgb_of_byte(byte, flat.sdr_white_nits))
    };
    let hdr = scrgb_texture(&device, size, flat, pixel);
    // An SDR frame first: the pass follows the source's format from frame to frame.
    let sdr = capture_texture(&device, size, &bgra);
    for (tag, source) in [(1, &sdr), (2, &hdr)] {
        stats.submit(&device, source, Timestamp::from_hns(tag)).unwrap();
        assert_eq!(read_masks(&device, &mut stats, &mut masks), Timestamp::from_hns(tag));
        let view = FrameView {
            width: size.width,
            height: size.height,
            stride: size.width as usize * 4,
            layout: PixelLayout::Bgra8,
            data: &bgra,
        };
        for (index, (region, gpu)) in regions.iter().zip(&masks).enumerate() {
            let mut cpu = ClassMasks::new(region.grid_w, region.grid_h, 4);
            reduce(view, region, &classes, &mut cpu);
            assert_eq!(gpu.words(), cpu.words(), "region {index}, frame {tag}");
        }
    }
}

fn crimson() -> ColourClass {
    ColourClass {
        name: "enemy".to_owned(),
        contrast: None,
        constraints: vec![
            Constraint { weights: [1, 0, 0, 0, 0], threshold: 140 },
            Constraint { weights: [0, -1, 0, 0, 0], threshold: -80 },
            Constraint { weights: [0, 0, -1, 0, 0], threshold: -120 },
            Constraint { weights: [1, -1, 0, 0, 0], threshold: 100 },
        ],
    }
}

fn white() -> ColourClass {
    ColourClass {
        name: "text".to_owned(),
        contrast: None,
        constraints: vec![
            Constraint { weights: [0, 0, 0, 0, 1], threshold: 200 },
            Constraint { weights: [0, 0, 0, -1, 1], threshold: -35 },
        ],
    }
}

/// Splits the noisy background near its mean, so many cells sit close to the threshold.
fn near_threshold() -> ColourClass {
    ColourClass {
        name: "edge".to_owned(),
        contrast: None,
        constraints: vec![
            Constraint { weights: [1, 0, 0, 0, 0], threshold: 99 },
            Constraint { weights: [2, -1, 1, 1, -3], threshold: -40 },
        ],
    }
}

fn always() -> ColourClass {
    ColourClass { name: "any".to_owned(), constraints: Vec::new(), contrast: None }
}

/// Noise around 100 with a red block and a white block whose edges cut through cells.
pub(super) fn hud_pixel(size: FrameSize) -> impl Fn(u32, u32) -> [u8; 3] {
    move |x, y| {
        let mut state =
            (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761);
        let mut noise = || {
            state ^= state >> 13;
            state = state.wrapping_mul(0x5bd1_e995);
            byte((state >> 24) % 21)
        };
        let (fx, fy) = (x * 100 / size.width, y * 100 / size.height);
        if (30..47).contains(&fx) && (20..61).contains(&fy) {
            [215 + noise() / 4, 10 + noise(), 20 + noise()]
        } else if (55..83).contains(&fx) && (35..53).contains(&fy) {
            [250 - noise(), 250 - noise(), 250 - noise()]
        } else {
            [90 + noise(), 90 + noise(), 90 + noise()]
        }
    }
}

/// Cells of every size from 1080p to 2160p, on both sides of the boundary between a thread and a
/// group per cell (module doc of `regions.rs`, Shape).
fn regions() -> [RegionSpec; MAX_REGIONS] {
    [
        // 7 x 5 pixels at 1080p (a thread each), 13 x 9 at 2160p: 75,000 groups, two rows.
        RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w: 300, grid_h: 250 },
        // Large cells, and the whole frame as one cell.
        RegionSpec { x: 0.1, y: 0.2, w: 0.73, h: 0.45, grid_w: 33, grid_h: 5 },
        RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w: 1, grid_h: 1 },
        // 9 x 7 pixels at 1440p (63, a thread each), 13 x 11 at 2160p (a group each).
        RegionSpec { x: 0.5, y: 0.5, w: 0.01, h: 0.01, grid_w: 3, grid_h: 2 },
        // An empty box (rule 1).
        RegionSpec { x: 0.9, y: 0.1, w: 0.0, h: 0.3, grid_w: 4, grid_h: 4 },
        // The shipped THE FINALS banner: 1 to 4 pixels a side.
        finals_banner(158),
        // A grid larger than its box: cells of 1 x 1 (rule 2).
        RegionSpec { x: 0.05, y: 0.05, w: 0.04, h: 0.04, grid_w: 160, grid_h: 90 },
        // 2 x 2 pixels at 1080p, 4 x 4 at 2160p.
        RegionSpec { x: 0.6, y: 0.1, w: 0.1, h: 0.1, grid_w: 96, grid_h: 54 },
    ]
}

/// Waits until the GPU ran the pass, then reads its masks.
pub(super) fn read_masks(
    device: &GpuDevice,
    stats: &mut RegionStats,
    masks: &mut [ClassMasks],
) -> Timestamp {
    stats.finish(device);
    stats.poll(device, masks).unwrap().expect("the masks of a finished pass")
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn region_pass_equals_the_cpu_reduction_bit_for_bit() {
    let device = device();
    let classes = [crimson(), white(), near_threshold(), always()];
    let regions = regions();
    let mut stats = RegionStats::new(&device, &regions, &classes).unwrap();
    let mut masks = stats.masks();
    let mut bits_per_class = [0_u32; 4];
    for size in [FrameSize::new(1920, 1080), FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)]
    {
        let bgra = frame(size, hud_pixel(size));
        let texture = capture_texture(&device, size, &bgra);
        stats.submit(&device, &texture, Timestamp::from_hns(i64::from(size.width))).unwrap();
        let tag = read_masks(&device, &mut stats, &mut masks);
        assert_eq!(tag, Timestamp::from_hns(i64::from(size.width)));
        let view = FrameView {
            width: size.width,
            height: size.height,
            stride: size.width as usize * 4,
            layout: PixelLayout::Bgra8,
            data: &bgra,
        };
        for (index, (region, gpu)) in regions.iter().zip(&masks).enumerate() {
            let mut cpu = ClassMasks::new(region.grid_w, region.grid_h, 4);
            reduce(view, region, &classes, &mut cpu);
            assert_eq!(gpu.words(), cpu.words(), "region {index} at {size}");
            for (class, count) in (0_u8..).zip(&mut bits_per_class) {
                *count += (0..region.grid_h).map(|y| cpu.row_count(class, y)).sum::<u32>();
            }
        }
    }
    println!("cells set per class: {bits_per_class:?}");
    assert!(bits_per_class.iter().all(|&n| n > 0), "every class fires somewhere");
}

/// [`hud_pixel`] with thin lines across it, brighter and of another colour than the noise: the
/// shape of a text line, which a contrast class finds.
fn lined_pixel(size: FrameSize) -> impl Fn(u32, u32) -> [u8; 3] {
    let ground = hud_pixel(size);
    move |x, y| {
        let [r, g, b] = ground(x, y);
        match (y / 3) % 23 {
            0 => [r.saturating_add(120), g, b / 2],
            7 => [r, g.saturating_add(40), b.saturating_add(40)],
            _ => [r, g, b],
        }
    }
}

/// A class of `rules` that also needs the contrast `(skip, rows, reach, threshold)`.
fn standing_out(name: &str, rules: &ColourClass, contrast: (u8, u8, u8, u8)) -> ColourClass {
    let (skip, rows, reach, threshold) = contrast;
    ColourClass {
        name: name.to_owned(),
        constraints: rules.constraints.clone(),
        contrast: Some(Contrast { skip, rows, reach, threshold }),
    }
}

/// Rule 6 of `bsp_model::detect`: the contrast of a cell against the blocks above and below it,
/// on cells of one pixel that share pixels (a grid finer than its box) up to cells of 9 pixels,
/// with thresholds inside the noise, so that many cells sit at the limit.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn region_pass_contrast_equals_the_cpu_reduction_bit_for_bit() {
    let device = device();
    let classes = [
        // Any colour: the least block, a threshold inside the noise.
        standing_out("faint", &always(), (1, 1, 0, 3)),
        standing_out("ink", &always(), (3, 2, 1, 6)),
        // The largest block the bounds allow.
        standing_out("wide", &always(), (8, 8, 4, 30)),
        // Constraints and a contrast together, and a class without one beside them.
        standing_out("edge ink", &near_threshold(), (2, 3, 2, 10)),
        white(),
    ];
    let regions = [
        // The shipped THE FINALS banner: 1 to 4 pixels a side.
        finals_banner(158),
        // A grid larger than its box: cells of 1 x 1 that share pixels (rule 2).
        RegionSpec { x: 0.05, y: 0.05, w: 0.04, h: 0.04, grid_w: 160, grid_h: 90 },
        // 2 x 2 pixels at 1080p, 4 x 4 at 2160p.
        RegionSpec { x: 0.6, y: 0.1, w: 0.1, h: 0.1, grid_w: 96, grid_h: 54 },
        // Too few rows for a block of any class but the first: a group per cell at 2160p.
        RegionSpec { x: 0.5, y: 0.5, w: 0.01, h: 0.01, grid_w: 3, grid_h: 2 },
    ];
    let mut stats = RegionStats::new(&device, &regions, &classes).unwrap();
    let mut masks = stats.masks();
    let mut bits_per_class = [0_u32; 5];
    let mut cells = 0_u32;
    for size in [FrameSize::new(1920, 1080), FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)]
    {
        let bgra = frame(size, lined_pixel(size));
        let texture = capture_texture(&device, size, &bgra);
        stats.submit(&device, &texture, Timestamp::from_hns(i64::from(size.width))).unwrap();
        read_masks(&device, &mut stats, &mut masks);
        let view = FrameView {
            width: size.width,
            height: size.height,
            stride: size.width as usize * 4,
            layout: PixelLayout::Bgra8,
            data: &bgra,
        };
        for (index, (region, gpu)) in regions.iter().zip(&masks).enumerate() {
            let mut cpu = ClassMasks::new(region.grid_w, region.grid_h, 5);
            reduce(view, region, &classes, &mut cpu);
            assert_eq!(gpu.words(), cpu.words(), "region {index} at {size}");
            for (class, count) in (0_u8..).zip(&mut bits_per_class) {
                *count += (0..region.grid_h).map(|y| cpu.row_count(class, y)).sum::<u32>();
            }
            cells += u32::from(region.grid_w) * u32::from(region.grid_h);
        }
    }
    println!("cells set per class: {bits_per_class:?} of {cells}");
    let standing_out = &bits_per_class[..4];
    assert!(standing_out.iter().all(|&n| n > 0), "every contrast class fires somewhere");
    assert!(standing_out.iter().all(|&n| n < cells), "and none everywhere");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn convert_submit_and_poll_allocate_nothing_in_steady_state() {
    let device = device();
    let size = FrameSize::new(640, 360);
    let bgra = frame(size, pattern);
    let capture = capture_texture(&device, size, &bgra);
    let outputs =
        OutputPool::new(&device, FrameSize::new(320, 180), OutputFormat::Nv12, 2).unwrap();
    let mut converter = Converter::new(&device, OutputFormat::Nv12).unwrap();
    let mut stats = RegionStats::new(&device, &regions(), &[crimson(), white()]).unwrap();
    let mut masks = stats.masks();
    let mut step = |i: i64| {
        let output = outputs.acquire().unwrap();
        // A new tone state every frame, as during the latch's ease: new constants, no allocation.
        let tone = ToneState::between(f32::from(u16::try_from(i % 600).unwrap()) / 600.0);
        converter.set_tone(tone);
        stats.set_tone(tone);
        converter.convert(&device, &capture, output.texture()).unwrap();
        stats.submit(&device, &capture, Timestamp::from_hns(i)).unwrap();
        let _tag = stats.poll(&device, &mut masks).unwrap();
        let _mean = converter.take_mean_gpu_us();
    };
    for i in 0..100 {
        step(i);
    }
    let ((), allocations) = count_allocations(|| {
        for i in 100..10_100 {
            step(i);
        }
    });
    assert_eq!(allocations, 0);
}

/// The banner region of the shipped THE FINALS profile, with `grid_h` rows of 512 cells.
pub(super) fn finals_banner(grid_h: u16) -> RegionSpec {
    RegionSpec { x: 0.30, y: 0.58, w: 0.40, h: 0.22, grid_w: 512, grid_h }
}
