//! The rows of the move's window (`super::move_window`) and the lines of its card
//! (`super::move_card`), on one column for signs and one for words:
//!
//! - **The columns**: a sign [`tokens::ICON`] square at the row's inset, its words [`TEXT`] after the
//!   sign's left edge, and the controls ending at the inset on the right. [`boxed`] has them in a
//!   box of one height, [`line()`] without one; there words without a sign begin at the inset.
//! - **A path** that is too long is cut in its middle, between its folders ([`fit`]): the drive and
//!   the last folder say where it is. Whatever is cut has the whole as its tooltip.

use std::sync::Arc;

use egui::accesskit::Role;
use egui::text::LayoutJob;
use egui::{
    Align, Color32, FontId, Galley, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::{self, tokens, tokens::TypeRole};

use super::super::moving::view::{Line, Tone};

/// From a sign's left edge to its words.
pub const TEXT: f32 = tokens::ICON + tokens::SPACE_S;
/// A box's inset at its sides.
pub const INSET: f32 = tokens::SPACE_M;
/// Over and under a control in a box (our own): the window shows whole in the smallest one the app
/// allows.
const PAD_Y: f32 = 6.0;
/// A box's height.
pub const BOX: f32 = tokens::ROW_CONTROL + 2.0 * PAD_Y;
/// The most lines of a sentence in a box.
const BOX_LINES: usize = 2;

/// A label's ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Strong,
    Quiet,
    Warning,
}

impl Ink {
    fn of(self, ui: &Ui) -> Color32 {
        let palette = theme::palette(ui.ctx());
        match self {
            Self::Strong => palette.text_primary,
            Self::Quiet => palette.text_secondary,
            Self::Warning => palette.warning,
        }
    }
}

/// The sign of a `tone` and its ink; a quiet line has none.
fn sign(ui: &Ui, tone: Tone) -> (Option<Icon>, Color32) {
    let palette = theme::palette(ui.ctx());
    match tone {
        Tone::Quiet => (None, palette.text_secondary),
        Tone::Warning => (Some(icons::WARNING), palette.warning),
    }
}

/// One box as wide as `ui` allows: `icon` in its ink, what `words` draws on the text column, and
/// what `controls` lays out from the right end.
fn boxed<R>(
    ui: &mut Ui,
    (icon, ink): (Icon, Color32),
    words: impl FnOnce(&mut Ui),
    controls: impl FnOnce(&mut Ui) -> R,
) -> R {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BOX), Sense::hover());
    let line = Stroke::new(1.0, palette.line);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.panel, line, StrokeKind::Inside);
    let inner = rect.shrink2(vec2(INSET, PAD_Y));
    let center = pos2(inner.left() + tokens::ICON / 2.0, inner.center().y);
    ui_widgets::glyph::paint(ui, icon, center, tokens::ICON, ink);
    let right = Layout::right_to_left(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(right));
    child.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let answer = controls(&mut child);
    let used = child.min_rect().width();
    let end = if used > 0.0 { inner.right() - used - tokens::SPACE_M } else { inner.right() };
    let left = inner.left() + TEXT;
    let room = Rect::from_min_max(pos2(left, inner.top()), pos2(end.max(left), inner.bottom()));
    let from = Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(room).layout(from));
    child.spacing_mut().item_spacing.x = tokens::SPACE_S;
    words(&mut child);
    answer
}

/// A place in a box: its icon, its name or path, and a quiet word about it, which keeps its room.
pub fn place<R>(
    ui: &mut Ui,
    (icon, name, about): (Icon, &str, &str),
    controls: impl FnOnce(&mut Ui) -> R,
) -> R {
    let ink = Ink::Quiet.of(ui);
    let said = |ui: &mut Ui| {
        let font = TypeRole::Body.font();
        let after = text::line(ui, about, font.clone(), ink, f32::INFINITY);
        let kept = if about.is_empty() { 0.0 } else { after.size().x + tokens::SPACE_S };
        let room = (ui.available_width() - kept).max(0.0);
        words_in(ui, name, (TypeRole::Label.font(), Ink::Strong), room);
        if !about.is_empty() {
            words(ui, about, (font, Ink::Quiet));
        }
    };
    boxed(ui, (icon, ink), said, controls)
}

