//! Synthetic banner crops for the rule's must-tests (rule `testing`, Detector rules): a profile's
//! text mask and a coloured name drawn into a noise background, or onto even ground of one
//! colour ([`banner_on`], what the local-contrast class reads), at the grid's resolution, reduced
//! with the profile's own colour classes by `bsp_model::detect::reduce`, so the tests exercise the
//! classes, the layout and the masks together without a frame of a recorded clip. The
//! dead-state checks get the same treatment ([`dead_masks`]): their element's colour on a share of
//! the lit and the clear rows. So does the kill marker ([`marker_masks`]): its four strokes on
//! the diagonals of its region.
//!
//! The geometry follows the profile, so the fixtures fit every version of it: the text line
//! starts in the middle of the band's allowed start rows, and the name's glyphs are as tall as a
//! band plus a row above and below (the text height the band was sized for), half as wide, a
//! sixth of their height apart.
//!
//! The two numbers of a counts rule are drawn by [`row`].

pub mod row;

use bsp_model::detect::{ClassMasks, FrameView, PixelLayout, RegionSpec, reduce};

use crate::profile::{BannerSpec, Profile, TextMask};

/// The banner of a profile the fixtures draw banners for.
fn banner_spec(profile: &Profile) -> &BannerSpec {
    profile.banner().expect("banner fixtures are drawn for a profile with a banner")
}

pub const WHITE: [u8; 3] = [240, 240, 236];
/// The enemy name colour of the HUD since its rework, measured on recorded clips
/// (median of 19 banners).
pub const ENEMY: [u8; 3] = [200, 27, 58];
/// The name colours of the other three teams in the four-team modes, where a banner's name has
/// its team's colour instead of [`ENEMY`]'s crimson: orange, pink and purple, measured on
/// recorded clips (medians of the name's cells in lossless 4:4:4 frames).
pub const SQUADS: [[u8; 3]; 3] = [[252, 125, 3], [250, 53, 177], [148, 70, 250]];
/// The HUD's own yellow, the `BONUS` word of a bonus banner, measured on a lossless frame (median
/// of the word's pixels).
pub const YELLOW: [u8; 3] = [246, 237, 8];
/// The teammate name colour of a `REVIVE` banner, measured on the same clips (median of 3).
pub const TEAM: [u8; 3] = [3, 146, 190];
/// The respawn bar and the ELIMINATED BY header while the player is dead, measured on the same
/// clips at 2560 x 1440 (median over six dead frames of four clips).
pub const BAR: [u8; 3] = [209, 30, 60];
pub const HEADER: [u8; 3] = [192, 27, 56];
/// The strokes of the kill marker around the crosshair, measured on a clip at 2560 x 1440 (median
/// of the strokes' cells over three kills).
pub const MARKER: [u8; 3] = [193, 29, 55];

/// The stroke of a name glyph, in cells.
const STROKE: usize = 2;
/// The empty cells between the word and the name: the game's gap without a club tag.
const NAME_GAP: usize = 9;

/// An RGB crop one pixel per grid cell.
pub struct Crop {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    /// The first row of the banner's text line.
    line_top: usize,
    glyph: Glyph,
}

/// A hollow name glyph: `width` by `height` cells, the next one `pitch` cells further.
#[derive(Clone, Copy, Debug)]
struct Glyph {
    width: usize,
    height: usize,
    pitch: usize,
}

impl Glyph {
    fn of(profile: &Profile) -> Self {
        let height = usize::from(banner_spec(profile).band.rows) + 2;
        let width = height / 2;
        Self { width, height, pitch: width + height / 6 }
    }

    /// Cells from the first glyph's left edge to the last one's right edge.
    const fn span(self, letters: usize) -> usize {
        letters * self.pitch - (self.pitch - self.width)
    }
}

/// The first row of the banner's text line: the middle of the band's allowed start rows.
pub fn line_top(profile: &Profile) -> usize {
    let [first, last] = banner_spec(profile).band.top;
    usize::from(first) + usize::from(last - first) / 2
}

/// A shift that moves a banner out of the profile's centre tolerance: one and a half times it.
pub fn off_centre_shift(profile: &Profile) -> isize {
    let spec = banner_spec(profile);
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of the grid width")]
    let cells = (1.5 * spec.centre.tolerance * f32::from(spec.region.grid_w)).ceil() as isize;
    cells
}

/// A shift the profile's centre tolerance still accepts: half of it.
pub fn small_shift(profile: &Profile) -> isize {
    let spec = banner_spec(profile);
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of the grid width")]
    let cells = (0.5 * spec.centre.tolerance * f32::from(spec.region.grid_w)).floor() as isize;
    cells
}

/// xorshift32: deterministic noise without a dependency.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

