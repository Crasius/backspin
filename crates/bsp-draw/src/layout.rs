//! Where the parts of a view stand, by the rules of the app's own views (`ui-view`).
//!
//! A part is asked how wide it would like to be, then how high it is at the width it gets, and is
//! drawn into the place that follows. In a row the parts that grow share what the others leave; a
//! row too narrow takes from the wide ones first. In a column every part stands under the one
//! before it, and the ones that grow share the height that is left.

use backspin_contract::view::{Align, Icon, Kind, Look, Node, Picture, Space, TextStyle};
use resvg::tiny_skia::LineCap;

use crate::canvas::{Canvas, Ink, Rect, dark, faded, tone};
use crate::text::{Line, Set, Words};
use crate::{Image, Pictures};

/// The least width of a grid's cell.
const CELL: f32 = 140.0;
/// The least width words are given in a row.
const WORDS: f32 = 64.0;
const ICON: f32 = 16.0;
const PICTURE: f32 = 40.0;
const CLIP_RATIO: f32 = 16.0 / 9.0;
const CHIP: Set = Set { size: 12.0, line: 16.0, weight: 500 };
const CHIP_PAD: [f32; 2] = [8.0, 3.0];
const CHIP_ICON: f32 = 14.0;
const CHIP_GAP: f32 = 4.0;
const PROGRESS: f32 = 4.0;
/// Corners: a card's, a picture's, and those of one no higher than [`PICTURE`].
const ROUND: [f32; 3] = [12.0, 8.0, 6.0];

pub(crate) struct Drawer<'a> {
    pub canvas: Canvas,
    pub words: Words,
    pictures: &'a dyn Pictures,
}

const fn space(space: Space) -> f32 {
    match space {
        Space::None => 0.0,
        Space::Tiny => 4.0,
        Space::Small => 8.0,
        Space::Medium => 12.0,
        Space::Large => 20.0,
    }
}

fn gap(node: &Node) -> f32 {
    if let Some(gap) = node.look.gap {
        return space(gap);
    }
    let is_text = |child: &Node| matches!(child.kind, Kind::Text { .. });
    match node.kind {
        Kind::Column if node.children.iter().all(is_text) => 4.0,
        Kind::Row => 10.0,
        Kind::Wrap => 8.0,
        _ => 12.0,
    }
}

#[expect(clippy::cast_precision_loss, reason = "the parts of a view")]
fn gaps(node: &Node, count: usize) -> f32 {
    count.saturating_sub(1) as f32 * gap(node)
}

fn pad(node: &Node) -> f32 {
    let own = if matches!(node.kind, Kind::Card) { 16.0 } else { 0.0 };
    node.look.pad.map_or(own, space)
}

/// A length a view names: none below zero and none that is no number.
fn length(own: Option<f32>) -> Option<f32> {
    own.filter(|own| own.is_finite()).map(|own| own.max(0.0))
}

fn grows(node: &Node) -> f32 {
    let own = if node.look.grow.is_finite() { node.look.grow.max(0.0) } else { 0.0 };
    if matches!(node.kind, Kind::Spacer) { own.max(1.0) } else { own }
}

/// Whether a part has no height of its own to keep when it grows.
const fn is_open(node: &Node) -> bool {
    matches!(node.kind, Kind::Picture(_) | Kind::Drawing(_) | Kind::Spacer)
}

/// Whether a part is as wide as the column it stands in.
fn is_block(node: &Node) -> bool {
    !matches!(node.kind, Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } | Kind::Drawing(_))
        || grows(node) > 0.0
}

fn set(style: TextStyle, look: &Look) -> Set {
    let (size, line, weight) = match style {
        TextStyle::Body => (13.0, 18.0, 400),
        TextStyle::Small => (12.0, 16.0, 400),
        TextStyle::Label => (14.0, 20.0, 500),
        TextStyle::Heading => (15.0, 20.0, 600),
        TextStyle::Title => (22.0, 30.0, 700),
        TextStyle::Display => (24.0, 30.0, 700),
    };
    Set { size, line, weight: if look.is_strong { weight.max(600) } else { weight } }
}

