//! Text drawn every frame.
//!
//! egui's own galley cache needs an owned `String` for every lookup, so a frame that redraws the
//! same rows would still allocate a string per text (UR-02). [`line`](fn@line) and
//! [`wrapped`] look up by a hash of the borrowed text and allocate only for a text not laid out
//! yet. A galley stays while it is drawn: what this pass used moves on, what two passes in a row
//! did not use is dropped, so the cache holds about one screen of text and gives its memory back
//! when the view changes.
//!
//! A galley points into egui's font atlas, which egui rebuilds when a font is added, when the
//! zoom changes and when the atlas is full. A galley from before draws as pieces of other glyphs,
//! so every cache of galleys goes with the atlas (UR-01). egui says nothing of a rebuild, but it
//! empties its own galley cache then: [`AtlasWatch`] asks egui for a tiny probe galley once per
//! pass, and a probe other than the last one means the atlas is new. The atlas's fill ratio does
//! not show a rebuild reliably: the new atlas may have refilled to the same row by the next look.
//!
//! # Where the baseline sits
//!
//! A browser (Blink) rounds a font's ascent and its descent to the pixel each; a line of
//! `line-height: normal` is their sum high, with the baseline at the rounded ascent from its top.
//! egui rounds the sum instead (Inter's 1.21 em), so at 11, 15, 16, 18 and 22 px its row is a pixel
//! taller or shorter than the browser's, and a line centred in a box lands a pixel off (the
//! Viewer's and Trim's titles one lower; measured on the shots). Every text this module lays out is
//! the browser's line: [`normal_line_height`] high, the glyphs at its top ([`top_aligned`]), so the
//! baseline sits at the rounded ascent.
//!
//! A box with its own `line-height` places the line inside it with half the room the font
//! leaves above it, floored to the pixel (Blink's half-leading); egui would round a half pixel
//! down the other way. [`half_leading`] is that room (the side panels' `.sh` labels: 12 px in
//! 16, the line at the box's top, not a pixel below it).

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::FontsView;
use egui::epaint::util::hash;
use egui::text::{LayoutJob, LayoutSection, TextFormat, TextWrapping};
use egui::{Align, Color32, Context, FontId, Galley, Id, Ui};

/// Notices that egui rebuilt its font atlas, for every cache that keeps galleys across frames.
#[derive(Clone, Default)]
pub struct AtlasWatch {
    probe: Option<Arc<Galley>>,
}

impl AtlasWatch {
    /// True on the first call and when the atlas was rebuilt since the last one (also after a
    /// pass without a call: egui drops the galleys a pass did not use). Call once per pass.
    pub fn is_rebuilt(&mut self, ctx: &Context) -> bool {
        let job = LayoutJob::simple_singleline(
            "probe".to_owned(),
            FontId::proportional(10.0),
            Color32::PLACEHOLDER,
        );
        let probe = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        let is_same = self.probe.as_ref().is_some_and(|previous| Arc::ptr_eq(previous, &probe));
        self.probe = Some(probe);
        !is_same
    }
}

#[derive(Clone, Default)]
struct Lines {
    pass: u64,
    used: HashMap<u64, Arc<Galley>>,
    previous: HashMap<u64, Arc<Galley>>,
    atlas: AtlasWatch,
}

fn cache_id() -> Id {
    Id::unique("ui-theme text lines")
}

/// `text` in one line of `font` and `color`, cut with an ellipsis at `width` (`f32::INFINITY`:
/// never cut). The galley's `elided` flag tells the caller to add the full text as a tooltip.
pub fn line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let key = hash((text, &font, color, width.to_bits()));
    cached(ui.ctx(), key, || {
        let mut job = LayoutJob::single_section(text.to_owned(), top_aligned(font, color));
        job.break_on_newline = false;
        if width.is_finite() {
            job.wrap = TextWrapping::truncate_at_width(width);
        }
        job
    })
}

