//! The composer against the same rules on the CPU, byte for byte: a picture passed on, scaled,
//! placed, faded and with layers over it. Each test needs a D3D11 device, so each is ignored in the
//! normal run (`cargo test -p bsp-gpu -- --ignored`).

use std::sync::Arc;

use super::*;
use crate::gpu_tests::device;
use crate::platform::{AdapterChoice, PictureArray, PictureLayout, list_adapters};
use crate::pool::PoolTexture as _;

/// A picture in memory: a luma plane and a plane of Cb and Cr pairs, `width` bytes a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Planes {
    size: FrameSize,
    luma: Vec<u8>,
    chroma: Vec<u8>,
}

fn sides(size: FrameSize) -> (usize, usize) {
    (size.width as usize, size.height as usize)
}

fn byte(value: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let byte = value.round().clamp(0.0, 255.0) as u8;
    byte
}

/// Numbers without a pattern, the same in every run.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u8 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.to_le_bytes()[7]
    }

    fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next()).collect()
    }
}

impl Planes {
    pub(super) fn noise(size: FrameSize, seed: u64) -> Self {
        let (width, height) = sides(size);
        let mut noise = Noise(seed);
        Self { size, luma: noise.bytes(width * height), chroma: noise.bytes(width * height / 2) }
    }

    fn black(size: FrameSize) -> Self {
        let (width, height) = sides(size);
        Self { size, luma: vec![16; width * height], chroma: vec![128; width * height / 2] }
    }

    /// The rule of a layer (module doc of `compose`), pixel by pixel, in the limited range.
    fn blend(&mut self, layer: &Layer<'_>) {
        let (width, _) = sides(self.size);
        let [left, top] = layer.origin.map(|at| at as usize);
        let [cols, rows] = layer.size.map(|side| side as usize);
        let pixel = |x: usize, y: usize| {
            let at = (y * cols + x) * 4;
            [0, 1, 2, 3].map(|channel| f32::from(layer.pixels[at + channel]))
        };
        let grey = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let over = |under: u8, own: f32, alpha: f32| {
            byte(own + f32::from(under) * (255.0 - alpha) / 255.0)
        };
        for y in 0..rows {
            for x in 0..cols {
                let own = pixel(x, y);
                if own[3] > 0.0 {
                    let at = (top + y) * width + left + x;
                    let light = 16.0 * own[3] / 255.0 + 219.0 / 255.0 * grey(own);
                    self.luma[at] = over(self.luma[at], light, own[3]);
                }
            }
        }
        for y in (0..rows).step_by(2) {
            for x in (0..cols).step_by(2) {
                let four = [pixel(x, y), pixel(x + 1, y), pixel(x, y + 1), pixel(x + 1, y + 1)];
                let mean: [f32; 4] =
                    std::array::from_fn(|c| four.iter().map(|own| own[c]).sum::<f32>() / 4.0);
                if mean[3] <= 0.0 {
                    continue;
                }
                let at = usize::midpoint(top, y) * width + left + x;
                let light = grey(mean);
                for (channel, difference) in
                    [(mean[2] - light) / 1.8556, (mean[0] - light) / 1.5748].into_iter().enumerate()
                {
                    let own = 128.0 * mean[3] / 255.0 + 224.0 / 255.0 * difference;
                    self.chroma[at + channel] = over(self.chroma[at + channel], own, mean[3]);
                }
            }
        }
    }

    /// The picture at `size`, by the weights of both axes.
    fn scaled(&self, size: FrameSize) -> Self {
        let (width, height) = sides(self.size);
        let (to_width, to_height) = sides(size);
        let plane = |from: &[u8], step: usize| {
            let across = Axis::new(width / step, to_width / step);
            let down = Axis::new(height / step, to_height / step);
            let value = |x: usize, y: usize, channel: usize| {
                let ((left, cols), (top, rows)) = (across.taps_of(x), down.taps_of(y));
                let weights = (0..rows.len()).flat_map(|j| (0..cols.len()).map(move |i| (i, j)));
                let sum: u32 = weights
                    .map(|(i, j)| {
                        let at = (top + j) * width + (left + i) * step + channel;
                        u32::from(rows[j]) * u32::from(cols[i]) * u32::from(from[at])
                    })
                    .sum();
                u8::try_from((sum + 32_768) >> 16).unwrap()
            };
            let mut out = Vec::new();
            for y in 0..to_height / step {
                for x in 0..to_width / step {
                    out.extend((0..step).map(|channel| value(x, y, channel)));
                }
            }
            out
        };
        Self { size, luma: plane(&self.luma, 1), chroma: plane(&self.chroma, 2) }
    }

