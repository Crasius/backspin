//! The counts rule's part of a profile (`crate::counts`): how it stands in `profile.json`
//! ([`CountsFile`]) and what the rule reads, checked and with its masks decoded
//! ([`CountsSpec`]).
//!
//! Its lengths are units of the game's HUD, not cells: a unit is the frame's height through
//! `units_high`, at the HUD's normal size on a picture that is not stretched. The rule scales
//! them by the sizes and stretches it tries.

use std::sync::Arc;

use bsp_model::detect::{ColourClass, RegionSpec};
use serde::{Deserialize, Serialize};

use super::{MAX_MASK_BYTES, ProfileError, TextMask, class_list, invalid, region_ok};
use crate::counts::glyph::{COLUMNS, Glyph, Place, ROWS};
use crate::counts::search::MAX_GRID_ROWS;

/// The counts rule as written in `profile.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountsFile {
    /// The area both numbers stand in, at every size, stretch and height, the frame's middle in
    /// it.
    pub region: RegionSpec,
    /// The classes that are brightness levels, each a different one.
    pub levels: Vec<String>,
    /// The units the frame's height has.
    pub units_high: f32,
    /// How many times wider than on a 16:9 picture of square pixels the HUD may stand on the
    /// frame, the likeliest first: 1.3333 for a 4:3 picture stretched to the frame.
    pub stretches: Vec<f32>,
    /// The HUD sizes tried, the likeliest first.
    pub scales: Vec<f32>,
    /// The forms the game prints the numbers in.
    pub forms: Vec<CountsFormFile>,
    /// The least score of a digit and its least lead over any other, in percent
    /// (`crate::counts`, 1).
    pub min_score: i32,
    pub min_apart: i32,
    /// The least score of both numbers that makes a place the one they are read at.
    pub min_found: i32,
    /// The sure ticks a number needs before it holds.
    pub confirm_ticks: u16,
    /// The ticks without both numbers after which the place is looked for again.
    pub lost_ticks: u16,
}

/// One form of the two numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountsFormFile {
    /// What the log calls it.
    pub name: String,
    /// The masks of the digits 0 to 9, each as wide as the digit's advance.
    pub digits: Vec<String>,
    /// The figure before each number; absent for a form without one, which then needs free
    /// ground around its digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<LeadFile>,
    /// Mask cells per unit.
    pub density: f32,
    pub left: CountsSide,
    pub right: CountsSide,
    /// The fine look around a found place: steps of this many cells, this many to each side.
    pub step: f32,
    pub reach: u8,
}

/// The figure before a number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeadFile {
    pub mask: String,
    /// The units from its left edge to the digit's.
    pub advance: f32,
}

/// Where one of the numbers stands.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountsSide {
    /// The units from the frame's middle; negative to the left.
    pub at: f32,
    /// Which part of the number stands there.
    pub align: Align,
}

/// The part of a number a side is measured to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Middle,
    End,
}

/// The counts rule's parameters, resolved and checked; field docs in [`CountsFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct CountsSpec {
    pub region: RegionSpec,
    pub levels: Vec<u8>,
    /// Cells per unit at size and stretch 1, across and down.
    pub unit: [f32; 2],
    pub stretches: Vec<f32>,
    pub scales: Vec<f32>,
    pub forms: Vec<CountsForm>,
    pub min_score: i32,
    pub min_apart: i32,
    pub min_found: i32,
    pub confirm_ticks: u16,
    pub lost_ticks: u16,
}

/// One form with its masks decoded; field docs in [`CountsFormFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct CountsForm {
    pub name: Arc<str>,
    pub digits: Vec<Glyph>,
    pub lead: Option<LeadGlyph>,
    pub density: f32,
    /// The units of the tallest digit and of the widest.
    pub height: f32,
    pub widest: f32,
    pub sides: [CountsSide; 2],
    pub step: f32,
    pub reach: usize,
}

/// The figure before a number, decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct LeadGlyph {
    pub glyph: Glyph,
    pub advance: f32,
}

impl CountsForm {
    /// Mask cells in units.
    #[expect(clippy::cast_precision_loss, reason = "a mask is at most a few hundred cells")]
    pub fn units(&self, cells: i32) -> f32 {
        cells as f32 / self.density
    }
}

impl CountsSpec {
    /// The `n`-th try of the search: a form at a stretch and a size, its row still open.
    pub fn hypothesis(&self, n: usize) -> Option<(usize, Place)> {
        let (forms, scales) = (self.forms.len(), self.scales.len());
        let scale = *self.scales.get(n / forms % scales)?;
        let stretch = *self.stretches.get(n / forms / scales)?;
        Some((n % forms, self.place(stretch, scale)))
    }

    /// The place of a stretch and a size, on row 0.
    pub fn place(&self, stretch: f32, scale: f32) -> Place {
        Place {
            across: self.unit[0] * stretch * scale,
            down: self.unit[1] * scale,
            top: 0,
            middle: (0.5 - self.region.x) / self.region.w * f32::from(self.region.grid_w),
        }
    }
}