fn ink(style: Option<TextStyle>, look: &Look) -> Ink {
    let is_quiet = look.is_muted || (style == Some(TextStyle::Small) && !look.is_strong);
    tone(look.tone).unwrap_or(if is_quiet { dark::MUTED } else { dark::TEXT })
}

/// How much of the room left beside or above a part lies before it.
const fn before(align: Align) -> f32 {
    match align {
        Align::Center => 0.5,
        Align::End => 1.0,
        Align::Auto | Align::Start | Align::Stretch => 0.0,
    }
}

/// The size of a picture in a room `room` wide.
fn picture_size(node: &Node, picture: &Picture, room: f32) -> [f32; 2] {
    let ratio = match picture {
        Picture::Clip(_) | Picture::ClipAt(..) => CLIP_RATIO,
        Picture::Asset(_) | Picture::Kept(_) | Picture::Game(_) | Picture::Letters(_) => 1.0,
    };
    let size = match (length(node.look.width), length(node.look.height)) {
        (Some(width), Some(height)) => [width, height],
        (Some(width), None) => [width, width / ratio],
        (None, Some(height)) => [height * ratio, height],
        (None, None) if ratio > 1.0 => [4.0 * PICTURE, 4.0 * PICTURE / ratio],
        (None, None) => [PICTURE; 2],
    };
    if size[0] > room { size.map(|side| side * room / size[0]) } else { size }
}

/// The columns a grid has in `room`, and the width of one.
fn grid(columns: u16, room: f32, gap: f32) -> (usize, f32) {
    let cell = |columns: u16| (room - f32::from(columns - 1) * gap) / f32::from(columns);
    // More than ever fit are not tried one by one.
    let mut columns = columns.clamp(1, 32);
    while columns > 1 && cell(columns) < CELL {
        columns -= 1;
    }
    (usize::from(columns), cell(columns).max(0.0))
}

/// The widths of a row's parts, of which each would like `natural`, takes at least `leasts` and
/// grows by `shares`, in `room` (module doc).
fn shared(natural: &[f32], leasts: &[f32], shares: &[f32], room: f32) -> Vec<f32> {
    let start = natural.iter().zip(leasts).zip(shares);
    let mut widths: Vec<f32> =
        start.map(|((wide, least), share)| if *share > 0.0 { *least } else { *wide }).collect();
    let taken: f32 = widths.iter().sum();
    if taken > room {
        let give: f32 = widths.iter().zip(leasts).map(|(own, least)| own - least).sum();
        let part = if give > 0.0 { ((taken - room) / give).min(1.0) } else { 0.0 };
        for (own, least) in widths.iter_mut().zip(leasts) {
            *own -= (*own - least) * part;
        }
        return widths;
    }
    // One whose share is less than its least keeps its least, and the others share again.
    let mut open: Vec<bool> = shares.iter().map(|share| *share > 0.0).collect();
    loop {
        let (mut fixed, mut weight) = (0.0, 0.0);
        for ((width, share), is_open) in widths.iter().zip(shares).zip(&open) {
            if *is_open {
                weight += share;
            } else {
                fixed += width;
            }
        }
        let mut is_settled = true;
        let parts = widths.iter_mut().zip(leasts).zip(shares).zip(&mut open);
        for (((width, least), share), is_open) in parts.filter(|(_, is_open)| **is_open) {
            *width = (room - fixed).max(0.0) * share / weight;
            if *width < *least {
                (*width, *is_open, is_settled) = (*least, false, false);
                break;
            }
        }
        if is_settled {
            return widths;
        }
    }
}

