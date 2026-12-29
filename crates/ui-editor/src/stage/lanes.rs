//! The lanes of add-ons under the filmstrip, each as high as the Input lane and on the strip's time
//! axis, so the playhead runs through all of them.
//!
//! - **A mark that goes on** is a bar over its time, a **point** its sign; the words stand in the bar
//!   or behind the sign where they fit before the next mark, and are left out where they do not.
//!   Under the pointer the whole of it shows: the words, the time and the add-on's detail.
//! - **A click** on a mark goes to it as a click on a moment does, one on the free ground to that
//!   time.
//! - **The free ground** says under the pointer what the lane is and which add-on it is from.

use backspin_contract::place::{Content, Mark};
use bsp_i18n::t;
use bsp_model::clip::kinds::MarkerKind;
use bsp_model::time::TimeSpan;
use egui::{Rect, RichText, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette};
use ui_view::Painter;
use ui_widgets::controls::filmstrip;

use super::Stage;
use super::act::{self, Intent};
use super::adds::{self, Stands};
use crate::logic::moments;
use crate::logic::timecode;

/// How strongly a bar tints the lane's ground, and the width of its first edge.
const BAR_TINT: f32 = 0.3;
const BAR_EDGE: f32 = 2.0;
/// A point's sign, and how near the pointer has to come to it.
const SIGN: f32 = 11.0;
const NEAR: f32 = 7.0;
/// The room beside the words of a mark.
const WORDS_PAD: f32 = 5.0;
/// The width of what shows under the pointer.
const TIP: f32 = 260.0;

/// Draws the lanes that found room below each other in `rect`.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let mut top = rect.top();
    for index in 0..stage.here.lanes.len() {
        let lane =
            Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), tokens::INPUT_LANE));
        if lane.bottom() > rect.bottom() + 0.5 {
            return;
        }
        one(ui, stage, index, lane);
        top = lane.bottom() + tokens::INPUT_LANE_GAP;
    }
}

/// A mark as it stands on the lane: the room of its time, and of the words that belong to it.
struct Placed<'m> {
    mark: &'m Mark,
    time: Rect,
    /// To where its words may reach.
    room_ends: f32,
}

fn place<'m>(marks: &'m [Mark], fraction: impl Fn(TimeSpan) -> f32, lane: Rect) -> Vec<Placed<'m>> {
    let x_of = |millis: i64| filmstrip::x_at(lane, fraction(TimeSpan::from_millis(millis)));
    let mut placed: Vec<Placed<'_>> = marks
        .iter()
        .map(|mark| {
            let (at, length) = (mark.moment.at.0, mark.moment.length.0);
            let (left, right) = (x_of(at), x_of(at.saturating_add(length.max(0))));
            let time = if length > 0 {
                Rect::from_x_y_ranges(left..=right.max(left + BAR_EDGE), lane.y_range())
            } else {
                Rect::from_center_size(pos2(left, lane.center().y), vec2(SIGN, lane.height()))
            };
            Placed { mark, time, room_ends: lane.right() }
        })
        .collect();
    placed.sort_by(|a, b| a.time.left().total_cmp(&b.time.left()));
    let lefts: Vec<f32> = placed.iter().map(|placed| placed.time.left()).collect();
    for (own, next) in placed.iter_mut().zip(lefts.into_iter().skip(1)) {
        own.room_ends = next;
    }
    placed
}

