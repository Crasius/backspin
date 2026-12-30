//! The small pictures against the same means and matrix on the CPU. Each test needs a D3D11 device,
//! so each is ignored in the normal run (`cargo test -p bsp-gpu -- --ignored`).

use std::sync::Arc;

use super::*;
use crate::gpu_tests::device;
use crate::platform::{PictureArray, PictureLayout};

const SIZE: FrameSize = FrameSize { width: 256, height: 128 };
const BT709: Colours = Colours { kr: 0.2126, kb: 0.0722, full_range: false };

/// A value of the test's picture as a whole number of `bits` bits: a slope and a step, no noise.
fn value(x: usize, y: usize, channel: usize, bits: u32) -> u32 {
    let most = (1_usize << bits) - 1;
    let slope = (x * 3 + y * 5 + channel * 40) % 200 + 20;
    u32::try_from(slope * most / 255).unwrap()
}

/// The test's picture on the card in `format`.
fn picture(device: &Arc<GpuDevice>, format: PictureFormat) -> PictureLease {
    let layout = PictureLayout { format, stored: SIZE, shown: SIZE, slots: 2, leases: 1 };
    let array = PictureArray::new(Arc::clone(device), layout).unwrap();
    let (width, height) = (SIZE.width as usize, SIZE.height as usize);
    let bits = u32::from(format.bit_depth());
    let word = |v: u32| u16::try_from(v << 6).unwrap().to_le_bytes();
    let byte = |v: u32| u8::try_from(v).unwrap();
    let mut bytes = Vec::new();
    let every = |rows: usize, columns: usize| {
        (0..rows).flat_map(move |y| (0..columns).map(move |x| (x, y)))
    };
    let pitch = match format {
        PictureFormat::Nv12 => {
            bytes.extend(every(height, width).map(|(x, y)| byte(value(x, y, 0, bits))));
            bytes.extend(
                every(height / 2, width / 2)
                    .flat_map(|(x, y)| [1, 2].map(|channel| byte(value(x, y, channel, bits)))),
            );
            SIZE.width
        }
        PictureFormat::P010 => {
            bytes.extend(every(height, width).flat_map(|(x, y)| word(value(x, y, 0, bits))));
            bytes.extend(every(height / 2, width / 2).flat_map(|(x, y)| {
                let [a, b] = [1, 2].map(|channel| word(value(x, y, channel, bits)));
                [a[0], a[1], b[0], b[1]]
            }));
            SIZE.width * 2
        }
        PictureFormat::Ayuv => {
            bytes.extend(every(height, width).flat_map(|(x, y)| {
                let [luma, cb, cr] = [0, 1, 2].map(|channel| byte(value(x, y, channel, bits)));
                [cr, cb, luma, 255]
            }));
            SIZE.width * 4
        }
        PictureFormat::Y410 => {
            bytes.extend(every(height, width).flat_map(|(x, y)| {
                let [luma, cb, cr] = [0, 1, 2].map(|channel| value(x, y, channel, bits));
                (cb | luma << 10 | cr << 20 | 3 << 30).to_le_bytes()
            }));
            SIZE.width * 4
        }
    };
    array.upload(1, &bytes, pitch);
    array.take(1).unwrap().unwrap()
}

/// The small picture by the rules of the module doc.
fn expected(format: PictureFormat, size: FrameSize) -> Vec<u8> {
    let bits = u32::from(format.bit_depth());
    let shrink = if format.is_full_chroma() { 1 } else { 2 };
    let span = |at: u32, count: u32, side: u32| {
        let start = at * side / count;
        (start, ((at + 1) * side / count).max(start + 1).min(side))
    };
    let mean = |x: u32, y: u32, channel: usize| {
        let by = if channel == 0 { 1 } else { shrink };
        let (left, right) = span(x, size.width, SIZE.width / by);
        let (top, bottom) = span(y, size.height, SIZE.height / by);
        let every = (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y)));
        let sum: u32 = every.map(|(x, y)| value(x as usize, y as usize, channel, bits)).sum();
        let count = (right - left) * (bottom - top);
        f64::from(sum) / f64::from(count) / f64::from(1_u32 << (bits - 8))
    };
    let (kr, kb) = (0.2126, 0.0722);
    let mut pixels = Vec::new();
    for y in 0..size.height {
        for x in 0..size.width {
            let luma = (mean(x, y, 0) - 16.0) / 219.0;
            let [cb, cr] = [1, 2].map(|channel| (mean(x, y, channel) - 128.0) / 224.0);
            let red = luma + 2.0 * (1.0 - kr) * cr;
            let blue = luma + 2.0 * (1.0 - kb) * cb;
            let green = (luma - kr * red - kb * blue) / (1.0 - kr - kb);
            pixels.extend([red, green, blue].map(|value| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clamped"
                )]
                let byte = (value * 255.0).round().clamp(0.0, 255.0) as u8;
                byte
            }));
            pixels.push(255);
        }
    }
    pixels
}

#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn a_small_picture_is_the_mean_of_each_box_in_every_format() {
    let device = Arc::new(device());
    let mut shrinker = Shrinker::new(&device).unwrap();
    for format in
        [PictureFormat::Nv12, PictureFormat::P010, PictureFormat::Ayuv, PictureFormat::Y410]
    {
        let source = picture(&device, format);
        for (width, height) in [(64, 32), (37, 19), (256, 128), (1, 1)] {
            let size = FrameSize::new(width, height);
            shrinker.submit(&device, &source, size, BT709).unwrap();
            let (own, pixels) = shrinker.take(&device).unwrap().unwrap();
            assert_eq!(own, size);
            let expected = expected(format, size);
            assert_eq!(pixels.len(), expected.len());
            let apart = pixels.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(apart <= 1, "{format:?} at {size}: {apart} apart");
        }
    }
    assert!(shrinker.take(&device).unwrap().is_none());
}

#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn pictures_in_flight_come_out_in_their_order_and_no_more_than_fit() {
    let device = Arc::new(device());
    let mut shrinker = Shrinker::new(&device).unwrap();
    let source = picture(&device, PictureFormat::Nv12);
    let sizes = [(64, 32), (32, 16), (48, 24), (16, 8)].map(|(w, h)| FrameSize::new(w, h));
    for size in sizes {
        shrinker.submit(&device, &source, size, BT709).unwrap();
    }
    assert_eq!(shrinker.waiting(), IN_FLIGHT);
    assert!(shrinker.submit(&device, &source, sizes[1], BT709).is_err(), "one too many");
    for size in sizes {
        let (own, pixels) = shrinker.take(&device).unwrap().unwrap();
        assert_eq!((own, pixels), (size, expected_of(&device, &source, size)));
    }
}

/// The small picture made alone.
fn expected_of(device: &GpuDevice, source: &PictureLease, size: FrameSize) -> Vec<u8> {
    let mut alone = Shrinker::new(device).unwrap();
    alone.submit(device, source, size, BT709).unwrap();
    alone.take(device).unwrap().unwrap().1
}
