//! The film pass against its rule on the processor, and its two ways of writing against each other.
//!
//! Windows' own software renderer runs the pass in the normal run. The cards run the same checks and
//! what that renderer cannot do: `cargo test -p bsp-gpu --lib film -- --ignored`.

use std::sync::Arc;

use super::*;
use crate::compose::{Composer, Composition, Layer};
use crate::platform::{
    AdapterChoice, OutputFormat, OutputTexture, PictureArray, PictureLayout, list_adapters,
};
use crate::pool::PoolTexture as _;
use crate::software_device;

/// Colours of another matrix than the recorder's, in the full range.
const FULL_601: Colour = Colour { weights: [0.299, 0.114], range: ColourRange::Full };

const FRAME: FrameSize = FrameSize { width: 160, height: 90 };

/// Values without a pattern, the same in every run, over half of what a sample holds: neighbours lie
/// apart as edges do in a film, and the eighth bit of the card's smoothing stays below a code.
struct Noise(u64);

impl Noise {
    fn value(&mut self, most: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let share = u32::from(self.0.to_le_bytes()[7]);
        most / 4 + share * most / 510
    }
}

/// A plane as a shader's view gives it, in codes.
struct Plane {
    size: [usize; 2],
    values: Vec<[f64; 4]>,
}

impl Plane {
    fn noise(size: [u32; 2], most: u32, noise: &mut Noise) -> Self {
        let values = (0..size[0] * size[1])
            .map(|_| [0; 4].map(|_: u8| f64::from(noise.value(most))))
            .collect();
        Self { size: size.map(|side| side as usize), values }
    }

    /// The value at a share of the plane's sides, smoothed between four texels.
    fn at(&self, share: [f64; 2]) -> [f64; 4] {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        #[expect(clippy::cast_precision_loss, reason = "small sides")]
        let along = |axis: usize| {
            let last = (self.size[axis] - 1) as f64;
            let texel = share[axis].mul_add(self.size[axis] as f64, -0.5);
            let first = texel.floor().clamp(0.0, last);
            let second = (texel.floor() + 1.0).clamp(0.0, last);
            (first as usize, second as usize, texel - texel.floor())
        };
        let ((left, right, x), (top, bottom, y)) = (along(0), along(1));
        std::array::from_fn(|channel| {
            let texel = |x: usize, y: usize| self.values[y * self.size[0] + x][channel];
            let row = |y| texel(left, y).mul_add(1.0 - x, texel(right, y) * x);
            row(top).mul_add(1.0 - y, row(bottom) * y)
        })
    }

    /// The mean between two places, `reads` an axis.
    fn mean(&self, first: [f64; 2], last: [f64; 2], reads: [u32; 2]) -> [f64; 4] {
        let mut sum = [0.0; 4];
        for y in 0..reads[1] {
            for x in 0..reads[0] {
                let place = |axis: usize, at: u32| {
                    let step = (last[axis] - first[axis]) / f64::from(reads[axis]);
                    (f64::from(at) + 0.5).mul_add(step, first[axis])
                };
                for (sum, value) in sum.iter_mut().zip(self.at([place(0, x), place(1, y)])) {
                    *sum += value;
                }
            }
        }
        sum.map(|sum| sum / f64::from(reads[0] * reads[1]))
    }
}

/// A film on the processor.
struct Film {
    /// `None` for a still picture, whose one plane has its colours.
    video: Option<(PictureFormat, Colour)>,
    shown: FrameSize,
    planes: Vec<Plane>,
}

impl Film {
    fn video(format: PictureFormat, colour: Colour, shown: FrameSize) -> Self {
        let mut noise = Noise(0x2545_F491_4F6C_DD1D);
        let most = (1 << format.bit_depth()) - 1;
        let stored = [shown.width.next_multiple_of(2), shown.height.next_multiple_of(2)];
        let mut planes = vec![Plane::noise(stored, most, &mut noise)];
        if !format.is_full_chroma() {
            planes.push(Plane::noise(stored.map(|side| side / 2), most, &mut noise));
        }
        Self { video: Some((format, colour)), shown, planes }
    }

