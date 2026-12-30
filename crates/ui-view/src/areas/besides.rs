//! What stands beside what is in an area: above it, below it, or at the end of its line.
//!
//! What was there keeps the height it needs, and those beside it share the rest: where that is less
//! than they are high, each scrolls in its part. Where what was there takes any room there is, and at
//! the end of a line, they have at most half of it.

use backspin_contract::area::Side;
use backspin_contract::view::Node;
use bsp_view::Id;
use egui::accesskit::Role;
use egui::{Rect, Ui, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;

use super::composed::Level;
use super::{At, Composition, Stand, ask_view, draw_view};
use crate::limits;
use crate::nodes::words;
use crate::painter::{Drawer, Painter};

/// The height of the line that stands for a view that is not shown.
const LINE: f32 = 20.0;
/// The most of an area that all of them take together.
const MOST: f32 = 0.5;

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
            // Without anything in it, nothing stands between.
            Side::Above | Side::Below if own <= 0.0 => (self.all() - self.gap).max(0.0),
            Side::Above | Side::Below => own + self.all(),
        }
    }
}

/// How large they are in an area that is `width` wide.
pub(super) fn sizes(
    ui: &Ui,
    painter: &mut Painter<'_>,
    (at, composed): (&At<'_>, &Composition),
    width: f32,
) -> Sizes {
    let (side, gap) = (at.side, at.gap);
    let mut own = Sizes { side, gap, each: Vec::new(), tallest: 0.0 };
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

/// The room of `rect` that is left for what is in the area, and that of each beside it.
pub(super) fn split(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    rect: Rect,
) -> (Rect, Vec<Rect>) {
    let (at, composed) = (stand.at, stand.own);
    if composed.beside.is_empty() {
        return (rect, Vec::new());
    }
    let sizes = sizes(ui, painter, (at, composed), rect.width());
    if sizes.side == Side::InLine {
        return in_line(&sizes, rect);
    }
    // What was there has no more than it needs either, so they follow right below it.
    let most = rect.height();
    let (own, room) = if at.fills {
        let room = sizes.all().min(most * MOST);
        (most - room, room)
    } else {
        let own = stand.inmost_high(ui, painter, rect.width()).min(most);
        (own, sizes.all().min(most - own))
    };
    let part = room / sizes.all();
    let high = own + room;
    let (whole, mut top) = match sizes.side {
        Side::Above => {
            (rect.with_max_y(rect.top() + high).with_min_y(rect.top() + room), rect.top())
        }
        Side::Below | Side::InLine => (rect.with_max_y(rect.top() + own), rect.top() + own),
    };
    let mut places = Vec::with_capacity(sizes.each.len());
    for height in &sizes.each {
        let (height, gap) = (height * part, sizes.gap * part);
        let before = if sizes.side == Side::Above { 0.0 } else { gap };
        let own = Rect::from_x_y_ranges(rect.x_range(), top + before..=top + before + height);
        places.push(own);
        top += height + gap;
    }
    (whole, places)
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

pub(super) fn draw(
    ui: &mut Ui,
    painter: &mut Painter<'_>,
    (at, composed): (&At<'_>, &Composition),
    places: &[Rect],
) {
    for ((added, shown), place) in composed.beside.iter().zip(places) {
        let level = match shown {
            Ok(level) => level,
            Err(why) => {
                refused(ui, *place, &limits::words(why, &added.addon_name));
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

/// A line that says why a view is not there.
fn refused(ui: &mut Ui, rect: Rect, words: &str) {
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
