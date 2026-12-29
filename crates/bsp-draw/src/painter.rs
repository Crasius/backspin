//! A picture as a painter of views ([`bsp_view::Stage`]): letters as outlines and pixels, and no
//! hands. Where everything stands the core says, for a cover as for the app's own views.
//!
//! The view is [`bsp_view::plain`] before it comes here, so of the parts a painter brings itself
//! only the chip is asked for: this one draws no controls.

use std::any::Any;

use backspin_contract::view::{Icon, Kind, Node, Picture, Shows, TextStyle, Tone, Value};
use bsp_view::{
    Color, Id, Letters, Measured, Paint, Pos, Reach, Rect as Room, Role, Size, Slide, Stage, Touch,
    View, look,
};

use crate::canvas::{Canvas, Ink, Rect, dark, faded, tone};
use crate::text::{Set, Words};
use crate::{Image, Pictures};

const CHIP: Set = Set { size: 12.0, line: 16.0, weight: 500 };
const CHIP_PAD: [f32; 2] = [8.0, 3.0];
const CHIP_ICON: f32 = 14.0;
const CHIP_GAP: f32 = 4.0;
/// A section's title.
const TITLE: Set = Set { size: 13.0, line: 16.0, weight: 600 };
/// Words get a hair more room than they measure, so that they fit when they are broken for it.
const HAIR: f32 = 0.1;

pub(crate) struct Drawer<'a> {
    pub canvas: Canvas,
    pub words: Words,
    pictures: &'a dyn Pictures,
}

const fn set(own: &bsp_view::Words<'_>) -> Set {
    let (size, line, weight) = match own.letters {
        Letters::Style(TextStyle::Body) => (13.0, 18.0, 400),
        Letters::Style(TextStyle::Small) => (12.0, 16.0, 400),
        Letters::Style(TextStyle::Label) => (14.0, 20.0, 500),
        Letters::Style(TextStyle::Heading) => (15.0, 20.0, 600),
        Letters::Style(TextStyle::Lead) => (16.0, 22.0, 600),
        Letters::Style(TextStyle::Title) => (22.0, 30.0, 700),
        Letters::Style(TextStyle::Display) => (24.0, 30.0, 700),
        Letters::Figure => (22.0, 30.0, 600),
    };
    Set { size, line, weight: if own.is_strong && weight < 600 { 600 } else { weight } }
}

const fn ink(color: Color) -> Ink {
    match color {
        Color::Clear => [0; 4],
        Color::Tone(Tone::Accent) => dark::ACCENT,
        Color::Tone(Tone::Good) => dark::GOOD,
        Color::Tone(Tone::Warning) => dark::WARNING,
        Color::Tone(Tone::Bad) => dark::BAD,
        Color::Text | Color::Inverse | Color::Tone(Tone::Neutral) => dark::TEXT,
        Color::Strong => dark::STRONG,
        Color::Muted => dark::MUTED,
        Color::Control => dark::CONTROL,
        Color::Panel => dark::PANEL,
        Color::Raise => dark::RAISE,
        Color::Line => dark::LINE,
    }
}

/// A room of the core as the canvas has it.
fn area(room: Room) -> Rect {
    Rect::new([room.min.x, room.min.y], [room.width(), room.height()])
}

fn around(center: Pos, side: f32) -> Rect {
    area(Room::around(center, Size::square(side)))
}

impl<'a> Drawer<'a> {
    pub(crate) fn new(canvas: Canvas, pictures: &'a dyn Pictures) -> Self {
        Self { canvas, words: Words::new(), pictures }
    }

    pub(crate) fn finish(self) -> Image {
        self.canvas.finish()
    }

    /// Words in `room`, from its left or in its middle.
    fn text(&mut self, own: &bsp_view::Words<'_>, room: Room, is_centred: bool) {
        let set = set(own);
        let lines = self.words.lines(own.text, set, room.width() + HAIR, own.is_one_line);
        let [width, height] = Words::size(&lines, set);
        let at = look::words_at(room, Size::new(width, height), is_centred);
        let beside = if is_centred { 0.5 } else { 0.0 };
        let path = self.words.outline(&lines, set, ([at.x, at.y], width, beside));
        self.canvas.fill(path.as_ref(), ink(own.color));
    }