/// A sentence in a box, of at most [`BOX_LINES`] lines.
pub fn message<R>(
    ui: &mut Ui,
    (said, tone): (&str, Tone),
    controls: impl FnOnce(&mut Ui) -> R,
) -> R {
    let (icon, ink) = sign(ui, tone);
    let sentence = |ui: &mut Ui| {
        let room = (ui.available_width().max(1.0), BOX_LINES, Align::LEFT);
        let galley = text::wrapped(ui, said, (TypeRole::Body.font(), ink), room);
        label(ui, said, galley, ink);
    };
    boxed(ui, (icon.unwrap_or(icons::INFO), ink), sentence, controls)
}

/// `said` as a label of one line, cut to the room `ui` has.
pub fn words(ui: &mut Ui, said: &str, style: (FontId, Ink)) -> Response {
    let room = ui.available_width().max(0.0);
    words_in(ui, said, style, room)
}

fn words_in(ui: &mut Ui, said: &str, (font, ink): (FontId, Ink), room: f32) -> Response {
    let ink = ink.of(ui);
    let (galley, is_cut) = fit(ui, said, (font, ink), room);
    let is_shorter = is_cut && !galley.elided;
    let response = label(ui, said, galley, ink);
    if is_shorter { response.on_hover_text(said) } else { response }
}

/// Places `galley`, which shows `said`; what the galley cut is the tooltip.
fn label(ui: &mut Ui, said: &str, galley: Arc<Galley>, ink: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    let is_cut = galley.elided;
    ui.painter().galley(rect.min, galley, ink);
    if is_cut { response.on_hover_text(said) } else { response }
}

/// What the card says of a move, of as many lines as it needs, and quieter what follows; behind the
/// sign of its tone, if that has one.
pub fn line(ui: &mut Ui, own: &Line) {
    let palette = theme::palette(ui.ctx());
    let (icon, ink) = sign(ui, own.tone);
    let left = if icon.is_some() { TEXT } else { 0.0 };
    let font = TypeRole::Body.font();
    let first = if icon.is_some() { palette.text_primary } else { ink };
    let mut job = LayoutJob::default();
    job.wrap.max_width = (ui.available_width() - left).max(1.0);
    job.append(&own.words, 0.0, text::top_aligned(font.clone(), first));
    if !own.more.is_empty() {
        job.append(" ", 0.0, text::top_aligned(font.clone(), first));
        job.append(&own.more, 0.0, text::top_aligned(font, palette.text_secondary));
    }
    let said = job.text.clone();
    let galley = text::pieces(ui, job);
    let line = galley.rows.first().map_or(galley.size().y, |row| row.height());
    let size = vec2(ui.available_width(), galley.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    if let Some(icon) = icon {
        let center = pos2(rect.left() + tokens::ICON / 2.0, rect.top() + line / 2.0);
        ui_widgets::glyph::paint(ui, icon, center, tokens::ICON, ink);
    }
    ui.painter().galley(pos2(rect.left() + left, rect.top()), galley, first);
    if let Some(which) = &own.which {
        response.on_hover_text(which);
    }
}

/// `said` in one line of at most `room`, a path cut in its middle (module doc); whether it is cut.
pub fn fit(ui: &Ui, said: &str, (font, ink): (FontId, Color32), room: f32) -> (Arc<Galley>, bool) {
    let whole = text::line(ui, said, font.clone(), ink, room);
    if !whole.elided {
        return (whole, false);
    }
    let mut shortest = whole;
    for shorter in shorter(said) {
        shortest = text::line(ui, &shorter, font.clone(), ink, room);
        if !shortest.elided {
            break;
        }
    }
    (shortest, true)
}

/// `path` with ever fewer of its folders, the last one always there; none for words that are no
/// path.
fn shorter(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('\\').filter(|part| !part.is_empty()).collect();
    let [first, .., last] = parts.as_slice() else { return Vec::new() };
    let root = if path.starts_with(r"\\") { r"\\" } else { "" };
    let kept = (1..parts.len() - 1).rev();
    let cut = kept.map(|kept| {
        let end = parts[parts.len() - kept..].join(r"\");
        format!("{root}{first}\\\u{2026}\\{end}")
    });
    cut.chain([format!("\u{2026}\\{last}")]).collect()
}

#[cfg(test)]
mod tests {
    use super::shorter;

    #[test]
    fn a_path_loses_the_folders_in_its_middle_first() {
        let cut = [r"L:\…\2026\nas-clips", r"L:\…\nas-clips", r"…\nas-clips"];
        assert_eq!(shorter(r"L:\Videos\2026\nas-clips"), cut);
        assert_eq!(shorter(r"\\nas\media\clips"), [r"\\nas\…\clips", r"…\clips"]);
        assert_eq!(shorter(r"D:\"), [""; 0]);
        assert_eq!(shorter("Private Cloud"), [""; 0]);
    }
}