    fn paste(&mut self, picture: &Self, origin: [usize; 2]) {
        let (width, _) = sides(self.size);
        let (cols, rows) = sides(picture.size);
        let [left, top] = origin;
        for y in 0..rows {
            let at = (top + y) * width + left;
            self.luma[at..at + cols].copy_from_slice(&picture.luma[y * cols..][..cols]);
        }
        for y in 0..rows / 2 {
            let at = (top / 2 + y) * width + left;
            self.chroma[at..at + cols].copy_from_slice(&picture.chroma[y * cols..][..cols]);
        }
    }

    /// The picture on the card, in the second slot of an array larger than it.
    pub(super) fn on(&self, device: &Arc<GpuDevice>) -> PictureLease {
        let (width, height) = sides(self.size);
        let stored = FrameSize::new(self.size.width.next_multiple_of(128), self.size.height + 16);
        let format = PictureFormat::Nv12;
        let layout =
            PictureLayout { format, stored, shown: self.size, origin: [0; 2], slots: 3, leases: 1 };
        let array = PictureArray::new(Arc::clone(device), layout).unwrap();
        let (wide, high) = sides(stored);
        let mut bytes = vec![77; wide * high * 3 / 2];
        for y in 0..height {
            bytes[y * wide..][..width].copy_from_slice(&self.luma[y * width..][..width]);
        }
        for y in 0..height / 2 {
            bytes[(high + y) * wide..][..width].copy_from_slice(&self.chroma[y * width..][..width]);
        }
        array.upload(1, &bytes, stored.width);
        array.take(1).unwrap().unwrap()
    }
}

/// What `composer` makes, read back.
fn made(
    device: &GpuDevice,
    composer: &mut Composer,
    source: Option<&PictureLease>,
    kept: Option<f32>,
) -> Planes {
    let size = composer.composition().to;
    let target = OutputTexture::create(device, size, OutputFormat::Nv12).unwrap();
    composer.compose(device, source, kept, &target).unwrap();
    let (luma, chroma) = target.read_planes(device);
    Planes { size, luma, chroma }
}

/// The largest step between two planes' values.
fn apart(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// A layer of noise with every kind of alpha, some of it clear.
pub(super) fn ink(size: [u32; 2], seed: u64) -> Vec<u8> {
    let mut noise = Noise(seed);
    let pixel = |noise: &mut Noise| {
        let alpha = match noise.next() {
            0..=80 => 0,
            81..=120 => 255,
            other => other,
        };
        let over = |value: u8| u8::try_from(u16::from(value) * u16::from(alpha) / 255).unwrap();
        [over(noise.next()), over(noise.next()), over(noise.next()), alpha]
    };
    (0..size[0] * size[1]).flat_map(|_| pixel(&mut noise)).collect()
}

const FROM: FrameSize = FrameSize { width: 320, height: 180 };

#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn a_picture_without_layers_keeps_every_byte_at_its_size_and_at_any_other() {
    let device = Arc::new(device());
    let picture = Planes::noise(FROM, 0x2545_F491_4F6C_DD1D);
    let source = picture.on(&device);
    for (width, height) in [(320, 180), (160, 90), (240, 134), (106, 60), (640, 360), (426, 240)] {
        let to = FrameSize::new(width, height);
        let whole = Composition::whole(FROM, to, Colour::RECORDED);
        let mut composer = Composer::new(&device, whole).unwrap();
        let expected = if to == FROM { picture.clone() } else { picture.scaled(to) };
        assert!(made(&device, &mut composer, Some(&source), None) == expected, "{to}");
    }
}

#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn a_picture_of_another_shape_stands_in_black_and_goes_out_with_the_fade() {
    let device = Arc::new(device());
    let picture = Planes::noise(FROM, 0x9E37_79B9_7F4A_7C15);
    let source = picture.on(&device);
    let to = FrameSize::new(400, 300);
    let size = FrameSize::new(400, 224);
    let origin = [0, 38];
    let composition = Composition { from: FROM, to, origin, size, colour: Colour::RECORDED };
    let mut composer = Composer::new(&device, composition).unwrap();
    let mut expected = Planes::black(to);
    expected.paste(&picture.scaled(size), [0, 38]);
    assert!(made(&device, &mut composer, Some(&source), None) == expected, "black beside it");
    for kept in [0.75_f32, 0.4, 0.0] {
        let faded = |plane: &[u8], black: f32| -> Vec<u8> {
            plane.iter().map(|v| byte((f32::from(*v) - black).mul_add(kept, black))).collect()
        };
        let (luma, chroma) = (faded(&expected.luma, 16.0), faded(&expected.chroma, 128.0));
        let made = made(&device, &mut composer, Some(&source), Some(kept));
        assert!(made == Planes { size: to, luma, chroma }, "{kept}");
    }
    assert!(made(&device, &mut composer, Some(&source), None) == expected, "whole again");
    assert!(made(&device, &mut composer, None, None) == Planes::black(to), "no picture");
}