    /// A picture whose alpha goes from clear to solid, and what it holds of it before it is weighted.
    fn still(shown: FrameSize) -> (Self, Vec<u8>) {
        let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
        let mut pixels = Vec::new();
        let mut values = Vec::new();
        for _ in 0..shown.width * shown.height {
            let alpha = match noise.value(255) {
                0..=100 => 0,
                101..=150 => 255,
                other => other,
            };
            let own = [0; 3].map(|_: u8| noise.value(255));
            pixels.extend([own[0], own[1], own[2], alpha].map(|v| u8::try_from(v).unwrap()));
            let share = f64::from(alpha) / 255.0;
            let [r, g, b] = own.map(|v| (f64::from(v) * share).round());
            values.push([r, g, b, f64::from(alpha)]);
        }
        let size = [shown.width as usize, shown.height as usize];
        (Self { video: None, shown, planes: vec![Plane { size, values }] }, pixels)
    }

    /// The samples as a texture of the format holds them.
    fn samples(&self) -> Vec<u8> {
        let (format, _) = self.video.expect("a video");
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole codes")]
        let code = |value: f64| value as u32;
        let mut bytes = Vec::new();
        for (plane, channels) in self.planes.iter().zip([1, 2]) {
            for value in &plane.values {
                let [a, b, c, d] = value.map(code);
                match format {
                    PictureFormat::Nv12 => {
                        bytes.extend([a, b].iter().take(channels).map(|v| v.to_le_bytes()[0]));
                    }
                    PictureFormat::P010 => {
                        let upper = |v: &u32| u16::try_from(v << 6).unwrap().to_le_bytes();
                        bytes.extend([a, b].iter().take(channels).flat_map(upper));
                    }
                    PictureFormat::Ayuv => bytes.extend([a, b, c, d].map(|v| v.to_le_bytes()[0])),
                    PictureFormat::Y410 => {
                        bytes.extend((a | b << 10 | c << 20 | (d & 3) << 30).to_le_bytes());
                    }
                }
            }
        }
        bytes
    }

    /// Red, green, blue and alpha between two places, each from 0 to 1.
    fn colour(&self, first: [f64; 2], last: [f64; 2], over: [f32; 2]) -> [f64; 4] {
        let part = [0, 1].map(|axis| {
            let shown = [self.shown.width, self.shown.height][axis];
            f64::from(shown) / f64::from(shown.next_multiple_of(2))
        });
        let mean = |plane: &Plane, divided: u32| {
            let sides = [self.shown.width, self.shown.height];
            // Two texels a read: every one of them counts, however small the film stands.
            let reads = [0, 1].map(|axis| {
                let texels = f64::from(sides[axis].div_ceil(divided)) / f64::from(over[axis]);
                (1..=64).find(|reads| 2.0 * f64::from(*reads) >= texels).unwrap()
            });
            let of = |place: [f64; 2]| [place[0] * part[0], place[1] * part[1]];
            plane.mean(of(first), of(last), reads)
        };
        let own = mean(&self.planes[0], 1);
        let Some((format, colour)) = self.video else {
            return own.map(|value| value / 255.0);
        };
        let [y, cb, cr] = match format {
            PictureFormat::Nv12 | PictureFormat::P010 => {
                let [cb, cr, ..] = mean(&self.planes[1], 2);
                [own[0], cb, cr]
            }
            PictureFormat::Ayuv => [own[2], own[1], own[0]],
            PictureFormat::Y410 => [own[1], own[0], own[2]],
        };
        let one = f64::from(1_u32 << (format.bit_depth() - 8));
        let most = f64::from((1_u32 << format.bit_depth()) - 1);
        let (y, [cb, cr]) = match colour.range {
            ColourRange::Limited => (
                (y - 16.0 * one) / (219.0 * one),
                [cb, cr].map(|v| (v - 128.0 * one) / (224.0 * one)),
            ),
            ColourRange::Full => (y / most, [cb, cr].map(|v| (v - 128.0 * one) / most)),
        };
        let [kr, kb] = colour.weights.map(f64::from);
        let red = 2.0f64.mul_add((1.0 - kr) * cr, y);
        let blue = 2.0f64.mul_add((1.0 - kb) * cb, y);
        // What luma is made of, solved for green.
        let green = (y - kr * red - kb * blue) / (1.0 - kr - kb);
        [red, green, blue, 1.0].map(|share| share.clamp(0.0, 1.0))
    }