fn one(ui: &mut Ui, stage: &mut Stage<'_>, index: usize, lane: Rect) {
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter_at(lane.expand(1.0));
    painter.rect_filled(lane, tokens::INPUT_LANE_RADIUS, palette.field);
    let playhead = filmstrip::x_at(lane, stage.session.fraction(stage.player.position()));
    let Some(Stands { added, content }) = stage.here.lanes.get(index) else { return };
    let title = added.contribution.title.as_str();
    let response =
        ui.interact(lane, ui.scope_id().with(("lane of", adds::name_of(added))), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Group, true, title));
    let marks = match content.as_deref() {
        Some(Content::Marks(marks)) => marks.get(..moments::MOST_TOLD).unwrap_or(marks),
        _ => &[],
    };
    let session = &*stage.session;
    let kinds = &session.entry.sidecar.kinds;
    let placed = place(marks, |at| session.fraction(at), lane);
    let pointer = response.hover_pos();
    let is_at = |placed: &&Placed<'_>| {
        pointer.is_some_and(|at| {
            let near = if placed.mark.moment.length.0 > 0 { 0.0 } else { NEAR - SIGN / 2.0 };
            placed.time.expand2(vec2(near, 0.0)).x_range().contains(at.x)
        })
    };
    // The last one that covers the pointer is the one drawn on top.
    let under = placed.iter().filter(is_at).next_back();
    for own in &placed {
        let is_under = under.is_some_and(|under| std::ptr::eq(under.mark, own.mark));
        paint(ui, &painter, own, (kinds, &palette), is_under);
    }
    let head = Rect::from_min_max(pos2(playhead - 1.0, lane.top()), pos2(playhead, lane.bottom()));
    painter.rect_filled(head, 0, palette.inverse);

    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        let to = match under {
            Some(under) => TimeSpan::from_millis(under.mark.moment.at.0) - act::lead_in(stage.mode),
            None => session.time_at(filmstrip::fraction_at(lane, at.x)),
        };
        stage.intents.push(Intent::Seek(to));
    }
    let mark = under.map(|under| under.mark);
    let about = adds::about(session.entry.id);
    let mut stands = stage.painter.as_mut();
    response.on_hover_ui_at_pointer(|ui| {
        ui.set_max_width(TIP);
        let small = |words: String| {
            RichText::new(words).font(TypeRole::Small.font()).color(palette.text_secondary)
        };
        let Some(mark) = mark else {
            ui.label(title);
            ui.label(small(t!("lane.from", addon = &added.addon_name)));
            return;
        };
        if !mark.moment.label.is_empty() {
            ui.label(RichText::new(&mark.moment.label).font(TypeRole::Control.font()));
        }
        ui.label(small(time_of(mark)));
        if let (Some(node), Some(painter)) = (&mark.detail, stands.as_deref_mut()) {
            ui.add_space(tokens::SPACE_XS);
            Painter::node(painter, ui, added, &about, node);
        }
    });
}

/// "0:12", or "0:12 to 0:40" for one that goes on.
fn time_of(mark: &Mark) -> String {
    let (at, length) = (mark.moment.at.0, mark.moment.length.0);
    let start = timecode::clock(TimeSpan::from_millis(at));
    if length <= 0 {
        return start;
    }
    let end = timecode::clock(TimeSpan::from_millis(at.saturating_add(length)));
    t!("time.span", start = &start, end = &end)
}

fn paint(
    ui: &Ui,
    painter: &egui::Painter,
    own: &Placed<'_>,
    (kinds, palette): (&[MarkerKind], &Palette),
    is_under: bool,
) {
    let moment = &own.mark.moment;
    let sign = moments::sign_of(kinds, own.mark);
    let ink = sign.color(palette);
    let (words_left, words_right) = if moment.length.0 > 0 {
        let tint = if is_under { BAR_TINT * 1.6 } else { BAR_TINT };
        let bar = own.time.shrink2(vec2(0.5, 0.0));
        painter.rect_filled(bar, tokens::INPUT_LANE_RADIUS, ink.gamma_multiply(tint));
        let edge = Rect::from_min_size(bar.min, vec2(BAR_EDGE, bar.height()));
        painter.rect_filled(edge, 1, ink);
        (edge.right() + WORDS_PAD, own.time.right().min(own.room_ends) - WORDS_PAD)
    } else {
        sign.paint(painter, own.time.center(), SIGN, ink);
        (own.time.right() + WORDS_PAD, own.room_ends - WORDS_PAD)
    };
    if moment.label.is_empty() || words_right <= words_left {
        return;
    }
    let words =
        text::line(ui, &moment.label, TypeRole::Key.font(), palette.text_control, f32::INFINITY);
    // Whole or not at all: half a word on a lane says nothing.
    if words.size().x <= words_right - words_left {
        let at = pos2(words_left, own.time.center().y - words.size().y / 2.0);
        painter.galley(at, words, palette.text_control);
    }
}
