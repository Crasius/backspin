//! What stands beside what is in an area: above it, below it, or at the end of its line.

use backspin_contract::area::Side;
use backspin_contract::view::Node;
use bsp_view::Id;
use egui::accesskit::Role;
use egui::{Rect, Ui, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;

use super::levels::{Level, Levels};
use super::{At, ask_view, draw_view};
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
    (at, levels): (&At<'_>, &Levels),
    width: f32,
) -> Sizes {
    let (side, gap) = (at.side, at.gap);
    let mut own = Sizes { side, gap, each: Vec::new(), tallest: 0.0 };
    for (_, shown) in &levels.beside {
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
    (at, levels): (&At<'_>, &Levels),
    rect: Rect,
) -> (Rect, Vec<Rect>) {
    if levels.beside.is_empty() {
        return (rect, Vec::new());
    }
    let sizes = sizes(ui, painter, (at, levels), rect.width());
    let room = if sizes.side == Side::InLine { rect.width() } else { rect.height() };
    // Where the area does not grow with them, each gives as much of itself as they are too large.
    let is_tight = at.fills || sizes.side == Side::InLine;
    let part = if is_tight { (room * MOST / sizes.all()).min(1.0) } else { 1.0 };
    let each = sizes.each.iter().map(|own| (own * part, sizes.gap * part));
    let mut own = rect;
    let mut places = Vec::with_capacity(sizes.each.len());
    match sizes.side {
        Side::InLine => {
            for (width, gap) in each.rev() {
                let left = own.right() - width;
                places.push(Rect::from_min_max(pos2(left, rect.top()), own.right_bottom()));
                own.set_right(left - gap);
            }
            places.reverse();
        }
        Side::Below => {
            for (height, gap) in each.rev() {
                let top = own.bottom() - height;
                places.push(Rect::from_min_max(pos2(rect.left(), top), own.right_bottom()));
                own.set_bottom((top - gap).max(rect.top()));
            }
            places.reverse();
        }
        Side::Above => {
            for (height, gap) in each {
                let bottom = own.top() + height;
                places.push(Rect::from_min_max(own.left_top(), pos2(rect.right(), bottom)));
                own.set_top(bottom + gap);
            }
        }
    }
    (own, places)
}

pub(super) fn draw(
    ui: &mut Ui,
    painter: &mut Painter<'_>,
    (at, levels): (&At<'_>, &Levels),
    places: &[Rect],
) {
    for ((added, shown), place) in levels.beside.iter().zip(places) {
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
        draw_view(ui, &mut painter.borrowed(), (level, at.id_of(level)), rect);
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