/// The first letters of the first two words of `name`.
fn initials(name: &str) -> String {
    let letters = name.split_whitespace().filter_map(|word| word.chars().next());
    letters.filter(|letter| letter.is_alphanumeric()).take(2).flat_map(char::to_uppercase).collect()
}

impl<'a> Drawer<'a> {
    pub(crate) fn new(canvas: Canvas, pictures: &'a dyn Pictures) -> Self {
        Self { canvas, words: Words::new(), pictures }
    }

    pub(crate) fn finish(self) -> Image {
        self.canvas.finish()
    }

    fn lines(&mut self, (words, style): (&str, TextStyle), look: &Look, room: f32) -> Vec<Line> {
        let is_one = look.is_one_line || !matches!(style, TextStyle::Body | TextStyle::Small);
        self.words.lines(words, set(style, look), room, is_one)
    }

    /// How wide `node` would like to be.
    fn wide(&mut self, node: &Node) -> f32 {
        let most = length(node.look.max_width).unwrap_or(f32::INFINITY);
        if let Some(width) = length(node.look.width) {
            return width.min(most);
        }
        // Words get a hair more, so that they fit when they are broken for this width.
        let own = match &node.kind {
            Kind::Text { text, style } => {
                let lines = self.lines((text, *style), &node.look, f32::INFINITY);
                Words::size(&lines, set(*style, &node.look))[0] + 0.1
            }
            Kind::Icon(_) => length(node.look.height).unwrap_or(ICON),
            Kind::Picture(picture) => picture_size(node, picture, f32::INFINITY)[0],
            Kind::Chip { text, icon } => {
                let lines = self.words.lines(text, CHIP, f32::INFINITY, true);
                let icon = if icon.is_some() { CHIP_ICON + CHIP_GAP } else { 0.0 };
                Words::size(&lines, CHIP)[0] + 0.1 + icon + 2.0 * CHIP_PAD[0]
            }
            Kind::Drawing(drawing) => length(Some(drawing.size[0])).unwrap_or(0.0),
            Kind::Progress(_) => 4.0 * PICTURE,
            Kind::Spacer | Kind::Divider => 0.0,
            Kind::Row | Kind::Wrap => {
                let all: f32 = node.children.iter().map(|child| self.wide(child)).sum();
                all + gaps(node, node.children.len())
            }
            Kind::Grid { columns } => {
                let columns = usize::from(*columns).min(node.children.len());
                #[expect(clippy::cast_precision_loss, reason = "the columns of a grid")]
                let all = self.widest(node) * columns as f32;
                all + gaps(node, columns)
            }
            _ => self.widest(node),
        };
        (own + 2.0 * pad(node)).min(most)
    }

    fn widest(&mut self, node: &Node) -> f32 {
        node.children.iter().map(|child| self.wide(child)).fold(0.0, f32::max)
    }

    /// How high `node` is at `width`.
    fn high(&mut self, node: &Node, width: f32) -> f32 {
        if let Some(height) = length(node.look.height) {
            return height;
        }
        let inner = (width - 2.0 * pad(node)).max(0.0);
        let own = match &node.kind {
            Kind::Text { text, style } => {
                let lines = self.lines((text, *style), &node.look, inner);
                Words::size(&lines, set(*style, &node.look))[1]
            }
            Kind::Icon(_) => length(node.look.width).unwrap_or(ICON),
            Kind::Picture(picture) => picture_size(node, picture, inner)[1],
            Kind::Chip { .. } => CHIP.line + 2.0 * CHIP_PAD[1],
            Kind::Drawing(drawing) => {
                let [own, height] = drawing.size.map(|side| length(Some(side)).unwrap_or(0.0));
                if own > inner { height * inner / own } else { height }
            }
            Kind::Progress(_) => PROGRESS,
            Kind::Spacer => 0.0,
            Kind::Divider => 1.0,
            Kind::Row => {
                let widths = self.row(node, inner);
                let all = node.children.iter().zip(widths);
                all.map(|(child, width)| self.high(child, width)).fold(0.0, f32::max)
            }
            Kind::Wrap => {
                let placed = self.wrapped(node, inner);
                placed.iter().map(|rect| rect.at[1] + rect.size[1]).fold(0.0, f32::max)
            }
            Kind::Grid { columns } => {
                let (columns, cell) = grid(*columns, inner, gap(node));
                let rows: Vec<f32> =
                    node.children.chunks(columns).map(|row| self.highest(row, cell)).collect();
                rows.iter().sum::<f32>() + gaps(node, rows.len())
            }
            Kind::Stack => self.highest(&node.children, inner),
            _ => {
                let mut all = 0.0;
                for child in &node.children {
                    let width = self.across(node.look.align, child, inner);
                    all += self.high(child, width);
                }
                all + gaps(node, node.children.len())
            }
        };
        own + 2.0 * pad(node)
    }

