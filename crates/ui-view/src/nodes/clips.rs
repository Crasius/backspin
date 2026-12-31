//! The app's own pictures of clips in a view ([`Kind::Clips`]): bare ones side by side. One as large as its
//! room stands for a [`Kind::Player`] that nobody steers.
//!
//! - **Each is a clip to the page** as whatever an add-on makes one is ([`Parts::touched`]).
//! - **A clip that is gone is passed over**; the add-on hears of it and shows its view again.
//! - **Only what is seen is drawn**, with a line above it and one below, for the keyboard to go on to.
//!
//! [`Kind::Clips`]: backspin_contract::view::Kind::Clips
//! [`Kind::Player`]: backspin_contract::view::Kind::Player
//! [`Parts::touched`]: crate::Parts::touched

pub(crate) mod order;

use std::ops::Range;

use backspin_contract::clip::ClipId;
use backspin_contract::view::Picture;
use bsp_view::Id;
use egui::accesskit::Role;
use egui::{Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::theme::{Palette, icons, tokens};
use ui_widgets::{focus, glyph};

use super::words;
use crate::painter::Hand;
use crate::parts::Own;
use crate::stage::{eid, hands};

/// The least width of a clip, the most in one row, and the wall's gap between two.
const LEAST: f32 = 200.0;
const MOST: usize = 8;
const GAP: f32 = tokens::SPACE_XS;
const SHAPE: f32 = 16.0 / 9.0;

#[expect(clippy::cast_precision_loss, reason = "a library's clips, far below 2^24")]
const fn count(of: usize) -> f32 {
    of as f32
}

/// How many clips stand side by side at `width`, and how large each is.
fn grid(width: f32) -> (usize, Vec2) {
    let mut columns = 1;
    let mut own = width;
    for more in 2..=MOST {
        let parts = count(more);
        let next = (width - (parts - 1.0) * GAP) / parts;
        if next < LEAST {
            break;
        }
        (columns, own) = (more, next);
    }
    let own = own.floor().max(1.0);
    (columns, vec2(own, (own / SHAPE).round()))
}

const fn rows(clips: usize, columns: usize, in_one_line: bool) -> usize {
    if !in_one_line {
        clips.div_ceil(columns)
    } else if clips == 0 {
        0
    } else {
        1
    }
}

/// The clips that are there still, with their names.
fn there(hand: &Hand<'_, '_>, clips: &[ClipId]) -> Vec<(ClipId, String)> {
    let named = |clip: &ClipId| Some((*clip, hand.painter.parts.title_of(*clip)?));
    clips.iter().filter_map(named).collect()
}

pub(crate) fn high(hand: &Hand<'_, '_>, clips: &[ClipId], in_one_line: bool, width: f32) -> f32 {
    let (columns, size) = grid(width);
    let rows = count(rows(there(hand, clips).len(), columns, in_one_line));
    (rows * (size.y + GAP) - GAP).max(0.0)
}

/// Clips from the top left of `rect` and as wide as it.
pub(crate) fn draw(
    hand: &mut Hand<'_, '_>,
    ui: &mut Ui,
    (clips, in_one_line): (&[ClipId], bool),
    (id, rect): (Id, Rect),
) {
    let there = there(hand, clips);
    let (columns, size) = grid(rect.width());
    let step = size + Vec2::splat(GAP);
    let shown = if in_one_line { columns.min(there.len()) } else { there.len() };
    if shown < there.len() {
        hand.shown.push((id, shown));
    }
    let seen = seen(ui.clip_rect(), rect.top(), step.y);
    for row in seen.start..seen.end.min(rows(shown, columns, in_one_line)) {
        for column in 0..columns {
            let Some((clip, title)) = there[..shown].get(row * columns + column) else { break };
            let at = rect.min + vec2(count(column) * step.x, count(row) * step.y);
            one(hand, ui, (*clip, title), (id, Rect::from_min_size(at, size)));
        }
    }
}

/// The rows of `high` that `clip` shows, with one before them and one after.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "rows of a page")]
fn seen(clip: Rect, top: f32, high: f32) -> Range<usize> {
    let row = |at: f32| ((at - top) / high).max(0.0) as usize;
    row(clip.top()).saturating_sub(1)..row(clip.bottom()) + 2
}

/// One clip as large as it fits into `rect`, in the middle of its top.
pub(crate) fn large(hand: &mut Hand<'_, '_>, ui: &mut Ui, clip: ClipId, (id, rect): (Id, Rect)) {
    let Some(title) = hand.painter.parts.title_of(clip) else { return };
    let width = rect.width().min(rect.height() * SHAPE);
    let corner = pos2(rect.center().x - width / 2.0, rect.top());
    let own = Rect::from_min_size(corner, vec2(width, width / SHAPE));
    one(hand, ui, (clip, &title), (id, own));
}

/// The sign on a picture that a click plays.
pub(super) fn play_sign(ui: &Ui, center: Pos2, palette: &Palette) {
    ui.painter().circle_filled(center, tokens::ICON_LARGE, palette.deep.gamma_multiply(0.7));
    glyph::paint(ui, icons::PLAY, center, tokens::ICON_LARGE, palette.text_primary);
}

/// The picture of `clip` in `rect`, a button that is the clip.
fn one(
    hand: &mut Hand<'_, '_>,
    ui: &mut Ui,
    (clip, title): (ClipId, &str),
    (id, rect): (Id, Rect),
) {
    let id = eid(id.with(("clip", clip.0)));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let is_picked = hand.painter.parts.is_picked(clip);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), title));
    ui.ctx().accesskit_node_builder(id, |own| own.set_selected(is_picked));
    hands::follow(ui, &response);
    if !hand.is_resting() {
        hand.has_clips = true;
        let own = Own { view: eid(hand.id), has_menu: false, is_carried: false };
        hand.painter.parts.touched(clip, &response, own);
    }
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = hand.palette;
    let radius = tokens::RADIUS_SMALL;
    let own = ui.new_child(UiBuilder::new().scope_id(id.with("picture")).max_rect(rect));
    words::picture(hand, &own, &Picture::Clip(clip), (rect, radius.into()), "");
    let ring = if response.hovered() { palette.accent } else { palette.inverse };
    if response.hovered() || is_picked {
        let edge = Stroke::new(tokens::RING_WIDTH, ring);
        ui.painter().rect_stroke(rect, radius, edge, StrokeKind::Inside);
    }
    if response.hovered() {
        play_sign(ui, rect.center(), &palette);
    }
    focus::ring_control(ui, &response, rect);
    response.on_hover_text(title);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_fill_the_width_and_stay_large_enough_to_see() {
        for width in [120.0, 452.0, 1172.0, 3000.0] {
            let (columns, size) = grid(width);
            let used = count(columns) * size.x + count(columns - 1) * GAP;
            assert!(used <= width && width - used <= count(columns), "{width}: {used}");
            assert!(columns == 1 || size.x + 1.0 >= LEAST, "{width}: {size}");
        }
        assert_eq!(rows(5, 4, false), 2);
        assert_eq!(rows(5, 4, true), 1);
        assert_eq!(rows(0, 4, true), 0);
    }

    #[test]
    fn only_the_rows_that_are_seen_are_drawn_and_one_beside_them() {
        let view = |from, to| Rect::from_x_y_ranges(0.0..=100.0, from..=to);
        assert_eq!(seen(view(0.0, 250.0), 0.0, 100.0), 0..4);
        assert_eq!(seen(view(500.0, 750.0), 0.0, 100.0), 4..9);
        assert_eq!(seen(view(0.0, 250.0), 1000.0, 100.0), 0..2);
    }
}