    /// The pixels of `place` with the film as it `stands`: the rule of the module doc of `film`.
    fn drawn(&self, stands: &Stands, place: FilmBox) -> Vec<u8> {
        let corner = [0, 1].map(|axis| f64::from(stands.corner[axis]));
        let size = stands.size.map(f64::from);
        let radius = f64::from(stands.radius).clamp(0.0, size[0].min(size[1]) / 2.0);
        let mut pixels = Vec::new();
        for y in 0..place.size.height {
            for x in 0..place.size.width {
                let pixel = [f64::from(place.origin[0] + x), f64::from(place.origin[1] + y)];
                // How far the pixel's middle lies outside the rounded shape.
                let past = [0, 1].map(|axis| {
                    let from_middle = pixel[axis] + 0.5 - corner[axis] - size[axis] / 2.0;
                    from_middle.abs() - (size[axis] / 2.0 - radius)
                });
                let outside = past[0].max(0.0).hypot(past[1].max(0.0));
                let distance = outside + past[0].max(past[1]).min(0.0) - radius;
                let share = (0.5 - distance).clamp(0.0, 1.0);
                let place = |by: f64| {
                    [0, 1].map(|axis| {
                        ((pixel[axis] + by - corner[axis]) / size[axis]).clamp(0.0, 1.0)
                    })
                };
                let own = self.colour(place(0.0), place(1.0), stands.size);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "0 to 255"
                )]
                pixels.extend(own.map(|value| (value * share * 255.0).round() as u8));
            }
        }
        pixels
    }
}

fn stands(corner: [f32; 2], size: [f32; 2], radius: f32) -> Stands {
    Stands { corner, size, radius }
}

/// Every way a film of 48 by 30 lies on [`FRAME`].
fn ways() -> Vec<(&'static str, Stands)> {
    vec![
        ("at its own size", stands([10.0, 6.0], [48.0, 30.0], 0.0)),
        ("between two pixels", stands([11.5, 7.25], [48.0, 30.0], 0.0)),
        ("at a third", stands([20.0, 11.0], [16.0, 10.0], 0.0)),
        ("shrunk between two steps", stands([31.3, 40.8], [19.2, 12.0], 3.0)),
        ("shrunk to a seventh", stands([3.0, 3.0], [7.0, 4.4], 1.0)),
        ("larger", stands([20.25, 5.5], [115.2, 72.0], 0.0)),
        ("with round corners", stands([50.0, 20.0], [64.0, 40.0], 12.0)),
        ("rounder than it is high", stands([50.0, 20.0], [64.0, 40.0], 400.0)),
        ("over the left and the lower edge", stands([-14.5, 70.0], [48.0, 30.0], 6.0)),
        ("larger than the picture", stands([-20.0, -20.0], [200.0, 125.0], 8.0)),
    ]
}

