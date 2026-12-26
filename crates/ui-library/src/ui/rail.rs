//! The date rail: while the wall is taller than its view, a 72 px strip at its right takes the
//! scroll gutter's place. A thin track carries one mark per day of the last week ("Today", "Sat")
//! and one per older month ("Nov"), each where its day stands on the wall, the current one in
//! bright ink. The white thumb follows the view pixel by pixel: beside a mark's words while that
//! day's top is at the view's top, and between two marks by the share of the way the view has gone
//! from the one day to the next, so it glides with the wall instead of jumping from day to day. The
//! words always keep clear of the thumb. A click on a mark scrolls to its day's top; a click or a
//! drag elsewhere scrolls the wall to that place. While the pointer is on the rail or drags it, a
//! bubble left of the rail at the thumb's height names the day ("Friday, 6 November", "23 clips").
//! Once the view is more than a screen down, "Back to today" floats at the bottom and scrolls to
//! the top.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::emath::GuiRounding;
use egui::{
    Color32, Id, Rangef, Rect, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use super::layout::{self, Layout};
use crate::logic::derived::Section;
use crate::logic::words::{self, Day};

/// The rail's width beside the wall (`width: 72px`), and its left border, which stands over the
/// wall's side padding (`border-left` without `border-box`: 73 across, the line at 1367 of 1440).
pub const WIDTH: f32 = 72.0;
pub const BORDER: f32 = 1.0;
/// The track: 2 wide, 22 in from the rail's right, 18 from its top and bottom.
const TRACK_RIGHT: f32 = 22.0;
const TRACK_WIDTH: f32 = 2.0;
const TRACK_END: f32 = 18.0;
/// The thumb: 12 by 32, round ends, centred on the track (an 18 wide thumb covers the words of the
/// mark it stands at).
const THUMB: Vec2 = vec2(12.0, 32.0);
const THUMB_RIGHT: f32 = TRACK_RIGHT + TRACK_WIDTH / 2.0 - THUMB.x / 2.0;
/// The marks: 11 px words ending [`LABEL_GAP`] before the thumb, a 4 px dot on the track at the
/// words' middle; a mark's words stand centred on the thumb that stands at its day.
const LABEL_GAP: f32 = 7.0;
const LABEL_RIGHT: f32 = THUMB_RIGHT + THUMB.x + LABEL_GAP;
const LABEL_SIZE: f32 = 11.0;
const DOT: f32 = 4.0;
const DOT_RIGHT: f32 = TRACK_RIGHT + TRACK_WIDTH / 2.0 - DOT / 2.0;
/// The bubble: [`BUBBLE_GAP_OUT`] left of the rail's border, centred on the thumb.
const BUBBLE_GAP_OUT: f32 = 8.0;
const BUBBLE_PAD: Vec2 = vec2(12.0, 8.0);
/// The bubble's date: 13 px at 600.
const BUBBLE_DATE: f32 = 13.0;
const BUBBLE_GAP: f32 = 2.0;
/// Back to today: 36 high, 14 at the ends, 24 above the wall's bottom, the chevron 14 and 8
/// before the words.
const BACK_HEIGHT: f32 = 36.0;
const BACK_PAD: f32 = 14.0;
const BACK_BOTTOM: f32 = 24.0;
const BACK_ICON: f32 = 14.0;
const BACK_GAP: f32 = tokens::SPACE_S;
/// The marks' dots (`#55555c`, between the line and the faint words).
const DOT_INK: Color32 = Color32::from_rgb(0x55, 0x55, 0x5C);

/// Whether the rail stood last frame (the head keeps clear of it), and what it drew.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RailState {
    shown: bool,
    drawn: Option<RailDrawn>,
}

impl RailState {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        if !shown {
            self.drawn = None;
        }
    }

    pub fn set_drawn(&mut self, drawn: RailDrawn) {
        self.drawn = Some(drawn);
    }

    /// What the rail drew last frame, while it stands.
    pub fn drawn(&self) -> Option<&RailDrawn> {
        self.drawn.as_ref().filter(|_| self.shown)
    }
}