impl Crop {
    /// Dark, low-saturation noise with sparse specks of every class colour (half a percent
    /// each), far below a band's threshold, on the banner's grid.
    pub fn noise(profile: &Profile, seed: u32) -> Self {
        let region = banner_spec(profile).region;
        Self::noise_on(profile, &region, seed)
    }

    /// [`Crop::noise`] on `region`'s grid.
    fn noise_on(profile: &Profile, region: &RegionSpec, seed: u32) -> Self {
        let (width, height) = (usize::from(region.grid_w), usize::from(region.grid_h));
        let mut noise = Noise(seed.max(1));
        let mut rgb = Vec::with_capacity(width * height * 3);
        for _ in 0..width * height {
            let roll = noise.next() % 1000;
            let pixel = match roll {
                0..5 => WHITE,
                5..10 => ENEMY,
                10..15 => TEAM,
                _ => {
                    let base = u8::try_from(noise.next() % 100).unwrap() + 20;
                    let tint = u8::try_from(noise.next() % 20).unwrap();
                    [base + tint, base, base + tint / 2]
                }
            };
            rgb.extend_from_slice(&pixel);
        }
        Self { width, height, rgb, line_top: line_top(profile), glyph: Glyph::of(profile) }
    }

    /// Even ground of one colour on the banner's grid.
    pub fn even(profile: &Profile, ground: [u8; 3]) -> Self {
        let region = banner_spec(profile).region;
        let (width, height) = (usize::from(region.grid_w), usize::from(region.grid_h));
        let rgb = ground.repeat(width * height);
        Self { width, height, rgb, line_top: line_top(profile), glyph: Glyph::of(profile) }
    }

    fn put(&mut self, x: usize, y: usize, colour: [u8; 3]) {
        if x < self.width && y < self.height {
            let at = (y * self.width + x) * 3;
            self.rgb[at..at + 3].copy_from_slice(&colour);
        }
    }

    /// Draws the set cells of `mask` with its top left corner at `(left, top)`.
    pub fn draw_mask(&mut self, mask: &TextMask, left: usize, top: usize, colour: [u8; 3]) {
        for y in 0..mask.height() {
            for x in (0..mask.width()).filter(|&x| mask.get(x, y)) {
                self.put(left + usize::from(x), top + usize::from(y), colour);
            }
        }
    }

    /// Draws `letters` hollow glyphs (module doc) from `left` on the text line; returns the last
    /// column drawn.
    pub fn draw_name(&mut self, left: usize, letters: usize, colour: [u8; 3]) -> usize {
        let Glyph { width, height, pitch } = self.glyph;
        let top = self.line_top;
        for letter in 0..letters {
            let x0 = left + letter * pitch;
            for y in top..top + height {
                for x in x0..x0 + width {
                    let stroke = !(x0 + STROKE..x0 + width - STROKE).contains(&x)
                        || !(top + STROKE..top + height - STROKE).contains(&y);
                    if stroke {
                        self.put(x, y, colour);
                    }
                }
            }
        }
        left + self.glyph.span(letters) - 1
    }

    /// Draws `word` in `colours[0]` and, after the gap, a 6-letter name in `colours[1]`,
    /// the whole centred on the profile's banner centre and moved right by `shift` cells.
    fn draw_banner(
        &mut self,
        profile: &Profile,
        word: &TextMask,
        colours: [[u8; 3]; 2],
        shift: isize,
    ) {
        let spec = banner_spec(profile);
        let name_width = self.glyph.span(6);
        let total = usize::from(word.width()) + NAME_GAP + name_width;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a fraction of the grid width"
        )]
        let centre = (spec.centre.at * f32::from(spec.region.grid_w)) as usize;
        let left = (centre - total / 2).checked_add_signed(shift).unwrap();
        let mask_top = self.line_top - usize::from(spec.word.line_pad);
        self.draw_mask(word, left, mask_top, colours[0]);
        self.draw_name(left + usize::from(word.width()) + NAME_GAP, 6, colours[1]);
    }

    /// The crop reduced with the profile's classes on its banner grid.
    pub fn masks(&self, profile: &Profile) -> ClassMasks {
        self.masks_on(profile, &banner_spec(profile).region)
    }

    /// Draws `strokes` around the centre of the crop.
    pub fn draw_strokes(&mut self, strokes: Strokes) {
        let side = i32::try_from(self.width).unwrap();
        let (width, height) = (self.width, self.height);
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
            let at = |n: usize| 2 * i32::try_from(n).unwrap() + 1 - side;
            let (u, v) = (at(x), at(y));
            let off = (u - v).abs().min((u + v).abs()) / 2;
            let ring = u.abs().max(v.abs()) / 2;
            let arm = u8::from(u > 0) + 2 * u8::from(v > 0);
            let rings = i32::from(strokes.start)..i32::from(strokes.start + strokes.length);
            if off <= i32::from(strokes.width) && rings.contains(&ring) && arm < strokes.arms {
                self.put(x, y, strokes.colour);
            }
        }
    }

    /// Fills the cell box from `(left, top)`, `width` by `height` cells, with `colour`.
    pub fn fill(
        &mut self,
        (left, top): (usize, usize),
        (width, height): (usize, usize),
        colour: [u8; 3],
    ) {
        for (y, x) in (top..top + height).flat_map(|y| (left..left + width).map(move |x| (y, x))) {
            self.put(x, y, colour);
        }
    }

    /// The crop reduced with the profile's classes on its kill marker's grid.
    pub fn marker_masks(&self, profile: &Profile) -> ClassMasks {
        self.masks_on(profile, &profile.marker().unwrap().region)
    }

    /// The crop reduced with the profile's classes on `region`'s grid.
    fn masks_on(&self, profile: &Profile, region: &RegionSpec) -> ClassMasks {
        let full = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..*region };
        let classes = u8::try_from(profile.classes().len()).unwrap();
        let mut out = ClassMasks::new(region.grid_w, region.grid_h, classes);
        let frame = FrameView {
            width: u32::try_from(self.width).unwrap(),
            height: u32::try_from(self.height).unwrap(),
            stride: self.width * 3,
            layout: PixelLayout::Rgb8,
            data: &self.rgb,
        };
        reduce(frame, &full, profile.classes(), &mut out);
        out
    }
}