/// The largest step between two pictures' bytes.
fn apart(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// `picture` as it `stands`, by the pass into a sheet.
fn sheet(
    device: &GpuDevice,
    pass: &mut FilmPass,
    picture: FilmPicture<'_>,
    stands: &Stands,
) -> (FilmBox, Vec<u8>) {
    let place = stands.on(FRAME).expect("it stands on the picture");
    let sheet = Sheet::new(device, place.size).unwrap();
    pass.draw(device, picture, (stands, place), &sheet).unwrap();
    (place, sheet.read(device))
}

/// The pass and the rule in every way, for `picture`, which `film` is on the processor.
fn follows_the_rule(device: &GpuDevice, name: &str, picture: FilmPicture<'_>, film: &Film) {
    let mut pass = FilmPass::new(device).unwrap();
    for (way, stands) in ways() {
        let (place, made) = sheet(device, &mut pass, picture, &stands);
        let step = apart(&made, &film.drawn(&stands, place));
        assert!(step <= 2, "{name}, {way}: {step} codes from the rule");
    }
}

const SIZE: FrameSize = FrameSize { width: 48, height: 30 };

/// A video in every kind a decoder gives, in both ranges, and a still picture. Returns the kinds of
/// which the card holds no picture.
fn every_kind_follows_the_rule(device: &Arc<GpuDevice>) -> Vec<&'static str> {
    let mut not_held = Vec::new();
    let kinds = [
        ("4:2:0", PictureFormat::Nv12, Colour::RECORDED),
        ("4:2:0 in full range", PictureFormat::Nv12, FULL_601),
        ("4:2:0 of ten bits", PictureFormat::P010, Colour::RECORDED),
        ("4:4:4", PictureFormat::Ayuv, FULL_601),
        ("4:4:4 of ten bits", PictureFormat::Y410, Colour::RECORDED),
    ];
    for (name, format, colour) in kinds {
        let film = Film::video(format, colour, SIZE);
        let lease = match PictureLease::of_samples(device, format, SIZE, &film.samples()) {
            Ok(lease) => lease,
            Err(GpuError::Call { call: "CreateTexture2D(pictures)", .. }) => {
                not_held.push(name);
                continue;
            }
            Err(error) => panic!("{name}: {error}"),
        };
        follows_the_rule(device, name, FilmPicture::Video(&lease, colour), &film);
    }
    let (film, pixels) = Film::still(SIZE);
    let still = Still::new(device, SIZE, &pixels).unwrap();
    follows_the_rule(device, "a still picture", FilmPicture::Still(&still), &film);
    not_held
}

/// What `composer` makes over black, read back.
fn made(device: &GpuDevice, composer: &mut Composer) -> (Vec<u8>, Vec<u8>) {
    let target = OutputTexture::create(device, composer.composition().to, OutputFormat::Nv12);
    let target = target.unwrap();
    composer.compose(device, None, None, &target).unwrap();
    target.read_planes(device)
}

/// A film the composer draws itself and the layer of the pixels the pass gives the interface: the same
/// video, also between other layers, when it moves, grows and goes, and when the video is scaled.
fn a_film_is_the_layer_of_its_pixels(device: &Arc<GpuDevice>) {
    let film = Film::video(PictureFormat::Nv12, Colour::RECORDED, SIZE);
    let lease =
        PictureLease::of_samples(device, PictureFormat::Nv12, SIZE, &film.samples()).unwrap();
    let picture = FilmPicture::Video(&lease, Colour::RECORDED);
    let mut pass = FilmPass::new(device).unwrap();
    let grey: Vec<u8> = [60, 70, 80, 128].repeat(32 * 24);
    let under = Layer { origin: [40, 20], size: [32, 24], pixels: &grey };
    let over = Layer { origin: [60, 30], size: [24, 32], pixels: &grey };
    for to in [FRAME, FrameSize::new(120, 68)] {
        let whole = Composition::whole(FRAME, to, Colour::RECORDED);
        let mut drawn = Composer::new(device, whole).unwrap();
        let mut laid = Composer::new(device, whole).unwrap();
        for composer in [&mut drawn, &mut laid] {
            composer.set_layer(device, 0, Some(under)).unwrap();
        }
        let mut last = made(device, &mut laid);
        for (step, (way, stands)) in ways().into_iter().enumerate() {
            let (place, pixels) = sheet(device, &mut pass, picture, &stands);
            let size = [place.size.width, place.size.height];
            let layer = Layer { origin: place.origin, size, pixels: &pixels };
            laid.set_layer(device, 1, Some(layer)).unwrap();
            drawn.set_film(device, 1, Some((picture, &stands))).unwrap();
            if step == 2 {
                // The layer above comes when the buffer already is one the pass writes.
                for composer in [&mut drawn, &mut laid] {
                    composer.set_layer(device, 2, Some(over)).unwrap();
                }
            }
            let own = made(device, &mut drawn);
            assert!(own != last, "{to}, {way}: it shows");
            assert!(own == made(device, &mut laid), "{to}, {way}");
            last = own;
        }
        let beside = stands([200.0, 10.0], [48.0, 30.0], 0.0);
        laid.set_layer(device, 1, None).unwrap();
        for gone in [None, Some((picture, &beside))] {
            drawn.set_film(device, 1, gone).unwrap();
            let own = made(device, &mut drawn);
            assert!(own != last && own == made(device, &mut laid), "{to}, gone");
        }
    }
}