/// Where the rail drew its thumb, the marks' words, the lit one among them and its bubble: what
/// the walkthroughs measure.
#[derive(Clone, Debug, PartialEq)]
pub struct RailDrawn {
    pub thumb: Rect,
    pub marks: Vec<(String, Rect)>,
    pub lit: Option<Rect>,
    pub bubble: Option<Rect>,
}

/// One mark on the track.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub label: String,
    /// The first day it stands for, as its index in the wall's days.
    pub section: usize,
    /// A month's mark: in the secondary ink, not the faint one.
    pub is_month: bool,
}

/// The marks of `sections` on `today` (module doc): each day of the last week, and the newest
/// day of each older month.
pub fn marks(sections: &[Section], today: Day) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    let mut month: Option<(i32, u8)> = None;
    for (index, section) in sections.iter().enumerate() {
        let day = section.day;
        // A day of several matches is marked at its first.
        if index.checked_sub(1).and_then(|at| sections.get(at)).is_some_and(|s| s.day == day) {
            continue;
        }
        if words::is_recent(day, today) {
            marks.push(Mark {
                label: words::rail_label(day, today).to_owned(),
                section: index,
                is_month: false,
            });
        } else if month != Some((day.year, day.month)) {
            month = Some((day.year, day.month));
            marks.push(Mark {
                label: words::rail_label(day, today).to_owned(),
                section: index,
                is_month: true,
            });
        }
    }
    marks
}

/// The share `y` of the wall's scroll range, 0 at the top and 1 at the end.
fn share(y: f32, range: f32) -> f32 {
    if range <= 0.0 { 0.0 } else { (y / range).clamp(0.0, 1.0) }
}

/// What the rail asked this frame, and what it drew.
pub(super) struct Asked {
    /// Scroll the wall to this offset.
    pub offset: Option<f32>,
    pub drawn: RailDrawn,
}

/// The view's place: the offset and the scroll range.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub offset: f32,
    pub range: f32,
}

/// Draws the rail into `rect` (its border and its [`WIDTH`]) for `layout` and its `sections`, the
/// view at `place`; asks for a scroll when the user drags or clicks it.
pub(super) fn show(
    ui: &mut Ui,
    rect: Rect,
    (layout, sections, today): (&Layout, &[Section], Day),
    place: Place,
) -> Asked {
    let palette = theme::palette(ui.ctx());
    let track = ground(ui, rect);
    let travel = (track.height() - THUMB.y).max(1.0);
    // Where the thumb's top stands while the view's top is at content y `y`.
    let thumb_at = |y: f32| track.top() + share(y, place.range) * travel;
    let current = layout.day_at(place.offset).unwrap_or_default();
    let label_height = text::rows_height(ui.ctx(), &TypeRole::Small.font_at(LABEL_SIZE), 1);
    // A mark's words stand centred on the thumb at its day.
    let mark_down = (THUMB.y - label_height) / 2.0;
    let all = marks(sections, today);
    let lit = all.iter().rposition(|mark| mark.section <= current);
    // The rows of the marks drawn, with their days' tops: a click on one goes there.
    let mut drawn: Vec<(Rangef, f32)> = Vec::new();
    let mut words = Vec::new();
    let mut lit_rect = None;
    for (index, mark) in all.iter().enumerate() {
        let Some(top) = layout.day_top(mark.section) else {
            continue;
        };
        let y = thumb_at(top) + mark_down;
        if drawn.last().is_some_and(|(row, _)| y < row.max) {
            continue;
        }
        drawn.push((Rangef::new(y, y + label_height), top));
        let ink = if Some(index) == lit {
            palette.text_primary
        } else if mark.is_month {
            palette.text_secondary
        } else {
            palette.text_faint
        };
        let galley = text::line(ui, &mark.label, TypeRole::Small.font_at(LABEL_SIZE), ink, WIDTH);
        let at = pos2(rect.right() - LABEL_RIGHT - galley.size().x, y);
        let words_rect = Rect::from_min_size(at, galley.size());
        if Some(index) == lit {
            lit_rect = Some(words_rect);
        }
        words.push((mark.label.clone(), words_rect));
        ui.painter().galley(at, galley, ink);
        let dot = Rect::from_min_size(
            pos2(rect.right() - DOT_RIGHT - DOT, y + (label_height - DOT) / 2.0),
            Vec2::splat(DOT),
        );
        ui.painter().rect_filled(dot, DOT / 2.0, DOT_INK);
    }
    // `thumb_at` maps content y to the track in one straight line, so at the view's own offset
    // the thumb stands at a mark when that day's top is at the view's top and between two marks
    // by the share of the way from the one to the next (module doc).
    let thumb = draw_thumb(ui, rect, thumb_at(place.offset));
    let id = Id::unique("library date rail");
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let named = sections.get(current).map(|section| section.label.clone()).unwrap_or_default();
    response.widget_info(|| {
        WidgetInfo::slider(true, f64::from(share(place.offset, place.range)), t!("rail.name"))
    });
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::ScrollBar);
        node.set_value(named.as_str());
    });
    let drawn_now = RailDrawn { thumb, marks: words, lit: lit_rect, bubble: None };
    let mut asked = Asked { offset: None, drawn: drawn_now };
    if (response.dragged() || response.clicked())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let on_mark = drawn.iter().find(|(row, _)| row.contains(pointer.y));
        asked.offset = Some(on_mark.map_or_else(
            || {
                // The pointer holds the thumb where a mark stands on it.
                let grab = THUMB.y / 2.0;
                ((pointer.y - track.top() - grab) / travel).clamp(0.0, 1.0) * place.range
            },
            |&(_, top)| top,
        ));
    }
    if (response.hovered() || response.dragged())
        && let Some(section) = sections.get(current)
    {
        asked.drawn.bubble = Some(bubble(ui, (rect, thumb), section));
    }
    asked
}