/// A banner: `word` in white, then after the gap a 6-letter name in `name_colour`, the
/// whole centred on the profile's banner centre and moved right by `shift` cells.
pub fn banner(profile: &Profile, word: &TextMask, name_colour: [u8; 3], shift: isize) -> Crop {
    let mut crop = Crop::noise(profile, 0x5eed);
    crop.draw_banner(profile, word, [WHITE, name_colour], shift);
    crop
}

/// A centred banner on even ground of the colour `ground`: `word` in `colours[0]`, then the
/// 6-letter name in `colours[1]`.
pub fn banner_on(
    profile: &Profile,
    word: &TextMask,
    colours: [[u8; 3]; 2],
    ground: [u8; 3],
) -> Crop {
    let mut crop = Crop::even(profile, ground);
    crop.draw_banner(profile, word, colours, 0);
    crop
}

/// The masks of the profile's dead-state check `check`: `colour` on the leftmost `lit` share of
/// each lit row and `clear` share of each clear row, the rest noise. Panics without such a check.
pub fn dead_masks(
    profile: &Profile,
    check: usize,
    colour: [u8; 3],
    lit: f32,
    clear: f32,
) -> ClassMasks {
    let check = &profile.dead().unwrap().checks[check];
    let region = check.region;
    let mut crop = Crop::noise_on(profile, &region, 0xdead);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a share of the grid width"
    )]
    let cells = |share: f32| (share.clamp(0.0, 1.0) * f32::from(region.grid_w)).round() as usize;
    for ([first, last], share) in [(check.lit_rows, lit), (check.clear_rows, clear)] {
        for y in usize::from(first)..=usize::from(last) {
            for x in 0..cells(share) {
                crop.put(x, y, colour);
            }
        }
    }
    crop.masks_on(profile, &region)
}

/// The strokes of a kill marker to draw: on the `arms` first quadrants, from the ring `start`
/// for `length` rings, `width` cells either side of the diagonal.
#[derive(Clone, Copy, Debug)]
pub struct Strokes {
    pub colour: [u8; 3],
    pub arms: u8,
    pub start: u16,
    pub length: u16,
    pub width: u16,
}

impl Strokes {
    /// The game's marker in `colour` with its strokes beginning at the ring `start`: four arms,
    /// 12 rings long, as wide as the profile's strokes.
    pub fn of(profile: &Profile, colour: [u8; 3], start: u16) -> Self {
        let width = profile.marker().unwrap().stroke;
        Self { colour, arms: 4, start, length: 12, width }
    }
}

/// Noise on the grid of the profile's kill marker region, to draw into with
/// [`Crop::draw_strokes`] and [`Crop::fill`]. Panics without such a rule.
pub fn marker_crop(profile: &Profile, seed: u32) -> Crop {
    Crop::noise_on(profile, &profile.marker().unwrap().region, seed)
}

/// The masks of the profile's kill marker region with `strokes` on noise; `None` draws none.
pub fn marker_masks(profile: &Profile, strokes: Option<Strokes>) -> ClassMasks {
    let mut crop = marker_crop(profile, 0xc0de);
    if let Some(strokes) = strokes {
        crop.draw_strokes(strokes);
    }
    crop.marker_masks(profile)
}
