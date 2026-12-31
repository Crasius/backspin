//! Clips of a game nobody plays, for pictures that everybody may see: each a sun over hills in
//! colours of its own, drawn here, on its card, in the strip of the player and on its stage.

use std::path::Path;
use std::sync::Arc;

use bsp_media::test_support::{FRAMES, fixture};
use bsp_media::{ClipTrack, ClipWriter, RgbaImage, Sample};
use egui::{ColorImage, Context, TextureOptions};
use ui_library::PictureSource;

/// The seconds of a clip that plays.
pub const SECONDS: i64 = 24;
/// How large the still on the player's stage is.
const STAGE: (u32, u32) = (1920, 1080);

type Rgb = [f32; 3];

/// The colours of a place at a time of day: the sky from its top to the hills, the sun, the hills
/// from the farthest to the nearest.
struct Light {
    sky: [Rgb; 3],
    sun: Rgb,
    hills: [Rgb; 3],
}

const LIGHTS: [Light; 4] = [
    Light {
        sky: [[26.0, 22.0, 64.0], [122.0, 58.0, 84.0], [224.0, 122.0, 96.0]],
        sun: [250.0, 196.0, 140.0],
        hills: [[96.0, 60.0, 108.0], [62.0, 40.0, 84.0], [34.0, 26.0, 56.0]],
    },
    Light {
        sky: [[92.0, 156.0, 212.0], [158.0, 196.0, 220.0], [244.0, 222.0, 188.0]],
        sun: [255.0, 246.0, 222.0],
        hills: [[142.0, 170.0, 190.0], [94.0, 136.0, 142.0], [44.0, 84.0, 90.0]],
    },
    Light {
        sky: [[10.0, 14.0, 34.0], [22.0, 34.0, 66.0], [48.0, 72.0, 110.0]],
        sun: [226.0, 234.0, 246.0],
        hills: [[34.0, 52.0, 84.0], [22.0, 36.0, 60.0], [10.0, 18.0, 34.0]],
    },
    Light {
        sky: [[40.0, 92.0, 104.0], [104.0, 160.0, 140.0], [226.0, 214.0, 150.0]],
        sun: [255.0, 238.0, 176.0],
        hills: [[86.0, 128.0, 104.0], [48.0, 92.0, 76.0], [22.0, 52.0, 48.0]],
    },
];

fn mix(from: Rgb, to: Rgb, share: f32) -> Rgb {
    std::array::from_fn(|part| from[part] + (to[part] - from[part]) * share)
}

/// The colour of clip `clip` at a place, across and down from 0 to 1.
#[expect(clippy::cast_precision_loss, reason = "a clip's small number")]
fn color(clip: usize, [across, down]: [f32; 2]) -> Rgb {
    let light = &LIGHTS[clip % LIGHTS.len()];
    let turn = clip as f32 * 1.3;
    let wave = |layer: f32| {
        let slow = (across * (5.0 + 2.0 * layer) + layer * 1.7 + turn).sin();
        slow + 0.45 * (across * (13.0 + 3.0 * layer) + layer * 0.9 + turn).sin()
    };
    // The nearest hill that reaches so high.
    for (layer, base, height) in [(2, 0.84, 0.045), (1, 0.72, 0.040), (0, 0.62, 0.035)] {
        if down > base + height * wave(layer as f32) {
            return light.hills[layer];
        }
    }
    let to_sun = [(across - 0.3 - 0.4 * (turn * 0.7).sin().abs()) * 16.0 / 9.0, down - 0.46];
    let far = to_sun[0].hypot(to_sun[1]);
    if far < 0.066 {
        return light.sun;
    }
    let sky = if down < 0.5 {
        mix(light.sky[0], light.sky[1], down * 2.0)
    } else {
        mix(light.sky[1], light.sky[2], down * 2.0 - 1.0)
    };
    let glow = (1.0 - far / 0.42).max(0.0);
    mix(sky, light.sun, glow * glow * 0.65)
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
fn whole(color: Rgb) -> [u8; 3] {
    color.map(|part| part.round().clamp(0.0, 255.0) as u8)
}

#[expect(clippy::cast_precision_loss, reason = "places in a picture")]
fn drawn(clip: usize, (width, height): (u32, u32)) -> RgbaImage {
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let pixels = places.flat_map(|(x, y)| {
        let place = [(x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32];
        let [red, green, blue] = whole(color(clip, place));
        [red, green, blue, 255]
    });
    RgbaImage { width, height, pixels: pixels.collect() }
}

/// The pictures of the clips by their files, `harborlight clip 7.mp4`.
pub fn pictures() -> PictureSource {
    Arc::new(|video: &Path, _, width| {
        let name = video.file_stem().and_then(|name| name.to_str()).unwrap_or_default();
        let clip = name.rsplit(' ').next().and_then(|number| number.parse().ok()).unwrap_or(0);
        Ok(drawn(clip, (width, (width * 9 / 16).max(1))))
    })
}

/// What a decoder of a test draws for a clip that plays: clip 1 for each.
pub fn frame(place: [f32; 2], _frame: usize) -> [u8; 3] {
    whole(color(1, place))
}

/// The players of `ctx` show clip 1 on their stage.
pub fn on_stage(ctx: &Context) {
    let still = drawn(1, STAGE);
    let size = [still.width, still.height].map(|side| usize::try_from(side).unwrap());
    let image = ColorImage::from_rgba_unmultiplied(size, &still.pixels);
    let still = ctx.load_texture("the still of clip 1", image, TextureOptions::LINEAR);
    ui_player::test_support::show_still(ctx, still.id());
    // It stays for the life of the context.
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("the still of clip 1"), still));
}

/// Writes a clip of [`SECONDS`]: the fixture's frames again and again, which no test decodes.
pub fn write_clip(path: &Path) {
    let fixture = fixture();
    let round = i64::try_from(FRAMES).unwrap() * fixture.frame_ticks();
    let rounds = SECONDS / 3;
    let again = |round_at: i64| {
        let samples = fixture.video_samples().into_iter();
        samples.map(move |sample| Sample { pts: sample.pts + round_at * round, ..sample })
    };
    let samples: Vec<Sample<'_>> = (0..rounds).flat_map(again).collect();
    let tracks = [ClipTrack { spec: &fixture.video, samples: &samples }];
    ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap();
}