/// Paints the rail's ground, its left border (`rect`'s first [`BORDER`]) and its track into
/// `rect`; the track.
fn ground(ui: &Ui, rect: Rect) -> Rect {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0, palette.frame);
    let border = Stroke::new(BORDER, palette.line);
    ui.painter().vline(rect.left() + BORDER / 2.0, rect.y_range(), border);
    let track = Rect::from_min_max(
        pos2(rect.right() - TRACK_RIGHT - TRACK_WIDTH, rect.top() + TRACK_END),
        pos2(rect.right() - TRACK_RIGHT, rect.bottom() - TRACK_END),
    );
    ui.painter().rect_filled(track, 1, palette.line);
    track
}

/// Paints the thumb in the rail `rect` with its top at `top`; its rect.
fn draw_thumb(ui: &Ui, rect: Rect, top: f32) -> Rect {
    let palette = theme::palette(ui.ctx());
    let thumb = Rect::from_min_size(pos2(rect.right() - THUMB_RIGHT - THUMB.x, top), THUMB);
    let shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: palette.shadow };
    ui.painter().add(shadow.as_shape(thumb, THUMB.x / 2.0));
    ui.painter().rect_filled(thumb, THUMB.x / 2.0, theme::DARK.text_primary);
    thumb
}

/// The bubble beside the thumb naming the day there; its rect.
fn bubble(ui: &Ui, (rail, thumb): (Rect, Rect), section: &Section) -> Rect {
    let palette = theme::palette(ui.ctx());
    let date = text::line(
        ui,
        &section.label,
        TypeRole::Heading.font_at(BUBBLE_DATE),
        palette.text_primary,
        f32::INFINITY,
    );
    let count = text::line(
        ui,
        &section.count,
        TypeRole::Small.font(),
        palette.text_secondary,
        f32::INFINITY,
    );
    // The browser's line boxes (16 and 15): the bubble is 51 high.
    let lines = (layout::line_box(BUBBLE_DATE), layout::line_box(TypeRole::Small.size()));
    let inner = vec2(date.size().x.max(count.size().x), lines.0 + BUBBLE_GAP + lines.1);
    let size = inner + 2.0 * BUBBLE_PAD + Vec2::splat(2.0);
    // Beside the thumb, kept within the rail's height; on whole pixels, so its 1 px line stays
    // one pixel of the edge ink.
    let top = (thumb.center().y - size.y / 2.0)
        .clamp(rail.top(), (rail.bottom() - size.y).max(rail.top()));
    let rect = Rect::from_min_size(pos2(rail.left() - BUBBLE_GAP_OUT - size.x, top), size)
        .round_to_pixels(ui.ctx().pixels_per_point());
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("library rail bubble")));
    let shadow = Shadow { offset: [0, 10], blur: 28, spread: 0, color: palette.shadow };
    painter.add(shadow.as_shape(rect, tokens::RADIUS_CONTROL));
    painter.rect(
        rect,
        tokens::RADIUS_CONTROL,
        palette.field,
        Stroke::new(1.0, palette.edge),
        StrokeKind::Inside,
    );
    let at = rect.min + BUBBLE_PAD + Vec2::splat(1.0);
    painter.galley(at, date, palette.text_primary);
    painter.galley(at + vec2(0.0, lines.0 + BUBBLE_GAP), count, palette.text_secondary);
    rect
}