    fn highest(&mut self, nodes: &[Node], width: f32) -> f32 {
        nodes.iter().map(|node| self.high(node, width)).fold(0.0, f32::max)
    }

    /// The width of a part of a column `room` wide.
    fn across(&mut self, align: Align, node: &Node, room: f32) -> f32 {
        let own = length(node.look.width).or(length(node.look.max_width));
        let most = own.unwrap_or(f32::INFINITY).min(room);
        if align == Align::Stretch || (align == Align::Auto && is_block(node)) {
            return most;
        }
        self.wide(node).min(most)
    }

    fn row(&mut self, node: &Node, room: f32) -> Vec<f32> {
        let room = (room - gaps(node, node.children.len())).max(0.0);
        let natural: Vec<f32> = node.children.iter().map(|child| self.wide(child)).collect();
        let least = |child: &Node, wide: f32| match child.kind {
            _ if child.look.width.is_some() => wide,
            Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => wide,
            _ => wide.min(WORDS),
        };
        let leasts: Vec<f32> =
            node.children.iter().zip(&natural).map(|(child, wide)| least(child, *wide)).collect();
        let shares: Vec<f32> = node.children.iter().map(grows).collect();
        shared(&natural, &leasts, &shares, room)
    }

    /// The places of a wrap's parts in `room`, from its top left corner.
    fn wrapped(&mut self, node: &Node, room: f32) -> Vec<Rect> {
        let gap = gap(node);
        let mut placed: Vec<Rect> = Vec::new();
        let (mut at, mut start, mut line) = ([0.0, 0.0], 0, 0.0_f32);
        let settle = |parts: Option<&mut [Rect]>, line: f32| {
            for rect in parts.into_iter().flatten() {
                rect.at[1] += (line - rect.size[1]) / 2.0;
            }
        };
        for child in &node.children {
            let width = self.wide(child).min(room);
            let height = self.high(child, width);
            if at[0] > 0.0 && at[0] + width > room + 0.5 {
                settle(placed.get_mut(start..), line);
                start = placed.len();
                at = [0.0, at[1] + line + gap];
                line = 0.0;
            }
            placed.push(Rect::new(at, [width, height]));
            at[0] += width + gap;
            line = line.max(height);
        }
        settle(placed.get_mut(start..), line);
        placed
    }

