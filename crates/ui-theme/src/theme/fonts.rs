//! Fonts, all embedded, so layout and tests are the same on every machine; the one exception is the
//! system faces below. The embedded ones (rule `ui`, Theme and widgets; the face is Inter):
//!
//! - Inter 4.1 (SIL OFL 1.1, `assets/fonts/Inter-OFL.txt`), one variable font instanced at the four
//!   weights the app draws, 400, 500, 600 and 700, through egui's variation coordinates, so one
//!   file serves all four. `assets/fonts/build.py` cuts it from the official release: the
//!   optical-size axis pinned at 14 (what Inter's web font serves) and the weight axis limited to
//!   400..700.
//! - Inter's tabular figures as a 5 KB derived face (`InterTabularDigits-Variable.ttf`, the same
//!   script, same licence) in front of Inter in every text family. Every digit in the app has one
//!   width (times, counts and sizes never jitter), and egui applies no OpenType features. A few
//!   controls keep proportional figures (the segmented control's buttons): [`proportional_figures`]
//!   is Inter's own chain without the tabular face for those.
//! - egui's bundled faces behind Inter: Ubuntu Light for the glyphs Inter lacks, and the
//!   monochrome emoji faces (`monochrome_emoji_fonts`), since clip and game names carry emoji.
//!
//! - **System faces** ([`system_face`]): the input overlay's cap labels can be set in a face of
//!   Windows' own (Bahnschrift, Segoe UI). Such a face is read from the PC's font folder the first
//!   time a look asks for it and never shipped; where it is missing the caller draws in Inter. The
//!   app's own text never uses one.
//!
//! Icons are no font: they are drawings of their own ([`super::icons`]).

use std::sync::Arc;

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily, VariationCoords};
use egui::{FontData, FontDefinitions, FontFamily, FontId, FontTweak};

const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Variable.ttf");
const INTER_DIGITS: &[u8] = include_bytes!("../../assets/fonts/InterTabularDigits-Variable.ttf");

/// The app's text weights ([`super::tokens::TypeRole`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWeight {
    /// 400.
    Regular,
    /// 500: controls, row labels, chips.
    Medium,
    /// 600: titles, headings, section labels, the chosen segment.
    Semibold,
    /// 700: the Settings page title and the game banner.
    Bold,
}

impl TextWeight {
    pub const ALL: [Self; 4] = [Self::Regular, Self::Medium, Self::Semibold, Self::Bold];

    fn wght(self) -> f32 {
        match self {
            Self::Regular => 400.0,
            Self::Medium => 500.0,
            Self::Semibold => 600.0,
            Self::Bold => 700.0,
        }
    }

    /// The weight a step lighter, which dark words on the light inverse fill take: egui's dark-mode
    /// text coverage (`2c - c²`) thickens every glyph, which light words on the dark grounds need
    /// to read as a browser draws them, but which makes dark words on light a weight heavier than a
    /// browser's (the Save button's 600: +17 % ink, measured on the shots). The words keep the room
    /// of their own weight.
    #[must_use]
    pub const fn lighter(self) -> Self {
        match self {
            Self::Regular | Self::Medium => Self::Regular,
            Self::Semibold => Self::Medium,
            Self::Bold => Self::Semibold,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Medium => "medium",
            Self::Semibold => "semibold",
            Self::Bold => "bold",
        }
    }
}

/// The text family of `weight`; regular is egui's proportional family.
pub fn family(weight: TextWeight) -> FontFamily {
    match weight {
        TextWeight::Regular => FontFamily::Proportional,
        other => FontFamily::Name(other.name().into()),
    }
}

/// Every family that draws text with tabular figures.
pub fn text_families() -> [FontFamily; 4] {
    TextWeight::ALL.map(family)
}

/// The family of `weight` with Inter's proportional figures (module doc).
pub fn proportional_figures(weight: TextWeight) -> FontFamily {
    FontFamily::Name(format!("{} proportional figures", weight.name()).into())
}

/// Installs the app's fonts. Call once at start; egui rebuilds the atlas on the next frame.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

/// The app's fonts and family chains.
pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for weight in TextWeight::ALL {
        let inter = format!("inter-{}", weight.name());
        let digits = format!("inter-digits-{}", weight.name());
        fonts.font_data.insert(inter.clone(), Arc::new(instance(INTER, weight)));
        // Timers and clip counts use the same fixed-width digits at many offsets.
        // Keep one bitmap per digit and size in the atlas. Advances stay tabular.
        let mut figures = instance(INTER_DIGITS, weight);
        figures.tweak.subpixel_binning = Some(false);
        fonts.font_data.insert(digits.clone(), Arc::new(figures));
        let proportional = std::iter::once(inter.clone()).chain(fallback.iter().cloned()).collect();
        fonts.families.insert(proportional_figures(weight), proportional);
        let chain = [digits, inter].into_iter().chain(fallback.iter().cloned()).collect();
        fonts.families.insert(family(weight), chain);
    }
    fonts
}

/// The variable font `bytes` at `weight`.
fn instance(bytes: &'static [u8], weight: TextWeight) -> FontData {
    let coords = VariationCoords::new([(b"wght", weight.wght())]);
    FontData::from_static(bytes).tweak(FontTweak { coords, ..FontTweak::default() })
}

