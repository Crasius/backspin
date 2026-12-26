//! What the clips use on a storage add-on's targets, drawn by the host at the top of the add-on's
//! page (`super::page`), so every add-on with the `target` capability has it without code of its
//! own. The figures are what Backspin put there, by the sizes the clips' copies recorded
//! (`bsp_store::library::view::storage_by_target`); nothing asks the add-on or the target.
//!
//! - **One line per target** of the add-on, the largest first: its label, then the clips there
//!   and their size and, where some of them have no video on this PC, how many live only there
//!   and the room that saves on this disk. A part that is zero is left out.
//! - **No copies yet**: one quiet line, "No clips stored here yet.", so the page says where its
//!   figures will stand.
//! - **The words are built when the library changes** ([`Figures::follow`], from the app's
//!   `after_library`), never per frame (RS-PERF-01, UR-02): when its number of clips changes and
//!   each time its work (a scan, a read of a clip) settles, since a copy made or a video gone
//!   changes no count. A line too long for the page is cut with an ellipsis and says the whole
//!   as its tooltip.

use bsp_i18n::{Text, t, text};
use bsp_model::addon::AddonId;
use bsp_store::library::view::{KindUsage, TargetUsage, storage_by_target};
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_library::Library;
use ui_theme::text;
use ui_theme::theme::{self, tokens::TypeRole};
use ui_widgets::layout::page as frame;

/// What the page says when the add-on holds no copy.
pub const NONE_YET: Text = text!("stored.none");
/// Between two targets' lines.
const LINE_GAP: f32 = ui_theme::theme::tokens::SPACE_XS;
/// Between a line's label and its figures.
const LABEL_GAP: f32 = ui_theme::theme::tokens::SPACE_S;
/// The most of a line's width its label takes while the figures need room.
const LABEL_SHARE: f32 = 0.5;

/// One target's line (module doc), its words built once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub addon: AddonId,
    /// The target's label.
    pub label: String,
    /// "42 clips, 12.4 GB; 18 only there, saving 6.1 GB on this PC".
    pub figures: String,
    /// The whole line, for screen readers and the tooltip of a cut line.
    pub said: String,
}

/// Every target's line, and what they were built from (module doc).
#[derive(Default)]
pub struct Figures {
    lines: Vec<Stored>,
    /// The library's number of clips the lines were built from.
    count: Option<usize>,
    /// Whether the library had work running last pass.
    busy: bool,
}

impl Figures {
    /// Builds the lines again when `library` changed (module doc).
    pub fn follow(&mut self, library: &Library) {
        let busy = library.is_busy();
        let settled = std::mem::replace(&mut self.busy, busy) && !busy;
        let count = library.entries().len();
        if library.is_loading() || (self.count == Some(count) && !settled) {
            return;
        }
        self.count = Some(count);
        let usage = storage_by_target(library.entries(), |entry| library.is_here(entry.id));
        self.lines = lines(usage);
    }

    /// In another language the figures are written again with the next [`Self::follow`].
    pub fn say_again(&mut self) {
        self.count = None;
    }

    pub fn lines(&self) -> &[Stored] {
        &self.lines
    }
}

/// The lines of `usage`, in its order (largest first).
fn lines(usage: Vec<TargetUsage>) -> Vec<Stored> {
    usage
        .into_iter()
        .map(|place| {
            let figures = figures(place.stored, place.only_there);
            let said = format!("{}: {figures}", place.label);
            Stored { addon: place.addon, label: place.label, figures, said }
        })
        .collect()
}

/// "42 clips, 12.4 GB", and "; 18 only there, saving 6.1 GB on this PC" where some are.
fn figures(stored: KindUsage, only_there: KindUsage) -> String {
    let (count, size) = (stored.count, stored.bytes.to_string());
    if only_there.count == 0 {
        return t!("stored.clips", count, size);
    }
    let (alone, saved) = (only_there.count, only_there.bytes.to_string());
    t!("stored.clips_alone", count, size, alone, saved)
}

/// Draws the lines of `addon` from `stored` at the top of `rect`, the page's body, in the
/// settings page frame's padding (`ui_widgets::layout::page`); the rect under them, where the
/// add-on's view goes with its own padding.
pub fn show(ui: &mut Ui, rect: Rect, stored: &[Stored], addon: &str) -> Rect {
    let palette = theme::palette(ui.ctx());
    let left = rect.left() + f32::from(frame::PAD_SIDE);
    let room = (rect.width() - 2.0 * f32::from(frame::PAD_SIDE)).max(0.0);
    let height = text::normal_line_height(ui.ctx(), &TypeRole::Label.font());
    let mut top = rect.top() + f32::from(frame::PAD_TOP);
    let mut any = false;
    let here = stored.iter().filter(|line| line.addon.as_str() == addon);
    for (index, line) in here.enumerate() {
        if any {
            top += LINE_GAP;
        }
        any = true;
        let band = Rect::from_min_size(pos2(left, top), vec2(room, height));
        let (primary, secondary) = (palette.text_primary, palette.text_secondary);
        let label =
            text::line(ui, &line.label, TypeRole::Label.font(), primary, room * LABEL_SHARE);
        let after_label = (room - label.size().x - LABEL_GAP).max(0.0);
        let figures = text::line(ui, &line.figures, TypeRole::Body.font(), secondary, after_label);
        let is_cut = label.elided || figures.elided;
        let response = ui.interact(band, Id::unique("stored").with((addon, index)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &line.said));
        let middle = band.center().y;
        let figures_at =
            pos2(band.left() + label.size().x + LABEL_GAP, middle - figures.size().y / 2.0);
        ui.painter().galley(pos2(band.left(), middle - label.size().y / 2.0), label, primary);
        ui.painter().galley(figures_at, figures, secondary);
        if is_cut {
            response.on_hover_text(&line.said);
        }
        top += height;
    }
    if !any {
        let band = Rect::from_min_size(pos2(left, top), vec2(room, height));
        let words =
            text::line(ui, NONE_YET.get(), TypeRole::Body.font(), palette.text_secondary, room);
        let response = ui.interact(band, Id::unique("stored none"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, NONE_YET.get()));
        let at = pos2(band.left(), band.center().y - words.size().y / 2.0);
        ui.painter().galley(at, words, palette.text_secondary);
        top += height;
    }
    Rect::from_min_max(pos2(rect.left(), top), rect.max)
}

#[cfg(test)]
mod tests {
    use bsp_model::units::ByteSize;

    use super::*;

    #[test]
    fn a_line_says_what_is_there_and_only_what_lives_only_there_when_some_does() {
        let usage = |count, bytes| KindUsage { count, bytes: ByteSize::from_bytes(bytes) };
        assert_eq!(figures(usage(1, 300_000_000), KindUsage::default()), "1 clip, 300\u{a0}MB");
        assert_eq!(
            figures(usage(42, 12_400_000_000), usage(18, 6_100_000_000)),
            "42 clips, 12.4\u{a0}GB; 18 only there, saving 6.1\u{a0}GB on this PC"
        );
    }
}
