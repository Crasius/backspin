//! An add-on's small picture on a card with its words beside it, on the pills' dark ground; and the
//! sets of small pictures after a match's words (what was built in it).

use std::path::{Path, PathBuf};

use egui::{
    Color32, ColorImage, Context, CornerRadius, Id, Pos2, Rect, Role, Sense, TextureHandle, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use image::{ImageFormat, ImageReader, Limits};
use ui_theme::theme::tokens::{self, TypeRole};

use super::{INSET, PILL_ALPHA, PILL_PAD, white};

/// The picture's side (our own): large enough to tell a face on the smallest card.
pub(in crate::ui) const SIDE: f32 = 32.0;
/// A set's picture's side, the room between two and the room between sets (our own numbers).
const PIECE: f32 = 24.0;
const PIECES_GAP: f32 = 2.0;
const SETS_GAP: f32 = tokens::GAP_10;
/// The largest picture read, a side in pixels (our own bound; champions' are 128).
const LARGEST: u32 = 512;

/// Paints the picture `file` at `at` inside `frame` with `words`; its rect. Without a picture
/// that reads, the words stand alone.
pub(super) fn paint(ui: &Ui, (frame, at): (Rect, Pos2), (file, words): (&Path, &str)) -> Rect {
    let picture = texture(ui.ctx(), file);
    let lead = if picture.is_some() { SIDE } else { 0.0 };
    let room = (frame.right() - at.x - INSET - 2.0 * PILL_PAD - lead).max(0.0);
    let galley = ui_theme::text::line(ui, words, TypeRole::Small.font(), white(), room);
    let rect = Rect::from_min_size(at, vec2(lead + galley.size().x + 2.0 * PILL_PAD, SIDE));
    let radius = CornerRadius::same(tokens::RADIUS_CONTROL);
    let painter = ui.painter_at(frame);
    painter.rect_filled(rect, radius, Color32::from_black_alpha(PILL_ALPHA));
    if let Some(picture) = picture {
        let side = Rect::from_min_size(at, vec2(SIDE, SIDE));
        egui::Image::new(&picture).corner_radius(radius).paint_at(ui, side);
    }
    let text_at = pos2(at.x + lead + PILL_PAD, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_at, galley, white());
    rect
}

/// Paints the sets of small pictures from `left` on in `rect`, as many as fit whole; where they end.
/// They stand on a dark ground of their own: augments are drawn white for one.
pub(in crate::ui) fn sets(
    ui: &Ui,
    rect: Rect,
    (id, mut left): (Id, f32),
    sets: &[Vec<(PathBuf, String)>],
) -> f32 {
    let mut number = 0_usize;
    for set in sets {
        let set: Vec<_> =
            set.iter().filter_map(|(file, name)| Some((texture(ui.ctx(), file)?, name))).collect();
        if left + set_width(set.len()) > rect.right() {
            break;
        }
        for (picture, name) in &set {
            let at = pos2(left, rect.center().y - PIECE / 2.0);
            let at = Rect::from_min_size(at, Vec2::splat(PIECE));
            let response = ui.interact(at, id.with(("piece", number)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name.as_str()));
            response.on_hover_text(name.as_str());
            let ground = Color32::from_black_alpha(PILL_ALPHA);
            ui.painter().rect_filled(at, tokens::RADIUS_TILE, ground);
            egui::Image::new(picture).corner_radius(tokens::RADIUS_TILE).paint_at(ui, at);
            left = at.right() + PIECES_GAP;
            number += 1;
        }
        if !set.is_empty() {
            left += SETS_GAP - PIECES_GAP;
        }
    }
    left
}

/// The room [`sets`] takes for a set of `count` pictures.
#[expect(clippy::cast_precision_loss, reason = "a match has a few pictures")]
pub(in crate::ui) fn set_width(count: usize) -> f32 {
    count as f32 * (PIECE + PIECES_GAP)
}

/// The texture of `file`, read once: a few kilobytes, one for each picture on the wall.
pub fn texture(ctx: &Context, file: &Path) -> Option<TextureHandle> {
    let id = Id::unique(("library portrait", file));
    if let Some(known) = ctx.data(|data| data.get_temp::<Option<TextureHandle>>(id)) {
        return known;
    }
    let image = read(file);
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    let texture = image.map(|image| ctx.load_texture(file.display().to_string(), image, options));
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

fn read(file: &Path) -> Option<ColorImage> {
    let mut reader = ImageReader::open(file).ok()?;
    reader.set_format(ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_small_png_is_read() {
        let file = std::env::temp_dir().join(format!("bsp-portrait-{}.png", std::process::id()));
        image::RgbaImage::new(128, 128).save(&file).unwrap();
        assert_eq!(read(&file).unwrap().size, [128, 128]);
        image::RgbaImage::new(LARGEST + 1, 8).save(&file).unwrap();
        assert!(read(&file).is_none());
        std::fs::write(&file, "no picture").unwrap();
        assert!(read(&file).is_none());
        std::fs::remove_file(file).unwrap();
    }
}