#[test]
fn a_film_is_drawn_by_the_rule_of_every_kind() {
    let device = software_device().expect("Windows' software renderer");
    assert_eq!(every_kind_follows_the_rule(&device), [""; 0]);
}

#[test]
fn a_film_in_a_new_video_is_the_one_the_interface_shows() {
    a_film_is_the_layer_of_its_pixels(&software_device().expect("Windows' software renderer"));
}

#[test]
#[ignore = "gpu: every card"]
fn every_card_draws_a_film_by_the_rule_and_the_same_for_both() {
    for card in list_adapters().unwrap() {
        println!("{}", card.name);
        let device = Arc::new(GpuDevice::new(AdapterChoice::Luid(card.luid)).unwrap());
        // A card that decodes no 4:4:4 may have no picture of it; its decoder refuses such a video.
        let not_held = every_kind_follows_the_rule(&device);
        println!("not held: {not_held:?}");
        assert!(not_held.iter().all(|name| name.starts_with("4:4:4")), "{not_held:?}");
        a_film_is_the_layer_of_its_pixels(&device);
        a_video_of_odd_sides(&device);
    }
}

/// Its texture has a row and a column more than the video.
fn a_video_of_odd_sides(device: &Arc<GpuDevice>) {
    let shown = FrameSize::new(47, 29);
    let film = Film::video(PictureFormat::Nv12, Colour::RECORDED, shown);
    let layout = PictureLayout {
        format: PictureFormat::Nv12,
        stored: SIZE,
        shown,
        origin: [0; 2],
        slots: 2,
        leases: 1,
    };
    let array = PictureArray::new(Arc::clone(device), layout).unwrap();
    array.upload(1, &film.samples(), SIZE.width);
    let lease = array.take(1).unwrap().unwrap();
    follows_the_rule(device, "odd sides", FilmPicture::Video(&lease, Colour::RECORDED), &film);
}

#[test]
fn a_film_stands_in_the_even_box_around_it() {
    let boxed = |corner, size| stands(corner, size, 0.0).on(FRAME).map(|it| (it.origin, it.size));
    let cases = [
        ([10.0, 6.0], [48.0, 30.0], Some(([10, 6], [48, 30]))),
        ([11.0, 7.0], [47.0, 29.0], Some(([10, 6], [48, 30]))),
        ([11.5, 7.25], [48.0, 30.0], Some(([10, 6], [50, 32]))),
        ([-14.5, 70.0], [48.0, 30.0], Some(([0, 70], [34, 20]))),
        ([-20.0, -20.0], [200.0, 125.0], Some(([0, 0], [160, 90]))),
        ([159.5, 0.0], [48.0, 30.0], Some(([158, 0], [2, 30]))),
        ([160.0, 0.0], [48.0, 30.0], None),
        ([-48.0, 0.0], [48.0, 30.0], None),
        ([0.0, 0.0], [0.0, 30.0], None),
        ([f32::NAN, 0.0], [48.0, 30.0], None),
        ([0.0, 0.0], [f32::NAN, 30.0], None),
    ];
    for (corner, size, expected) in cases {
        let expected = expected.map(|(origin, [w, h])| (origin, FrameSize::new(w, h)));
        assert_eq!(boxed(corner, size), expected, "{size:?} at {corner:?}");
    }
}
