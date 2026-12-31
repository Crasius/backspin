//! A picture as a painter of views ([`bsp_view::Stage`]): letters as outlines and pixels, and no
//! hands. Where everything stands the core says, for a cover as for the app's own views.
//!
//! The view is [`bsp_view::plain`] before it comes here, so of the parts a painter brings itself
//! only the chip is asked for: this one draws no controls. Nothing stands over a picture, so what
//! opens over a view is left out.

use std::any::Any;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing;
use backspin_contract::link::Cause;
use backspin_contract::view::{
    Align, Axis, Cursor, Icon, Keys, Kind, Node, Picture, Shows, TextStyle, Tone, Value, WordLine,
};
use bsp_view::{
    Carried, Color, Event, Floating, Group, Id, Letters, Measured, Paint, Piece, Pos, Reach,
    Rect as Room, Rgba, Role, Round, Scrolled, Size, Slide, Stage, Surface, Touch, View, World,
    look,
};

use crate::canvas::{Canvas, Corners, Ink, Rect, dark, faded, tone};
use crate::mesh::{self, Mesh, Pictured};
use crate::pieces::{self, Own};
use crate::shapes;
use crate::text::{Line, Set, Words, file_of};
use crate::{Image, Pictures};

const CHIP: Set = Set { size: 12.0, line: 16.0, weight: 500, ..Set::PLAIN };
const CHIP_PAD: [f32; 2] = [8.0, 3.0];
const CHIP_ICON: f32 = 14.0;
const CHIP_GAP: f32 = 4.0;
/// A section's title.
const TITLE: Set = Set { size: 13.0, line: 16.0, weight: 600, ..Set::PLAIN };
/// Words get a hair more room than they measure, so that they fit when they are broken for it.
const HAIR: f32 = 0.1;
/// A line under words or through them: how thick, and how far from the line of writing it stands, in
/// shares of their size.
const LINE: f32 = 1.0;
const UNDER: f32 = 0.16;
const THROUGH: f32 = -0.26;

pub(crate) struct Drawer<'a> {
    pub canvas: Canvas,
    pub words: Words,
    pictures: &'a dyn Pictures,
}

/// The set of all that says none of its own.
const fn plain(own: &bsp_view::Words<'_>) -> Set {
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
    let weight = if own.is_strong && weight < 600 { 600 } else { weight };
    Set { size, line, weight, ..Set::PLAIN }
}

/// The set of words of which `said` is said, and the file of their face where it is not the app's.
fn set(
    own: &bsp_view::Words<'_>,
    said: &backspin_contract::view::Letters,
) -> (Set, Option<&'static str>) {
    let mut set = plain(own);
    if let Some(size) = said.size.filter(|own| own.is_finite()) {
        // Of letters higher than two pictures nothing could be read.
        let size = size.clamp(1.0, 2.0 * crate::HIGH);
        (set.size, set.line) = (size, set.line * size / set.size);
    }
    set.weight = said.weight.unwrap_or(set.weight).clamp(100, 900);
    set.spacing = said.spacing.filter(|own| own.is_finite()).unwrap_or(0.0);
    set.is_slanted = said.is_slanted.unwrap_or(false);
    (set, file_of(said.face.unwrap_or_default(), set.weight >= 600))
}

/// The pieces of words, each with its set.
fn owns<'a>(own: &bsp_view::Words<'a>) -> Vec<Own<'a>> {
    let piece = |piece: &'a Piece<'a>| {
        let mut said = own.set;
        said.lay(piece.set);
        let (set, file) = set(own, &said);
        (piece, set, file)
    };
    own.pieces.iter().map(piece).collect()
}

/// How much of the room beside a line stands before it.
fn beside(own: &bsp_view::Words<'_>, is_centred: bool) -> f32 {
    match own.set.stands {
        Some(Align::Start) => 0.0,
        Some(Align::Center) => 0.5,
        Some(Align::End) => 1.0,
        _ if is_centred => 0.5,
        _ => 0.0,
    }
}

/// How many lines words may have.
fn most(own: &bsp_view::Words<'_>) -> usize {
    own.set.most_lines.map_or(usize::MAX, |own| usize::from(own.max(1)))
}

