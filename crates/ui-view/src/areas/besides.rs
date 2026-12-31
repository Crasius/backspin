//! What stands beside what is in an area: above it, below it, or at the end of its line.
//!
//! What was there keeps the height it needs, and those beside it share the rest: where that is less
//! than they are high, each scrolls in its part. Where hardly anything is left for them, all of the
//! area scrolls, so that nothing in it is out of reach. Where what was there takes any room there is,
//! and at the end of a line, they have at most half of it. Where the add-on whose place it is
//! arranges them ([`super::arranged`]), all of them are one here.

use backspin_contract::area::Side;
use backspin_contract::view::Node;
use bsp_view::Id;
use egui::accesskit::Role;
use egui::{Pos2, Rect, Ui, Vec2, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;

use super::composed::Level;
use super::{At, Composition, Stand, ask_view, draw_view, more};
use crate::limits;
use crate::nodes::words;
use crate::painter::{Drawer, Painter, done};
use crate::stage::area;

/// The height of the line that stands for a view that is not shown.
pub(super) const LINE: f32 = 20.0;
/// The most of an area that all of them take together.
const MOST: f32 = 0.5;
/// Less than this is no room for them to scroll in: two lines and a control.
const LEAST: f32 = 72.0;

/// How much each takes of the area: of its width at the end of a line, else of its height.
pub(super) struct Sizes {
    side: Side,
    gap: f32,
    each: Vec<f32>,
    /// The highest of those in a line.
    tallest: f32,
}

impl Sizes {
    /// What all of them take, with the gap before each.
    fn all(&self) -> f32 {
        self.each.iter().map(|own| own + self.gap).sum()
    }

    /// The width that is left for what is in the area.
    pub fn left(&self, width: f32) -> f32 {
        if self.side == Side::InLine { width - self.all() } else { width }
    }

    /// The height of the area with them, when what is in it is `own` high.
    pub fn high(&self, own: f32) -> f32 {
        match self.side {
            Side::InLine => own.max(self.tallest),
            Side::Above | Side::Below => own + self.room(own),
        }
    }

    /// The height they take above or below what is `own` high. Without anything there, nothing
    /// stands between that and them.
    fn room(&self, own: f32) -> f32 {
        if own > 0.0 { self.all() } else { (self.all() - self.gap).max(0.0) }
    }
}

/// How large they are in an area that is `width` wide.
pub(super) fn sizes(ui: &Ui, painter: &mut Painter<'_>, stand: &Stand<'_>, width: f32) -> Sizes {
    let (at, composed) = (stand.at, stand.own);
    let (side, gap) = (at.side, at.gap);
    let mut own = Sizes { side, gap, each: Vec::new(), tallest: 0.0 };
    let arranged = arranged(painter, stand, |d, (node, id)| {
        d.begin(ui, node, id, width);
        d.high(ui, node, id, width)
    });
    if let Some(high) = arranged {
        own.each.push(high + more_high(composed));
    }
    for (_, shown) in &composed.beside {
        let Ok(level) = shown else {
            own.each.push(if side == Side::InLine { 0.0 } else { LINE });
            continue;
        };
        if side == Side::InLine {
            let most = width * MOST;
            let wide = ask(ui, painter, (at, level), most, |d, node, id| d.wide(ui, node, id));
            let wide = wide.min(most);
            let high = high(ui, painter, (at, level), wide);
            own.each.push(wide);
            own.tallest = own.tallest.max(high);
        } else {
            own.each.push(high(ui, painter, (at, level), width));
        }
    }
    own
}

/// Where everything in an area stands.
pub(super) struct Split {
    /// How high all of it is: more than its room where it scrolls.
    pub high: f32,
    /// What is in the area, and each that stands beside it.
    pub own: Rect,
    pub beside: Vec<Rect>,
}

impl Split {
    pub fn moved(&self, by: Vec2) -> Self {
        let beside = self.beside.iter().map(|own| own.translate(by)).collect();
        Self { high: self.high, own: self.own.translate(by), beside }
    }
}

/// How `rect` is shared.
pub(super) fn split(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    rect: Rect,
) -> Split {
    let (at, composed) = (stand.at, stand.own);
    let most = rect.height();
    if !composed.has_beside() {
        return Split { high: most, own: rect, beside: Vec::new() };
    }
    let sizes = sizes(ui, painter, stand, rect.width());
    if sizes.side == Side::InLine {
        let (own, beside) = in_line(&sizes, rect);
        return Split { high: most, own, beside };
    }
    // What was there has no more than it needs either, so they follow right below it.
    let (own, all, room) = if at.fills {
        let (all, room) = (sizes.all(), sizes.all().min(most * MOST));
        (most - room, all, room)
    } else {
        let own = stand.inmost_high(ui, painter, rect.width());
        let all = sizes.room(own);
        let room = all.min((most - own).max(0.0));
        let is_out_of_reach = room < all.min(LEAST);
        (own, all, if is_out_of_reach { all } else { room })
    };
    let part = if all > 0.0 { room / all } else { 1.0 };
    let high = own + room;
    let (whole, mut top) = match sizes.side {
        Side::Above => {
            (rect.with_max_y(rect.top() + high).with_min_y(rect.top() + room), rect.top())
        }
        Side::Below | Side::InLine => (rect.with_max_y(rect.top() + own), rect.top() + own),
    };
    let mut beside = Vec::with_capacity(sizes.each.len());
    let gap = sizes.gap * part;
    if sizes.side != Side::Above && own > 0.0 {
        top += gap;
    }
    for height in &sizes.each {
        let bottom = top + height * part;
        beside.push(Rect::from_x_y_ranges(rect.x_range(), top..=bottom));
        top = bottom + gap;
    }
    Split { high, own: whole, beside }
}

/// How wide what is in an area is that is `width` wide, and each beside it.
pub(super) fn widths(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &Stand<'_>,
    width: f32,
) -> (f32, Vec<f32>) {
    let count = stand.own.beside.len();
    if stand.at.side != Side::InLine || count == 0 {
        return (width, vec![width; count]);
    }
    let sizes = sizes(ui, painter, stand, width);
    let (own, beside) = in_line(&sizes, Rect::from_min_size(Pos2::ZERO, vec2(width, 0.0)));
    (own.width(), beside.iter().map(Rect::width).collect())
}

/// The same at the end of a line.
fn in_line(sizes: &Sizes, rect: Rect) -> (Rect, Vec<Rect>) {
    let part = (rect.width() * MOST / sizes.all()).min(1.0);
    let mut own = rect;
    let mut places = Vec::with_capacity(sizes.each.len());
    for width in sizes.each.iter().rev() {
        let left = own.right() - width * part;
        places.push(Rect::from_min_max(pos2(left, rect.top()), own.right_bottom()));
        own.set_right(left - sizes.gap * part);
    }
    places.reverse();
    (own, places)
}

pub(super) fn draw(ui: &mut Ui, painter: &mut Painter<'_>, stand: &Stand<'_>, places: &[Rect]) {
    let (at, composed) = (stand.at, stand.own);
    if let Some(place) = places.first() {
        let bottom = (place.bottom() - more_high(composed)).max(place.top());
        let rect = place.with_max_y(bottom);
        arranged(painter, stand, |d, (node, id)| {
            d.begin(ui, node, id, rect.width());
            d.hear(ui);
            d.stage.stands_in(rect);
            d.draw(ui, node, id, area(rect));
            done(d, ui);
        });
    }
    for ((added, shown), place) in composed.beside.iter().zip(places) {
        let level = match shown {
            Ok(level) => level,
            Err(why) => {
                line(ui, *place, &limits::words(why, &added.addon_name));
                continue;
            }
        };
        let mut rect = *place;
        if at.side == Side::InLine {
            // In the middle of the line, as what stands in it.
            let high = high(ui, painter, (at, level), rect.width()).min(rect.height());
            rect = Rect::from_center_size(rect.center(), vec2(rect.width(), high));
        }
        draw_view(ui, &mut painter.borrowed(), (level, at), rect);
    }
}

/// Does `then` with the hand on what the add-on whose region it is makes of those beside it.
pub(super) fn arranged<R>(
    painter: &mut Painter<'_>,
    stand: &Stand<'_>,
    then: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, (&'d Node, Id)) -> R,
) -> Option<R> {
    let arranged = stand.own.arranged.as_ref().filter(|own| own.stands_beside())?;
    let by = stand.surface.arranger(stand.at.spot.area)?;
    Some(arranged.ask(painter, &by, (stand.at, None), then))
}

/// The height of "More" below what is arranged in a region; what replaced that has its own.
pub(super) fn more_high(composed: &Composition) -> f32 {
    let is_here = composed.instead.is_none() && !composed.left_out.is_empty();
    if is_here { more::HEIGHT } else { 0.0 }
}

/// A line that says why a view is not there.
pub(super) fn line(ui: &mut Ui, rect: Rect, words: &str) {
    let ink = ui_theme::theme::palette(ui.ctx()).text_secondary;
    let _said = words::name(ui, rect, Role::Label, words);
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, rect.width());
    ui.painter().galley(rect.min, galley, ink);
}

fn high(ui: &Ui, painter: &mut Painter<'_>, own: (&At<'_>, &Level), width: f32) -> f32 {
    ask(ui, painter, own, width, |d, node, id| d.high(ui, node, id, width))
}

fn ask(
    ui: &Ui,
    painter: &mut Painter<'_>,
    (at, level): (&At<'_>, &Level),
    width: f32,
    ask: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, &'d Node, Id) -> f32,
) -> f32 {
    let look = (at.now.palette, at.id_of(level));
    ask_view(ui, &mut painter.borrowed(), (level, look), width, ask)
}