/// `text` in `font` and `color` wrapped at `width` into at most `max_rows` rows (`usize::MAX`:
/// no limit), the last cut with an ellipsis, each row placed at `align` as egui places it (for
/// [`Align::Center`] centred on the galley's x 0). Cached as [`line`](fn@line) is.
pub fn wrapped(
    ui: &Ui,
    text: &str,
    (font, color): (FontId, Color32),
    (width, max_rows, align): (f32, usize, Align),
) -> Arc<Galley> {
    let key = hash((text, &font, color, width.to_bits(), max_rows, align));
    cached(ui.ctx(), key, || {
        let mut job = LayoutJob::single_section(text.to_owned(), top_aligned(font, color));
        job.wrap = TextWrapping { max_width: width, max_rows, ..TextWrapping::default() };
        job.halign = align;
        job
    })
}

/// Words of several fonts, on one baseline; `job` says where they are cut. Cached as
/// [`line`](fn@line) is.
pub fn pieces(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    let key = hash(&job);
    cached_as(ui.ctx(), key, || job, on_one_baseline)
}

/// `font` in `color` with the glyphs at the row's top: the browser's baseline (module doc).
pub fn top_aligned(font: FontId, color: Color32) -> TextFormat {
    TextFormat { valign: Align::TOP, ..TextFormat::simple(font, color) }
}

/// The browser's height of one line of `font` at `line-height: normal`: its ascent and its
/// descent each rounded to the physical pixel (module doc), in points.
pub fn normal_line_height(ctx: &Context, font: &FontId) -> f32 {
    let pixels_per_point = ctx.pixels_per_point();
    ctx.fonts_mut(|fonts| browser_line(fonts, font, pixels_per_point))
}

/// [`normal_line_height`] inside a lock on egui's fonts.
fn browser_line(fonts: &mut FontsView<'_>, font: &FontId, scale: f32) -> f32 {
    let [ascent, descent] = browser_ends(fonts, font, scale);
    ascent + descent
}

/// How far a line of `font` reaches over its baseline and below it.
fn browser_ends(fonts: &mut FontsView<'_>, font: &FontId, scale: f32) -> [f32; 2] {
    let probe = fonts.layout_no_wrap("H".to_owned(), font.clone(), Color32::PLACEHOLDER);
    let Some(glyph) = probe.rows.first().and_then(|placed| placed.row.glyphs.first()) else {
        return [probe.size().y, 0.0];
    };
    let ascent = (glyph.font_ascent * scale).round();
    let descent = ((glyph.font_height - glyph.font_ascent) * scale).round();
    [ascent / scale, descent / scale]
}

/// Each section as high as the browser has it.
fn as_high(job: &mut LayoutJob, fonts: &mut FontsView<'_>, scale: f32) {
    for section in &mut job.sections {
        let height = browser_line(fonts, &section.format.font_id, scale);
        section.format.line_height = Some(height);
    }
}

/// Sections of several fonts, each so high that all of them have the same room below their
/// baseline: egui puts the feet of a row on one line, and what is in a section in its middle.
fn on_one_baseline(job: &mut LayoutJob, fonts: &mut FontsView<'_>, scale: f32) {
    let ends = |section: &LayoutSection| section.format.font_id.clone();
    let ends: Vec<[f32; 2]> =
        job.sections.iter().map(ends).map(|font| browser_ends(fonts, &font, scale)).collect();
    let lowest = ends.iter().map(|[_, descent]| *descent).fold(0.0, f32::max);
    for (section, [ascent, descent]) in job.sections.iter_mut().zip(ends) {
        section.format.line_height = Some(2.0 * lowest + ascent - descent);
        section.format.valign = Align::BOTTOM;
    }
}

/// The room above a line of `galley` in a box `line_height` high (CSS `line-height`): half of
/// what the line leaves, floored to the pixel as the browser floors it (module doc).
pub fn half_leading(line_height: f32, galley: &Galley) -> f32 {
    ((line_height - galley.size().y) / 2.0).floor()
}

/// How far below its top `galley`'s first line has its baseline: where two texts of different sizes
/// in one row stand on one line (a title and a count beside it align on their baselines, not on
/// their boxes' middles).
pub fn baseline(galley: &Galley) -> f32 {
    galley.rows.first().map_or(galley.size().y, |row| {
        row.pos.y + row.row.glyphs.first().map_or(row.row.size.y, |glyph| glyph.pos.y)
    })
}