fn corners(round: Round) -> Corners {
    if let Round::Own(own) = round { own.map(f32::from).into() } else { round.radius().into() }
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
        Color::Ground => dark::GROUND,
        Color::Own(own) => own.0,
    }
}

/// A room of the core as the canvas has it.
pub(crate) fn area(room: Room) -> Rect {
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
        let beside = beside(own, is_centred);
        if !own.pieces.is_empty() {
            return self.pieced(own, (room, beside));
        }
        let (set, file) = set(own, &own.set);
        self.words.begin_with(file);
        let lines = self.broken(own, set, room.width());
        let [width, height] = Words::size(&lines, set);
        let at = stands(room, [width, height], beside);
        let path = self.words.outline(&lines, set, (at, width, beside));
        self.words.begin_with(None);
        self.canvas.fill(path.as_ref(), ink(own.color));
    }

    /// Words of one set in a room `width` wide.
    fn broken(&mut self, own: &bsp_view::Words<'_>, set: Set, width: f32) -> Vec<Line> {
        let room = width + HAIR;
        let mut lines = self.words.lines(own.text, set, room, own.is_one_line);
        self.words.at_most(&mut lines, most(own), set, room);
        lines
    }

    /// Words of several pieces: their grounds, their icons, their letters and the lines at them.
    fn pieced(&mut self, own: &bsp_view::Words<'_>, (room, beside): (Room, f32)) {
        let pieces = owns(own);
        for part in self.parts(own, &pieces, (room, beside)) {
            let own = pieces.get(part.piece).or(pieces.last());
            let Some((piece, set, _)) = own else { continue };
            let ([left, top], [width, height]) = (part.at, part.size);
            let icon = piece.icon.filter(|_| part.is_first);
            let side = pieces::side(*set);
            let before = if icon.is_some() { side + look::PIECE_GAP } else { 0.0 };
            // The ellipsis of a line that was cut is only letters.
            let is_dots = part.piece >= pieces.len();
            if let Some(Rgba(fill)) = piece.fill.filter(|_| !is_dots) {
                let ground = Rect::new(
                    [left - look::PIECE_PAD - before, top],
                    [width + before + 2.0 * look::PIECE_PAD, height],
                );
                self.canvas.rect(ground, Round::Tile.radius(), fill);
            }
            let ink = ink(piece.color);
            if let Some(icon) = icon {
                let place = Rect::new([left - before, top], [side, height]);
                self.canvas.icon(&icon.0, place, ink);
            }
            self.canvas.fill(part.path.as_ref(), ink);
            let at = match piece.line {
                Some(WordLine::Under) => UNDER,
                Some(WordLine::Through) => THROUGH,
                None => continue,
            };
            if !is_dots {
                let line = Rect::new([left, part.base + at * set.size - LINE / 2.0], [width, LINE]);
                self.canvas.rect(line, 0.0, ink);
            }
        }
    }

    /// Where the pieces of words are, once for every line they are on.
    fn parts(
        &mut self,
        own: &bsp_view::Words<'_>,
        pieces: &[Own<'_>],
        (room, beside): (Room, f32),
    ) -> Vec<pieces::Part> {
        let how = (own.is_one_line, most(own));
        let laid = pieces::lay(&mut self.words, pieces, room.width() + HAIR, how);
        let at = stands(room, laid.size, beside);
        laid.parts(&self.words, pieces, (at, laid.size[0], beside))
    }

    /// A form of the add-on's own.
    fn surface(&mut self, own: &Surface) {
        let light = (self.canvas.per_point(), Rgba(dark::SHADOW));
        let mut all = Mesh::default();
        mesh::surface(&mut all, own, light, &mut |before, pictured| {
            self.canvas.mesh(before, [0.0; 2]);
            before.clear();
            self.pictured(pictured);
        });
        self.canvas.mesh(&all, [0.0; 2]);
    }

    /// A ground that is a picture; a quiet surface where there is none.
    fn pictured(&mut self, mut own: Pictured<'_>) {
        if let Some(image) = self.pictures.picture(own.picture) {
            return self.canvas.pictured(&own, &image);
        }
        let [red, green, blue, _] = dark::RAISE;
        for vertex in &mut own.mesh.vertices {
            vertex.colour = [red, green, blue, vertex.colour[3]];
        }
        self.canvas.mesh(&own.mesh, [0.0; 2]);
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
    pub(crate) fn placed(
        &mut self,
        (picture, name): (&Picture, &str),
        rect: Rect,
        round: impl Into<Corners>,
    ) {
        if let Some(image) = self.pictures.picture(picture) {
            return self.canvas.picture(&image, rect, round);
        }
        self.canvas.rect(rect, round, dark::FIELD);
        let size = (rect.size[1] * 0.4).min(24.0);
        let set = Set { size, line: size * 1.4, weight: 600, ..Set::PLAIN };
        let lines = self.words.lines(&look::initials(name), set, rect.size[0], true);
        let at = [rect.at[0], rect.centre()[1] - set.line / 2.0];
        let path = self.words.outline(&lines, set, (at, rect.size[0], 0.5));
        self.canvas.fill(path.as_ref(), dark::MUTED);
    }

    fn bar(&mut self, part: Option<f32>, rect: Rect, ink: Ink) {
        let [width, height] = rect.size;
        self.canvas.rect(rect, height, dark::LINE_STRONG);
        let part = part.filter(|part| part.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
        self.canvas.rect(Rect::new(rect.at, [width * part, height]), height, ink);
    }
}

/// Where words of this size stand in `room`, with `beside` of what they leave before them.
fn stands(room: Room, [width, height]: [f32; 2], beside: f32) -> [f32; 2] {
    let at = look::words_at(room, Size::new(width, height), (0.25..0.75).contains(&beside));
    let left = if beside > 0.75 { room.max.x - width } else { at.x };
    [left, at.y]
}

impl<'d> Stage<'d> for Drawer<'_> {
    type Floor = ();

    fn measure(&mut self, (): &(), own: &bsp_view::Words<'_>, width: f32) -> Measured {
        if !own.pieces.is_empty() {
            let how = (own.is_one_line, most(own));
            let laid = pieces::lay(&mut self.words, &owns(own), width + HAIR, how);
            let size = Size::new(laid.size[0], laid.size[1]);
            return Measured { size, baseline: laid.baseline(), lines: laid.lines() };
        }
        let (set, file) = set(own, &own.set);
        self.words.begin_with(file);
        let lines = self.broken(own, set, width);
        let baseline = self.words.baseline(set);
        self.words.begin_with(None);
        let [width, height] = Words::size(&lines, set);
        // Without a letter there is still the line it would stand in.
        let size = Size::new(width, height.max(set.line));
        Measured { size, baseline, lines: lines.len().max(1) }
    }

    fn pieces(
        &mut self,
        (): &(),
        own: &bsp_view::Words<'_>,
        room: Room,
        is_centred: bool,
    ) -> Vec<(usize, Room)> {
        let pieces = owns(own);
        let parts = self.parts(own, &pieces, (room, beside(own, is_centred)));
        let place = |part: &pieces::Part| {
            let ([left, top], [width, height]) = (part.at, part.size);
            (part.piece, Room::sized(Pos::new(left, top), Size::new(width, height)))
        };
        parts.iter().filter(|part| part.piece < pieces.len()).map(place).collect()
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
                self.canvas.rect(area(rect), corners(round), ink(fill));
                if let Some((width, color)) = edge {
                    self.canvas.edge(area(rect), corners(round), (width, ink(color)));
                }
            }
            Paint::Card { rect } => {
                self.canvas.rect(area(rect), f32::from(look::SURFACE_CORNER), dark::PANEL);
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
                let is_all = rect.height() >= crate::HIGH;
                let round = if is_all { 0.0.into() } else { corners(round) };
                self.placed((picture, name), area(rect), round);
            }
            Paint::Shapes { shapes, frame, ink } => self.shapes(shapes, &frame, ink),
            Paint::Surface(own) => self.surface(own),
            Paint::Chip { text, icon, tone: own, rect, .. } => {
                self.chip((text, icon), tone(own), area(rect));
            }
            Paint::Bar { part, rect, color, .. } => {
                self.bar(part, area(rect), color.map_or(dark::ACCENT, |own| own.0));
            }
            // What is on its way, and a code to scan, are not in a plain view; no hand is there.
            Paint::Skeleton { .. } | Paint::Code { .. } | Paint::Felt { .. } => {}
        }
    }

    fn tint(&self, own: Color) -> Rgba {
        Rgba(ink(own))
    }

    fn color(&self, own: drawing::Color) -> Rgba {
        Rgba(shapes::ink(own, dark::TEXT))
    }

    fn group(
        view: &mut View<'d, Self>,
        on: &mut (),
        group: &Group,
        then: impl FnOnce(&mut View<'d, Self>, &mut ()),
    ) {
        let before = view.stage.canvas.group(group);
        match group.cut {
            Some(cut) => Self::cut(view, on, cut, then),
            None => then(view, on),
        }
        view.stage.canvas.group_ends(before);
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
        scroll: Scrolled<'_>,
        long: impl FnOnce(&mut View<'d, Self>, &(), f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut (), Room),
    ) {
        let room = scroll.rect;
        let whole = match scroll.how.way {
            Axis::Down => room.with_bottom(room.min.y + long(view, on, room.width())),
            Axis::Across => room.with_right(room.min.x + long(view, on, room.height())),
        };
        Self::cut(view, on, room, |view, on| draw(view, on, whole));
    }

    fn seen(&self, (): &()) -> Room {
        let [width, height] = self.canvas.size();
        Room::sized(Pos::new(0.0, 0.0), Size::new(width, height))
    }

    fn window(&self, (): &()) -> Room {
        self.seen(&())
    }

    fn above(
        _: &mut View<'d, Self>,
        (): &mut (),
        _: Floating,
        _: impl FnOnce(&mut View<'d, Self>, &mut ()),
    ) {
    }

    fn closes(&mut self, (): &(), _: Floating) -> bool {
        false
    }

    fn touch(&mut self, (): &mut (), _: &Reach<'d>) -> Touch {
        Touch::default()
    }

    fn carried(&self, (): &()) -> Option<Arc<Carried>> {
        None
    }

    fn events(&mut self, (): &()) -> Vec<Event> {
        Vec::new()
    }

    fn pointer(&self, (): &()) -> Option<Pos> {
        None
    }

    fn is_free(&self, (): &(), _: Pos) -> bool {
        false
    }

    fn keys(&self, (): &()) -> Keys {
        Keys::default()
    }

    fn key(&mut self, (): &(), _: &str, _: &dyn Fn(Keys) -> bool) -> Option<Keys> {
        None
    }

    fn focus(&self, (): &()) -> Option<(Room, bool)> {
        None
    }

    fn has_focus(&self, (): &(), _: Id) -> bool {
        false
    }

    fn focus_on(&mut self, (): &(), _: Id) {}

    fn cursor(&mut self, (): &(), _: Cursor) {}

    fn scroll_to(&mut self, (): &mut (), _: Room) {}

    fn slide(&mut self, (): &mut (), _: Id, slide: Slide) -> f32 {
        slide.first
    }

    fn came(&mut self, (): &(), _: Id) -> Option<bool> {
        None
    }

    fn says(&mut self, (): &mut (), _: Room, _: Role, _: &str) {}

    fn recall<T: Any + Clone + Send + Sync>(&self, (): &(), _: Id) -> Option<T> {
        None
    }

    fn keep<T: Any + Clone + Send + Sync>(&mut self, (): &(), _: Id, _: Option<T>) {}

    /// Nothing moves in it: it shows what a motion comes to.
    fn world(&self, (): &()) -> World {
        World { place: self.seen(&()).size(), is_still: true, ..World::default() }
    }

    fn again(&mut self, (): &(), _: f64) {}

    fn number(&self, own: f64, digits: u8) -> String {
        format!("{own:.*}", usize::from(digits))
    }

    fn point(&self) -> char {
        '.'
    }

    fn send(&mut self, _: u32, _: Value, _: Cause) {}

    fn keep_typed(&mut self, (): &(), _: &[String]) {}

    fn opens_under(&mut self, _: Id, _: Room) {}

    fn show(&mut self, _: &Shows) {}

    fn is_shown(&self, _: &Shows) -> bool {
        false
    }

    fn is_picked(&self, _: ClipId) -> bool {
        false
    }

    fn shown_count(&self) -> String {
        String::new()
    }
}
