//! Two numbers beside the picture's middle, drawn for the tests of the counts rule
//! ([`crate::counts`]): a profile's digits sampled at their places on the HUD in any form, size
//! and stretch, on ground of a chosen light, and reduced with the profile's own classes. The
//! drawing shares the masks and the geometry of the profile with the rule and nothing of how the
//! rule lays them.
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "cells and light of a drawn picture"
)]

use bsp_model::detect::{ClassMasks, FrameView, PixelLayout, RegionSpec, reduce};

use crate::counts::glyph::{Glyph, Place, pen};
use crate::profile::{CountsForm, CountsSpec, Profile};

/// Samples a cell has across and down.
const SAMPLES: usize = 4;

/// Where a row is drawn: the form, the stretch and the size, the row of its digits' top and how
/// far its middle lies beside the frame's, both in cells.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub form: usize,
    pub stretch: f32,
    pub scale: f32,
    pub top: f32,
    pub aside: f32,
}

impl Row {
    /// Form `form` as most players see it.
    pub const fn of(form: usize) -> Self {
        Self { form, stretch: 1.0, scale: 1.0, top: 117.3, aside: 0.0 }
    }
}

/// What a row stands on, as light from 0 to 255.
#[derive(Clone, Copy, Debug)]
pub enum Ground {
    Even(f32),
    /// Darker to the right and below, as a game's own panel over a wall.
    Slope,
}

impl Ground {
    fn at(self, cell: usize, width: usize) -> f32 {
        match self {
            Self::Even(light) => light,
            Self::Slope => 140.0 - (cell % width) as f32 / 8.0 - (cell / width) as f32 / 6.0,
        }
    }
}

/// `values` left and right at `row`, in the light `ink` on `ground`.
pub fn numbers(
    profile: &Profile,
    row: Row,
    values: [u8; 2],
    (ink, ground): (f32, Ground),
) -> ClassMasks {
    let spec = spec(profile);
    let form = &spec.forms[row.form];
    let place = spec.place(row.stretch, row.scale);
    let mut light = light(spec, ground);
    let width = usize::from(spec.region.grid_w);
    for (side, value) in form.sides.into_iter().zip(values) {
        let (glyphs, wide) = glyphs(form, value);
        let pen = pen(side, wide, &place) + row.aside;
        for (glyph, offset) in glyphs {
            let left = pen + offset * place.across;
            for (at, light) in light.iter_mut().enumerate() {
                let at = [(at % width) as f32 - left, (at / width) as f32 - row.top];
                *light += (ink - *light) * cover(glyph, form.density, at, &place);
            }
        }
    }
    reduced(profile, &light)
}

/// The picture without a row.
pub fn bare(profile: &Profile, ground: Ground) -> ClassMasks {
    reduced(profile, &light(spec(profile), ground))
}

fn spec(profile: &Profile) -> &CountsSpec {
    profile.counts().expect("rows are drawn for a profile that reads numbers")
}

fn light(spec: &CountsSpec, ground: Ground) -> Vec<f32> {
    let (width, height) = (usize::from(spec.region.grid_w), usize::from(spec.region.grid_h));
    (0..width * height).map(|at| ground.at(at, width)).collect()
}

/// The glyphs of `value` with the units from the number's pen to each, and its width.
fn glyphs(form: &CountsForm, value: u8) -> (Vec<(&Glyph, f32)>, f32) {
    let mut glyphs = Vec::new();
    let mut width = 0.0;
    if let Some(lead) = &form.lead {
        glyphs.push((&lead.glyph, 0.0));
        width = lead.advance;
    }
    for digit in value.to_string().bytes() {
        let glyph = &form.digits[usize::from(digit - b'0')];
        glyphs.push((glyph, width));
        width += form.units(glyph.width());
    }
    (glyphs, width)
}

/// How much `glyph` covers of the cell whose corner lies `at` cells from the glyph's.
fn cover(glyph: &Glyph, density: f32, at: [f32; 2], place: &Place) -> f32 {
    let step = [density / place.across, density / place.down];
    let far = [glyph.width() as f32 / step[0], glyph.height() as f32 / step[1]];
    if at[0] <= -1.0 || at[1] <= -1.0 || at[0] >= far[0] || at[1] >= far[1] {
        return 0.0;
    }
    let part = |n: usize| (n as f32 + 0.5) / SAMPLES as f32;
    let is_lit = |n: usize| {
        let x = ((at[0] + part(n % SAMPLES)) * step[0]).floor() as i32;
        let y = ((at[1] + part(n / SAMPLES)) * step[1]).floor() as i32;
        glyph.is_lit(x, y)
    };
    let all = SAMPLES * SAMPLES;
    (0..all).filter(|n| is_lit(*n)).count() as f32 / all as f32
}

fn reduced(profile: &Profile, light: &[f32]) -> ClassMasks {
    let region = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..spec(profile).region };
    let data: Vec<u8> = light.iter().flat_map(|light| [*light as u8; 3]).collect();
    let (width, height) = (u32::from(region.grid_w), u32::from(region.grid_h));
    let stride = usize::from(region.grid_w) * 3;
    let frame = FrameView { width, height, stride, layout: PixelLayout::Rgb8, data: &data };
    let classes = profile.classes();
    let mut masks = ClassMasks::new(region.grid_w, region.grid_h, classes.len() as u8);
    reduce(frame, &region, classes, &mut masks);
    masks
}