/// The galley under `key`, laid out from `job` only when the last two passes did not draw it.
fn cached(ctx: &Context, key: u64, job: impl FnOnce() -> LayoutJob) -> Arc<Galley> {
    cached_as(ctx, key, job, as_high)
}

/// [`cached`], with the heights of its sections from `high`.
fn cached_as(
    ctx: &Context,
    key: u64,
    job: impl FnOnce() -> LayoutJob,
    high: impl FnOnce(&mut LayoutJob, &mut FontsView<'_>, f32),
) -> Arc<Galley> {
    let pass = ctx.cumulative_pass_nr();
    // The probe lays out through the context, which `data_mut` holds locked: the watch leaves
    // the cache for the look.
    let new_pass_watch = ctx.data_mut(|data| {
        let lines = data.get_temp_mut_or_default::<Lines>(cache_id());
        (lines.pass != pass).then(|| {
            lines.pass = pass;
            std::mem::take(&mut lines.atlas)
        })
    });
    if let Some(mut atlas) = new_pass_watch {
        let is_rebuilt = atlas.is_rebuilt(ctx);
        ctx.data_mut(|data| {
            let lines = data.get_temp_mut_or_default::<Lines>(cache_id());
            lines.atlas = atlas;
            if is_rebuilt {
                lines.used.clear();
                lines.previous.clear();
            } else {
                lines.previous = std::mem::take(&mut lines.used);
            }
        });
    }
    let found = ctx.data_mut(|data| {
        let lines = data.get_temp_mut_or_default::<Lines>(cache_id());
        let galley = lines.used.get(&key).cloned().or_else(|| lines.previous.remove(&key))?;
        lines.used.insert(key, Arc::clone(&galley));
        Some(galley)
    });
    if let Some(galley) = found {
        return galley;
    }
    let pixels_per_point = ctx.pixels_per_point();
    let galley = ctx.fonts_mut(|fonts| {
        let mut job = job();
        high(&mut job, fonts, pixels_per_point);
        fonts.layout_job(job)
    });
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Lines>(cache_id()).used.insert(key, Arc::clone(&galley));
    });
    galley
}

/// The galleys the cache holds now, for the memory walkthroughs.
pub fn cached_lines(ctx: &Context) -> usize {
    ctx.data_mut(|data| {
        let lines = data.get_temp_mut_or_default::<Lines>(cache_id());
        lines.used.len() + lines.previous.len()
    })
}