    /// One line from the left of `rect`, in the middle of its height.
    fn line(&mut self, (text, set): (&str, Set), rect: Rect, color: Ink) {
        let ([left, top], [width, height]) = (rect.at, rect.size);
        let lines = self.words.lines(text, set, width, true);
        let at = [left, top + (height - set.line) / 2.0];
        let path = self.words.outline(&lines, set, (at, width, 0.0));
        self.canvas.fill(path.as_ref(), color);
    }

    fn chip_wide(&mut self, text: &str, icon: Option<&Icon>) -> f32 {
        let lines = self.words.lines(text, CHIP, f32::INFINITY, true);
        let icon = if icon.is_some() { CHIP_ICON + CHIP_GAP } else { 0.0 };
        Words::size(&lines, CHIP)[0] + HAIR + icon + 2.0 * CHIP_PAD[0]
    }

    fn chip(&mut self, (text, icon): (&str, Option<&Icon>), own: Option<Ink>, rect: Rect) {
        // A tone lies over the chip's own surface, so the word reads on any picture.
        self.canvas.rect(rect, rect.size[1] / 2.0, dark::FIELD);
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
        let label = Rect::new([x, rect.at[1]], [(end - x).max(0.0), rect.size[1]]);
        self.line((text, CHIP), label, ink);
    }

    /// Puts a picture over `rect`; where there is none, the first letters of its name on a quiet
    /// surface.
    pub(crate) fn placed(&mut self, (picture, name): (&Picture, &str), rect: Rect, round: f32) {
        if let Some(image) = self.pictures.picture(picture) {
            return self.canvas.picture(&image, rect, round);
        }
        self.canvas.rect(rect, round, dark::FIELD);
        let size = (rect.size[1] * 0.4).min(24.0);
        let set = Set { size, line: size * 1.4, weight: 600 };
        let lines = self.words.lines(&look::initials(name), set, rect.size[0], true);
        let at = [rect.at[0], rect.centre()[1] - set.line / 2.0];
        let path = self.words.outline(&lines, set, (at, rect.size[0], 0.5));
        self.canvas.fill(path.as_ref(), dark::MUTED);
    }

    fn bar(&mut self, part: Option<f32>, rect: Rect) {
        let [width, height] = rect.size;
        self.canvas.rect(rect, height, dark::LINE_STRONG);
        let part = part.filter(|part| part.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
        self.canvas.rect(Rect::new(rect.at, [width * part, height]), height, dark::ACCENT);
    }
}

impl<'d> Stage<'d> for Drawer<'_> {
    type Floor = ();

    fn measure(&mut self, (): &(), own: &bsp_view::Words<'_>, width: f32) -> Measured {
        let set = set(own);
        let lines = self.words.lines(own.text, set, width + HAIR, own.is_one_line);
        let [width, height] = Words::size(&lines, set);
        // Without a letter there is still the line it would stand in.
        let size = Size::new(width, height.max(set.line));
        Measured { size, baseline: self.words.baseline(set), lines: lines.len().max(1) }
    }

    fn own_wide(view: &mut View<'d, Self>, (): &(), node: &'d Node, _: Id) -> f32 {
        match &node.kind {
            Kind::Chip { text, icon } => view.stage.chip_wide(text, icon.as_ref()),
            _ => 0.0,
        }
    }

    fn own_high(_: &mut View<'d, Self>, (): &(), node: &'d Node, _: Id, _: f32) -> f32 {
        if matches!(node.kind, Kind::Chip { .. }) { CHIP.line + 2.0 * CHIP_PAD[1] } else { 0.0 }
    }

    fn own(_: &mut View<'d, Self>, (): &mut (), _: &'d Node, _: Id, _: Room) {}