/// Resolves the counts rule of a profile (module doc).
pub(super) fn resolve<'a>(
    file: &CountsFile,
    classes: &[ColourClass],
    read: &dyn Fn(&str) -> Result<&'a [u8], ProfileError>,
) -> Result<CountsSpec, ProfileError> {
    let r = file.region;
    if !region_ok(&r) || usize::from(r.grid_h) > MAX_GRID_ROWS || !(r.x..=r.x + r.w).contains(&0.5)
    {
        return Err(invalid(format!("counts region out of range: {r:?}")));
    }
    let is_factor = |factor: &f32| (0.25..=4.0).contains(factor);
    let factors_ok = [&file.stretches, &file.scales]
        .iter()
        .all(|list| !list.is_empty() && list.iter().all(is_factor));
    let ticks_ok = file.confirm_ticks >= 1 && file.lost_ticks >= 1;
    let scores_ok =
        [file.min_score, file.min_apart, file.min_found].iter().all(|p| (1..=100).contains(p));
    if !factors_ok || !ticks_ok || !scores_ok || file.units_high <= 0.0 {
        return Err(invalid("counts thresholds out of range".to_owned()));
    }
    if file.forms.is_empty() {
        return Err(invalid("counts: no form of the numbers".to_owned()));
    }
    let forms = file.forms.iter().map(|form| resolve_form(form, read)).collect::<Result<_, _>>()?;
    let spec = CountsSpec {
        region: r,
        levels: class_list(classes, &file.levels, "counts levels")?,
        unit: [
            f32::from(r.grid_w) / (r.w * file.units_high * 16.0 / 9.0),
            f32::from(r.grid_h) / (r.h * file.units_high),
        ],
        stretches: file.stretches.clone(),
        scales: file.scales.clone(),
        forms,
        min_score: file.min_score,
        min_apart: file.min_apart,
        min_found: file.min_found,
        confirm_ticks: file.confirm_ticks,
        lost_ticks: file.lost_ticks,
    };
    check_windows(&spec)?;
    Ok(spec)
}

fn resolve_form<'a>(
    form: &CountsFormFile,
    read: &dyn Fn(&str) -> Result<&'a [u8], ProfileError>,
) -> Result<CountsForm, ProfileError> {
    let what = |reason: &str| invalid(format!("counts form {}: {reason}", form.name));
    let glyph = |file: &String| {
        let bytes = read(file)?;
        if bytes.len() >= MAX_MASK_BYTES {
            return Err(ProfileError::MaskTooLarge { file: file.clone(), size: bytes.len() });
        }
        let refused = |reason| ProfileError::Mask { file: file.clone(), reason };
        let mask = TextMask::from_png(bytes).map_err(refused)?;
        Glyph::of(&mask).ok_or_else(|| refused("a digit's mask is 1 to 64 cells wide".to_owned()))
    };
    if form.digits.len() != 10 {
        return Err(what("the masks of ten digits"));
    }
    if form.density <= 0.0 || form.step <= 0.0 || !(1..=8).contains(&form.reach) {
        return Err(what("density, step or reach out of range"));
    }
    let digits = form.digits.iter().map(&glyph).collect::<Result<Vec<_>, _>>()?;
    let lead = form
        .lead
        .as_ref()
        .map(|lead| Ok(LeadGlyph { glyph: glyph(&lead.mask)?, advance: lead.advance }))
        .transpose()?;
    let mut resolved = CountsForm {
        name: form.name.as_str().into(),
        density: form.density,
        height: 0.0,
        widest: 0.0,
        sides: [form.left, form.right],
        step: form.step,
        reach: usize::from(form.reach),
        digits,
        lead,
    };
    let most = |cells: fn(&Glyph) -> i32| {
        resolved.units(resolved.digits.iter().map(cells).max().unwrap_or(0))
    };
    (resolved.height, resolved.widest) = (most(Glyph::height), most(Glyph::width));
    Ok(resolved)
}

/// Every number fits the window the rule reads, at every size and stretch.
fn check_windows(spec: &CountsSpec) -> Result<(), ProfileError> {
    let widest = |list: &[f32]| list.iter().copied().fold(0.0, f32::max);
    let place = spec.place(widest(&spec.stretches), widest(&spec.scales));
    for form in &spec.forms {
        // Two digits, a lead, and for a number measured to its end the room it moves in.
        let lead = form.lead.as_ref().map_or(0.0, |lead| lead.advance);
        let columns = (lead + 2.0 * form.widest) * place.across + 6.0;
        let rows = form.height * place.down + 4.0;
        #[expect(clippy::cast_precision_loss, reason = "a window's few cells")]
        let fits = columns <= COLUMNS as f32 && rows <= ROWS as f32;
        if !fits {
            return Err(invalid(format!(
                "counts form {}: {columns:.0} by {rows:.0} cells; {COLUMNS} by {ROWS} fit",
                form.name
            )));
        }
    }
    Ok(())
}