/// The encoders name the limited range, so black has to be 16 and white 235 also where the clip said
/// otherwise, from the first frame of the fade to its last.
#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn a_full_range_picture_goes_out_in_the_limited_one() {
    let device = Arc::new(device());
    let mut picture = Planes::noise(FROM, 0xC2B2_AE3D_27D4_EB4F);
    picture.luma[..3].copy_from_slice(&[0, 255, 128]);
    picture.chroma[..3].copy_from_slice(&[0, 255, 128]);
    let limited = |plane: &[u8], (low, middle, span): (f32, f32, f32)| -> Vec<u8> {
        let code = |v: &u8| byte((f32::from(*v) - middle).mul_add(span / 255.0, low));
        plane.iter().map(code).collect()
    };
    let expected = Planes {
        size: FROM,
        luma: limited(&picture.luma, (16.0, 0.0, 219.0)),
        chroma: limited(&picture.chroma, (128.0, 128.0, 224.0)),
    };
    assert_eq!((&expected.luma[..2], &expected.chroma[..3]), (&[16, 235][..], &[16, 240, 128][..]));
    let full = Colour { range: ColourRange::Full, ..Colour::RECORDED };
    let whole = Composition::whole(FROM, FROM, full);
    let mut composer = Composer::new(&device, whole).unwrap();
    let source = picture.on(&device);
    for kept in [None, Some(1.0), Some(0.5), Some(0.0)] {
        let faded = |plane: &[u8], black: f32| -> Vec<u8> {
            let kept = kept.unwrap_or(1.0);
            plane.iter().map(|v| byte((f32::from(*v) - black).mul_add(kept, black))).collect()
        };
        let (luma, chroma) = (faded(&expected.luma, 16.0), faded(&expected.chroma, 128.0));
        let made = made(&device, &mut composer, Some(&source), kept);
        assert!(made == Planes { size: FROM, luma, chroma }, "{kept:?}");
    }
}

/// Bars of the pure colours and of greys as another program's clip has them: they stay the colours they
/// are under the matrix and the range the new stream names.
#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn bars_of_another_matrix_or_range_keep_their_colours() {
    let device = Arc::new(device());
    let pure = (0..8).map(|bits| [4, 2, 1].map(|of| if bits & of == 0 { 0.0 } else { 0.75 }));
    let colours: Vec<[f32; 3]> = pure.chain([[1.0; 3], [0.25; 3]]).collect();
    let size = FrameSize::new(160, 16);
    let bars = |colour: Colour| {
        let [kr, kb] = colour.weights;
        let (black, luma, chroma) = match colour.range {
            ColourRange::Limited => (16.0, 219.0, 224.0),
            ColourRange::Full => (0.0, 255.0, 255.0),
        };
        let codes: Vec<[u8; 3]> = colours
            .iter()
            .map(|[red, green, blue]| {
                let light = kr * red + (1.0 - kr - kb) * green + kb * blue;
                let (cb, cr) =
                    ((blue - light) / (2.0 - 2.0 * kb), (red - light) / (2.0 - 2.0 * kr));
                [black + luma * light, 128.0 + chroma * cb, 128.0 + chroma * cr].map(byte)
            })
            .collect();
        let row = |of: usize| codes[of / 16];
        let luma = (0..160 * 16).map(|at| row(at % 160)[0]).collect();
        let chroma = (0..160 * 8).map(|at| row(at % 160)[1 + at % 2]).collect();
        Planes { size, luma, chroma }
    };
    let wanted = bars(Colour::RECORDED);
    for weights in [BT709, [0.299, 0.114], [0.2627, 0.0593]] {
        for range in [ColourRange::Limited, ColourRange::Full] {
            let theirs = Colour { range, weights };
            let source = bars(theirs).on(&device);
            let mut composer =
                Composer::new(&device, Composition::whole(size, size, theirs)).unwrap();
            let made = made(&device, &mut composer, Some(&source), None);
            let steps = (apart(&made.luma, &wanted.luma), apart(&made.chroma, &wanted.chroma));
            // What two roundings to a code leave; the wrong matrix is 20 codes and more away.
            assert!(steps.0 <= 2 && steps.1 <= 2, "{theirs:?}: {steps:?}");
        }
    }
}