    fn settings_high(_: &mut View<'d, Self>, (): &(), _: &[(&'d Node, Id)], _: f32) -> f32 {
        0.0
    }

    fn settings(_: &mut View<'d, Self>, (): &mut (), _: &[(&'d Node, Id)], _: Room) {}

    fn paint(&mut self, (): &mut (), what: Paint<'_>) {
        match what {
            Paint::Plate { rect, round, fill, edge, .. } => {
                self.canvas.rect(area(rect), round.radius(), ink(fill));
                if let Some((width, color)) = edge {
                    self.canvas.edge(area(rect), round.radius(), (width, ink(color)));
                }
            }
            Paint::Line { from, to, color } => {
                let line = Rect::new([from.x, from.y - 0.5], [to.x - from.x, 1.0]);
                self.canvas.rect(line, 0.0, ink(color));
            }
            Paint::Disc { center, radius, color } => {
                self.canvas.rect(around(center, 2.0 * radius), radius, ink(color));
            }
            Paint::Words { words, rect, is_centred, .. } => self.text(&words, rect, is_centred),
            Paint::Title { text, rect } => {
                let title = area(rect.with_bottom(rect.min.y + TITLE.line));
                self.line((text, TITLE), title, dark::MUTED);
            }
            Paint::Icon { icon, center, side, color, .. } => {
                self.canvas.icon(&icon.0, around(center, side), ink(color));
            }
            Paint::Picture { picture, rect, round, name } => {
                // One as high as the whole picture has the picture's own edges.
                let round = if rect.height() >= crate::HIGH { 0.0 } else { round.radius() };
                self.placed((picture, name), area(rect), round);
            }
            Paint::Drawing { drawing, rect } => self.shapes(drawing, area(rect)),
            Paint::Chip { text, icon, tone: own, rect, .. } => {
                self.chip((text, icon), tone(own), area(rect));
            }
            Paint::Bar { part, rect, .. } => self.bar(part, area(rect)),
            // What is on its way, and a code to scan, are not in a plain view.
            Paint::Skeleton { .. } | Paint::Code { .. } => {}
        }
    }

    fn inside(
        view: &mut View<'d, Self>,
        on: &mut (),
        _: &'d Node,
        _: Id,
        _: Room,
        then: impl FnOnce(&mut View<'d, Self>, &mut ()),
    ) {
        then(view, on);
    }

    fn cut(
        view: &mut View<'d, Self>,
        on: &mut (),
        room: Room,
        then: impl FnOnce(&mut View<'d, Self>, &mut ()),
    ) {
        let before = view.stage.canvas.window(area(room));
        then(view, on);
        view.stage.canvas.window_ends(before);
    }

    /// Shows its start: nobody scrolls a picture.
    fn scroll(
        view: &mut View<'d, Self>,
        on: &mut (),
        _: Id,
        room: Room,
        high: impl FnOnce(&mut View<'d, Self>, &(), f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut (), Room),
    ) {
        let whole = room.with_bottom(room.min.y + high(view, on, room.width()));
        Self::cut(view, on, room, |view, on| draw(view, on, whole));
    }

    fn seen(&self, (): &()) -> Room {
        let [width, height] = self.canvas.size();
        Room::sized(Pos::new(0.0, 0.0), Size::new(width, height))
    }

    fn touch(&mut self, (): &mut (), _: Reach<'d>) -> Touch {
        Touch::default()
    }

    fn slide(&mut self, (): &mut (), _: Id, slide: Slide) -> f32 {
        slide.width
    }

    fn came(&mut self, (): &(), _: Id) -> Option<bool> {
        None
    }

    fn says(&mut self, (): &mut (), _: Room, _: Role, _: &str) {}

    fn recall<T: Any + Clone + Send + Sync>(&self, (): &(), _: Id) -> Option<T> {
        None
    }

    fn keep<T: Any + Clone + Send + Sync>(&mut self, (): &(), _: Id, _: Option<T>) {}

    fn send(&mut self, _: u32, _: Value) {}

    fn keep_typed(&mut self, (): &(), _: &[String]) {}

    fn opens_under(&mut self, _: Id, _: Room) {}

    fn show(&mut self, _: &Shows) {}

    fn is_shown(&self, _: &Shows) -> bool {
        false
    }

    fn shown_count(&self) -> String {
        String::new()
    }
}