/// The height `rows` lines of `font` take once laid out. A galley rounds each row's height, so a
/// sum of row heights misses what a label takes by a fraction per row.
pub fn rows_height(ctx: &Context, font: &FontId, rows: usize) -> f32 {
    let text = vec!["M"; rows.max(1)].join("\n");
    let job = LayoutJob::simple(text, font.clone(), Color32::PLACEHOLDER, f32::INFINITY);
    ctx.fonts_mut(|fonts| fonts.layout_job(job)).rect.height()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::{Color32, Context, FontDefinitions, FontFamily, FontId, RawInput};

    use egui::Align;

    use super::{AtlasWatch, cached_lines, line};
    use crate::theme::fonts::TextWeight;

    fn pass(ctx: &Context, draw: impl FnMut(&mut egui::Ui)) {
        let mut output = ctx.run_ui(RawInput::default(), draw);
        // No renderer takes the font atlas here.
        output.textures_delta.clear();
    }

    #[test]
    fn a_line_drawn_again_is_the_same_galley_and_another_width_is_another_line() {
        let ctx = Context::default();
        let font = FontId::proportional(14.0);
        let mut drawn = Vec::new();
        for width in [80.0, 80.0, 120.0] {
            pass(&ctx, |ui| {
                drawn.push(line(ui, "Counter-Strike 2", font.clone(), Color32::WHITE, width));
            });
        }
        assert!(Arc::ptr_eq(&drawn[0], &drawn[1]), "the second pass reuses the galley");
        assert!(!Arc::ptr_eq(&drawn[1], &drawn[2]), "another width is another line");
        for _ in 0..2 {
            pass(&ctx, |ui| drop(line(ui, "Settings", font.clone(), Color32::WHITE, 80.0)));
        }
        assert_eq!(cached_lines(&ctx), 1, "lines not drawn for two passes left");
    }

    #[test]
    fn a_new_atlas_lays_the_line_out_again() {
        let ctx = Context::default();
        let font = FontId::proportional(14.0);
        let mut drawn = Vec::new();
        for step in 0..3 {
            if step == 2 {
                // egui rebuilds its fonts and atlas for the new zoom.
                ctx.set_zoom_factor(1.5);
            }
            pass(&ctx, |ui| {
                drawn.push(line(ui, "Apex Legends", font.clone(), Color32::WHITE, 80.0));
            });
        }
        assert!(Arc::ptr_eq(&drawn[0], &drawn[1]), "the same atlas keeps the galley");
        assert!(!Arc::ptr_eq(&drawn[1], &drawn[2]), "a new atlas lays it out again");
    }

    /// egui starts a fresh atlas (new font definitions, as at start). The same text fills it to
    /// the same row before the cache looks again, so the fill ratio cannot tell; the watch does.
    #[test]
    fn the_watch_sees_an_atlas_rebuilt_to_the_same_fill() {
        let ctx = Context::default();
        let mut watch = AtlasWatch::default();
        let mut rebuilt = Vec::new();
        for step in 0..3 {
            if step == 2 {
                let mut fonts = FontDefinitions::default();
                fonts.families.insert(FontFamily::Name("extra".into()), vec!["Hack".to_owned()]);
                ctx.set_fonts(fonts);
            }
            pass(&ctx, |ui| {
                ui.label("Valorant · 12 clips");
                rebuilt.push(watch.is_rebuilt(ui.ctx()));
            });
        }
        assert_eq!(rebuilt, [true, false, true], "first look, steady pass, new atlas");
    }

    /// The browser's line (module doc): Inter's ascent and descent rounded each, so a line is
    /// 14, 15, 16, 17, 19, 20, 21, 26 and 29 px high at 11 to 24 px (egui's own rows: 13, 15,
    /// 16, 17, 18, 19, 22, 27, 29), with the baseline at the rounded ascent from its top.
    #[test]
    fn a_line_is_the_browsers_line_with_its_baseline_at_the_rounded_ascent() {
        let ctx = Context::default();
        ctx.set_fonts(crate::theme::fonts::definitions());
        pass(&ctx, |_| {});
        let sizes = [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 22.0, 24.0];
        let browser = [14.0, 15.0, 16.0, 17.0, 19.0, 20.0, 21.0, 26.0, 29.0];
        for (size, height) in sizes.into_iter().zip(browser) {
            for weight in [TextWeight::Regular, TextWeight::Semibold, TextWeight::Bold] {
                let font = FontId::new(size, crate::theme::fonts::family(weight));
                let mut placed = None;
                pass(&ctx, |ui| {
                    let galley = line(ui, "Hg", font.clone(), Color32::WHITE, f32::INFINITY);
                    let glyph = &galley.rows[0].row.glyphs[0];
                    let normal = super::normal_line_height(ui.ctx(), &font);
                    placed = Some((glyph.pos.y, glyph.font_face_ascent, galley.size().y, normal));
                });
                let (baseline, ascent, galley, normal) = placed.expect("one pass");
                assert_eq!(baseline, ascent.round(), "{size} px {weight:?}: the baseline");
                assert_eq!((galley, normal), (height, height), "{size} px {weight:?}: the line");
            }
        }
        let mut wrapped = (0.0, 0.0, 0, 0.0);
        pass(&ctx, |ui| {
            let font = (FontId::new(22.0, FontFamily::Proportional), Color32::WHITE);
            let galley = super::wrapped(ui, "Recording a clip", font, (100.0, 2, Align::Center));
            let glyph = &galley.rows[0].row.glyphs[0];
            let rows = (galley.rows.len(), galley.size().y);
            wrapped = (glyph.pos.y, glyph.font_face_ascent.round(), rows.0, rows.1);
        });
        assert_eq!(wrapped.0, wrapped.1, "wrapped text too");
        assert_eq!((wrapped.2, wrapped.3), (2, 52.0), "two browser lines at 100 wide");
    }
}