/// Two layers over one another, one that moves, grows and goes: within one code of the CPU where a
/// layer stands, every other byte the decoder's. At another size it is that very picture, scaled.
#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn layers_stand_on_the_picture_and_are_scaled_with_it() {
    let picture = Planes::noise(FROM, 0xD1B5_4A32_D192_ED03);
    let (low, high) = (ink([128, 64], 7), ink([64, 96], 11));
    let grown = ink([200, 100], 13);
    let steps: [[Option<Layer<'_>>; 2]; 4] = [
        [
            Some(Layer { origin: [20, 30], size: [128, 64], pixels: &low }),
            Some(Layer { origin: [100, 50], size: [64, 96], pixels: &high }),
        ],
        // The first one no longer fits its room: the second has to come along.
        [Some(Layer { origin: [0, 0], size: [200, 100], pixels: &grown }), None],
        [
            Some(Layer { origin: [120, 80], size: [200, 100], pixels: &grown }),
            Some(Layer { origin: [2, 4], size: [64, 96], pixels: &high }),
        ],
        [None, None],
    ];
    for card in list_adapters().unwrap() {
        let device = Arc::new(GpuDevice::new(AdapterChoice::Luid(card.luid)).unwrap());
        let source = picture.on(&device);
        let composer = |to| {
            let whole = Composition::whole(FROM, to, Colour::RECORDED);
            Composer::new(&device, whole).unwrap()
        };
        let sizes = [FrameSize::new(212, 120), FrameSize::new(106, 60), FrameSize::new(426, 240)];
        let (mut whole, mut scaled) = (composer(FROM), sizes.map(composer));
        for (step, layers) in steps.iter().enumerate() {
            let mut expected = picture.clone();
            for (index, layer) in layers.iter().enumerate() {
                for composer in scaled.iter_mut().chain([&mut whole]) {
                    composer.set_layer(&device, index, *layer).unwrap();
                }
                if let Some(layer) = layer {
                    expected.blend(layer);
                }
            }
            let whole = made(&device, &mut whole, Some(&source), None);
            let most =
                apart(&whole.luma, &expected.luma).max(apart(&whole.chroma, &expected.chroma));
            assert!(most <= 1, "{}, step {step}: {most} apart", card.name);
            for (size, composer) in sizes.iter().zip(&mut scaled) {
                let made = made(&device, composer, Some(&source), None);
                assert!(made == whole.scaled(*size), "{}, step {step}, {size}", card.name);
            }
        }
    }
}

#[test]
#[ignore = "gpu: needs a D3D11 device"]
fn a_full_chroma_picture_takes_the_mean_of_each_block() {
    let device = Arc::new(device());
    let mut noise = Noise(0x1234_5678_9ABC_DEF1);
    let size = FrameSize::new(128, 64);
    let packed = noise.bytes(128 * 64 * 4);
    let format = PictureFormat::Ayuv;
    let layout =
        PictureLayout { format, stored: size, shown: size, origin: [0; 2], slots: 1, leases: 1 };
    let array = PictureArray::new(Arc::clone(&device), layout).unwrap();
    array.upload(0, &packed, 128 * 4);
    let source = array.take(0).unwrap().unwrap();
    let whole = Composition::whole(size, size, Colour::RECORDED);
    let mut composer = Composer::new(&device, whole).unwrap();
    let made = made(&device, &mut composer, Some(&source), None);
    let at = |x: usize, y: usize, channel: usize| u16::from(packed[(y * 128 + x) * 4 + channel]);
    for y in 0..64 {
        for x in 0..128 {
            assert_eq!(u16::from(made.luma[y * 128 + x]), at(x, y, 2), "luma at {x}, {y}");
        }
    }
    for y in 0..32 {
        for x in 0..64 {
            for (place, channel) in [(0, 1), (1, 0)] {
                let sum: u16 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(right, below)| at(x * 2 + right, y * 2 + below, channel))
                    .iter()
                    .sum();
                let own = u16::from(made.chroma[y * 128 + x * 2 + place]);
                assert_eq!(own, (sum + 2) / 4, "chroma at {x}, {y}");
            }
        }
    }
}