    /// Draws `node` over `rect`. Lines of words shorter than it stand `beside` of the way to its
    /// right edge.
    pub(crate) fn draw(&mut self, node: &Node, rect: Rect, beside: f32) {
        if rect.size.iter().any(|side| *side <= 0.0) {
            return;
        }
        if matches!(node.kind, Kind::Card) {
            self.canvas.rect(rect, ROUND[0], dark::PANEL);
            self.canvas.edge(rect, ROUND[0], (1.0, dark::LINE));
        }
        let inner = rect.shrunk(pad(node));
        let [width, height] = inner.size;
        match &node.kind {
            Kind::Text { text, style } => {
                let lines = self.lines((text, *style), &node.look, width);
                let set = set(*style, &node.look);
                let path = self.words.outline(&lines, set, (inner.at, width, beside));
                self.canvas.fill(path.as_ref(), ink(Some(*style), &node.look));
            }
            Kind::Icon(icon) => self.canvas.icon(&icon.0, inner, ink(None, &node.look)),
            Kind::Picture(picture) => {
                self.picture(picture, inner, (node.look.is_round, &node.look.hint));
            }
            Kind::Chip { text, icon } => self.chip(node, (text, icon.as_ref()), inner),
            Kind::Drawing(drawing) => self.shapes(drawing, inner),
            Kind::Divider => self.canvas.rect(inner, 0.0, dark::LINE),
            Kind::Progress(part) => {
                let part = part.filter(|part| part.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
                self.canvas.rect(inner, height, dark::CONTROL);
                let done = Rect::new(inner.at, [width * part, height]);
                self.canvas.rect(done, height, tone(node.look.tone).unwrap_or(dark::ACCENT));
            }
            Kind::Row => self.draw_row(node, inner),
            Kind::Wrap => {
                for (child, place) in node.children.iter().zip(self.wrapped(node, width)) {
                    let at = [inner.at[0] + place.at[0], inner.at[1] + place.at[1]];
                    self.draw(child, Rect::new(at, place.size), 0.0);
                }
            }
            Kind::Grid { columns } => {
                let (columns, cell) = grid(*columns, width, gap(node));
                let mut y = inner.at[1];
                for row in node.children.chunks(columns) {
                    let (mut x, high) = (inner.at[0], self.highest(row, cell));
                    for child in row {
                        self.draw(child, Rect::new([x, y], [cell, high]), 0.0);
                        x += cell + gap(node);
                    }
                    y += high + gap(node);
                }
            }
            Kind::Stack => self.draw_stack(node, inner),
            Kind::Spacer => {}
            _ => self.draw_column(node, inner),
        }
    }

    fn draw_row(&mut self, node: &Node, inner: Rect) {
        let ([mut x, top], [width, height]) = (inner.at, inner.size);
        for (child, own) in node.children.iter().zip(self.row(node, width)) {
            let (high, share) = match node.look.align {
                Align::Stretch => (height, 0.0),
                Align::Auto => (self.high(child, own).min(height), 0.5),
                align => (self.high(child, own).min(height), before(align)),
            };
            let place = Rect::new([x, top + (height - high) * share], [own, high]);
            self.draw(child, place, 0.0);
            x += own + gap(node);
        }
    }

    /// The parts over each other. A picture and a drawing fill the place, and so does every other
    /// part unless it names a size, or it or the stack an alignment: then it is as large as it
    /// likes and stands there.
    fn draw_stack(&mut self, node: &Node, inner: Rect) {
        let ([left, top], [width, height]) = (inner.at, inner.size);
        for child in &node.children {
            let is_sized = child.look.width.is_some() || child.look.height.is_some();
            let align = match child.look.align {
                Align::Center | Align::End => child.look.align,
                _ => node.look.align,
            };
            let is_filling = match child.kind {
                Kind::Picture(_) | Kind::Drawing(_) => true,
                _ => matches!(align, Align::Auto | Align::Stretch),
            };
            let (wide, high) = if is_sized || !is_filling {
                let wide = self.wide(child).min(width);
                (wide, self.high(child, wide).min(height))
            } else {
                (width, height)
            };
            let share = if align == Align::Auto { 0.5 } else { before(align) };
            let at = [left + (width - wide) * share, top + (height - high) * share];
            self.draw(child, Rect::new(at, [wide, high]), 0.0);
        }
    }

    fn draw_column(&mut self, node: &Node, inner: Rect) {
        let ([left, mut y], [width, height]) = (inner.at, inner.size);
        let align = node.look.align;
        let mut sizes = Vec::with_capacity(node.children.len());
        for child in &node.children {
            let own = self.across(align, child, width);
            let is_filled = grows(child) > 0.0 && is_open(child) && child.look.height.is_none();
            sizes.push([own, if is_filled { 0.0 } else { self.high(child, own) }]);
        }
        let taken: f32 = sizes.iter().map(|size| size[1]).sum();
        let free = (height - taken - gaps(node, sizes.len())).max(0.0);
        let weight: f32 = node.children.iter().map(grows).sum();
        for (child, [own, mut high]) in node.children.iter().zip(sizes) {
            if weight > 0.0 {
                high += free * grows(child) / weight;
            }
            let place = Rect::new([left + (width - own) * before(align), y], [own, high]);
            self.draw(child, place, before(align));
            y += high + gap(node);
        }
    }

    fn chip(&mut self, node: &Node, (text, icon): (&str, Option<&Icon>), rect: Rect) {
        let own = tone(node.look.tone);
        // A tone lies over the chip's own surface, so the word reads on any picture.
        self.canvas.rect(rect, rect.size[1] / 2.0, dark::CONTROL);
        if let Some(ink) = own {
            self.canvas.rect(rect, rect.size[1] / 2.0, faded(ink, 0.16));
        }
        let ink = own.unwrap_or(dark::TEXT);
        let (mut x, end) = (rect.at[0] + CHIP_PAD[0], rect.at[0] + rect.size[0] - CHIP_PAD[0]);
        if let Some(icon) = icon {
            let place = Rect::new([x, rect.at[1]], [CHIP_ICON, rect.size[1]]);
            self.canvas.icon(&icon.0, place, ink);
            x += CHIP_ICON + CHIP_GAP;
        }
        let room = (end - x).max(0.0);
        let lines = self.words.lines(text, CHIP, room, true);
        let y = rect.at[1] + (rect.size[1] - CHIP.line) / 2.0;
        let path = self.words.outline(&lines, CHIP, ([x, y], room, 0.0));
        self.canvas.fill(path.as_ref(), ink);
    }

    /// A picture over `rect` with the corners pictures of its height have.
    fn picture(&mut self, picture: &Picture, rect: Rect, (is_round, name): (bool, &str)) {
        let round = match rect.size[1] {
            _ if is_round => f32::INFINITY,
            high if high <= PICTURE => ROUND[2],
            // One as high as the whole picture has the picture's own edges.
            high if high >= crate::HIGH => 0.0,
            _ => ROUND[1],
        };
        self.placed((picture, name), rect, round);
    }

    /// Puts a picture over `rect`; where there is none, the first letters of its name on a quiet
    /// surface.
    pub(crate) fn placed(&mut self, (picture, name): (&Picture, &str), rect: Rect, round: f32) {
        let name = match picture {
            Picture::Letters(name) => name,
            _ => name,
        };
        if let Some(image) = self.pictures.picture(picture) {
            return self.canvas.picture(&image, rect, round);
        }
        self.canvas.rect(rect, round, dark::CONTROL);
        let size = (rect.size[1] * 0.4).min(24.0);
        let set = Set { size, line: size * 1.4, weight: 600 };
        let lines = self.words.lines(&initials(name), set, rect.size[0], true);
        let at = [rect.at[0], rect.centre()[1] - set.line / 2.0];
        let path = self.words.outline(&lines, set, (at, rect.size[0], 0.5));
        self.canvas.fill(path.as_ref(), dark::MUTED);
    }

    /// A line through `path` with round ends, or, when `is_part`, with none: round ends would
    /// show as dots where two clear parts of one line meet.
    pub(crate) fn line(
        &mut self,
        path: Option<&resvg::tiny_skia::Path>,
        (width, ink): (f32, Ink),
        is_part: bool,
    ) {
        let cap = if is_part { LineCap::Butt } else { LineCap::Round };
        self.canvas.stroke(path, (width, cap), ink);
    }
}