/// "Back to today" centred at `centre_x`, 24 above `bottom`; whether the user clicked it.
pub(super) fn back_to_today(ui: &mut Ui, centre_x: f32, bottom: f32) -> bool {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Control.font();
    let words = text::line(ui, t!("rail.back"), font, palette.text_control, f32::INFINITY);
    let width = 2.0 * BACK_PAD + BACK_ICON + BACK_GAP + words.size().x;
    let rect = Rect::from_min_size(
        pos2(centre_x - width / 2.0, bottom - BACK_BOTTOM - BACK_HEIGHT),
        vec2(width, BACK_HEIGHT),
    );
    let id = Id::unique("library back to today");
    let area =
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(rect.min).constrain(false);
    area.show(ui.ctx(), |ui| {
        let response = ui.allocate_rect(rect, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("rail.back")));
        let fill = ui_widgets::layout::row::state_fill(ui, &response, palette.field);
        let shadow = Shadow { offset: [0, 10], blur: 28, spread: 0, color: palette.shadow };
        ui.painter().add(shadow.as_shape(rect, BACK_HEIGHT / 2.0));
        ui.painter().rect(
            rect,
            BACK_HEIGHT / 2.0,
            fill,
            Stroke::new(1.0, palette.edge),
            StrokeKind::Inside,
        );
        let icon_at = pos2(rect.left() + BACK_PAD + BACK_ICON / 2.0, rect.center().y);
        ui_widgets::glyph::paint(ui, icons::CARET_UP, icon_at, BACK_ICON, palette.text_control);
        let words_at = pos2(
            rect.left() + BACK_PAD + BACK_ICON + BACK_GAP,
            rect.center().y - words.size().y / 2.0,
        );
        ui.painter().galley(words_at, words, palette.text_control);
        ui_widgets::focus::ring_control(ui, &response, rect);
        response.on_hover_text(t!("rail.back_tip")).clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::marks;
    use crate::logic::derived::Section;
    use crate::logic::words::Day;

    fn section(month: u8, day: u8) -> Section {
        Section {
            label: String::new(),
            count: String::new(),
            day: Day { year: 2026, month, day },
            range: 0..1,
            group: None,
            is_whole_day: true,
        }
    }

    #[test]
    fn the_last_week_marks_each_day_and_older_months_once() {
        let today = Day { year: 2026, month: 11, day: 8 };
        let days = [
            section(11, 8),
            section(11, 7),
            section(11, 6),
            section(11, 5),
            section(11, 1),
            section(10, 30),
            section(10, 2),
            section(9, 9),
        ];
        let shown: Vec<(String, usize)> =
            marks(&days, today).into_iter().map(|mark| (mark.label, mark.section)).collect();
        assert_eq!(
            shown,
            [("Today", 0), ("Sat", 1), ("Fri", 2), ("Thu", 3), ("Nov", 4), ("Oct", 5), ("Sep", 7)]
                .map(|(label, at)| (label.to_owned(), at))
        );
    }

    #[test]
    fn a_day_of_several_matches_is_marked_once() {
        let today = Day { year: 2026, month: 11, day: 8 };
        let days = [section(11, 8), section(11, 8), section(11, 7), section(11, 7)];
        let at: Vec<usize> = marks(&days, today).into_iter().map(|mark| mark.section).collect();
        assert_eq!(at, [0, 2]);
    }
}