/// A face of this PC's own font folder, once egui has it (module doc, System faces).
#[derive(Clone)]
struct SystemFace(Option<(u64, FontFamily)>);

/// The family of the file `file` of Windows' font folder at the weight `weight` of its weight
/// axis; `None` where the PC has no such file, and in the frame that reads it (egui takes a new
/// font with the next frame, which this asks for). The caller draws in Inter then.
pub fn system_face(ctx: &egui::Context, file: &'static str, weight: u16) -> Option<FontFamily> {
    let id = egui::Id::unique(("system face", file, weight));
    let known = ctx.data(|data| data.get_temp::<SystemFace>(id));
    let face = known.unwrap_or_else(|| {
        let face = SystemFace(read_system_face(ctx, file, weight));
        ctx.data_mut(|data| data.insert_temp(id, face.clone()));
        if face.0.is_some() {
            ctx.request_repaint();
        }
        face
    });
    let (added, family) = face.0?;
    (ctx.cumulative_pass_nr() > added).then_some(family)
}

/// Reads `file` from the font folder and hands it to egui under a family of its own; the pass
/// that did, and the family.
fn read_system_face(ctx: &egui::Context, file: &str, weight: u16) -> Option<(u64, FontFamily)> {
    let folder = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    let bytes = std::fs::read(folder.join(file)).ok()?;
    let name = format!("{file} {weight}");
    let family = FontFamily::Name(name.as_str().into());
    let coords = VariationCoords::new([(b"wght", f32::from(weight))]);
    let data = FontData::from_owned(bytes).tweak(FontTweak { coords, ..FontTweak::default() });
    let into = InsertFontFamily { family: family.clone(), priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new(&name, data, vec![into]));
    Some((ctx.cumulative_pass_nr(), family))
}

/// The height, from a row's top, of the optical centre of `font`'s capitals: text in pills and
/// key caps centres on it rather than on the line box (UL-16).
pub fn optical_center(painter: &egui::Painter, font: &FontId) -> f32 {
    let probe = painter.layout_no_wrap("H".to_owned(), font.clone(), egui::Color32::WHITE);
    let glyph =
        probe.rows.first().and_then(|placed| Some((placed.pos.y, placed.row.glyphs.first()?)));
    match glyph {
        Some((row_top, glyph)) if glyph.uv_rect.size.y > 0.0 => {
            let baseline = row_top + glyph.pos.y;
            (baseline + glyph.uv_rect.offset.y).midpoint(baseline)
        }
        _ => probe.size().y / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, FontId, RawInput};

    use super::{TextWeight, definitions, family, proportional_figures, text_families};

    fn ctx() -> Context {
        let ctx = Context::default();
        ctx.set_fonts(definitions());
        let mut probe = ctx.run_ui(RawInput::default(), |_| {});
        // No renderer takes the font atlas.
        probe.textures_delta.clear();
        ctx
    }

    fn width(ctx: &Context, font: &FontId, glyph: char) -> f32 {
        ctx.fonts_mut(|fonts| fonts.glyph_width(font, glyph))
    }

    #[test]
    fn every_text_family_draws_digits_of_one_width() {
        let ctx = ctx();
        for family in text_families() {
            let font = FontId::new(20.0, family.clone());
            let widths: Vec<f32> = "0123456789".chars().map(|d| width(&ctx, &font, d)).collect();
            assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01), "{family:?}: {widths:?}");
        }
    }

    #[test]
    fn the_proportional_families_draw_a_one_narrower_than_a_zero_and_paint_the_symbols() {
        let ctx = ctx();
        ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
        for weight in TextWeight::ALL {
            let font = FontId::new(12.0, proportional_figures(weight));
            let (one, zero) = (width(&ctx, &font, '1'), width(&ctx, &font, '0'));
            assert!(one < zero - 0.5, "{weight:?}: 1 is {one}, 0 is {zero}");
            let tabular = width(&ctx, &FontId::new(12.0, family(weight)), '1');
            assert!(one < tabular, "{weight:?}: narrower than the tabular 1 ({tabular})");
        }
        let mut painted = ctx.run_ui(RawInput::default(), |ui| {
            for weight in TextWeight::ALL {
                let font = FontId::new(12.0, proportional_figures(weight));
                ui.label(egui::RichText::new("0.25\u{d7} 192 kbps \u{1f525}").font(font));
            }
        });
        painted.textures_delta.clear();
    }

    #[test]
    fn the_four_weights_are_four_instances_of_inter() {
        let ctx = ctx();
        let widths: Vec<f32> = TextWeight::ALL
            .iter()
            .map(|&weight| width(&ctx, &FontId::new(20.0, family(weight)), 'W'))
            .collect();
        assert!(widths.windows(2).all(|pair| pair[1] > pair[0]), "heavier is wider: {widths:?}");
    }

    #[test]
    fn an_emoji_name_paints_in_every_text_family() {
        let ctx = ctx();
        ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
        let mut painted = ctx.run_ui(RawInput::default(), |ui| {
            for family in text_families() {
                let font = FontId::new(15.0, family);
                ui.label(egui::RichText::new("Ace clutch \u{1f525}\u{2728} \u{2764}").font(font));
            }
        });
        painted.textures_delta.clear();
    }
}
