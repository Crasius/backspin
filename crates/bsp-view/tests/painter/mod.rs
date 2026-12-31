//! The smallest painter there can be: letters of one width, a list of the words it drew as its
//! pixels, one pointer as its hand and a clock that stands until a test moves it. What it needs is
//! all a painter needs; a new one starts here.

#![allow(dead_code, reason = "each test file uses its part of it")]

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Color as Hue;
use backspin_contract::link::Cause;
use backspin_contract::view::{
    Button, Cursor, Keys, Kind, Node, On, Played, PlayerNow, Reaction, Shows, Steer, TextStyle,
    Value,
};
use bsp_view::{
    Carried, Color, Event, Floating, Group, Id, Landing, Measured, Paint, Pos, Probe, Reach, Rect,
    Rgba, Role, Scrolled, Size, Slide, Stage, Surface, Touch, View, Words, World,
};

pub const LETTER: f32 = 7.0;
pub const LINE: f32 = 16.0;
pub const CONTROL: f32 = 32.0;
pub const PAGE: Rect = Rect::new(Pos::new(0.0, 0.0), Pos::new(640.0, 480.0));

#[derive(Default)]
pub struct Tiny {
    pub drawn: Vec<(String, Rect)>,
    pub surfaces: Vec<Surface>,
    /// The groups something was drawn in.
    pub groups: Vec<Group>,
    /// How many places of something that is not here yet it drew.
    pub quiet: usize,
    /// What a finger reaches, from the bottom up, and what it is on in this frame. Who lies on top is
    /// known when a frame is over, so it is found in the one before.
    pub reached: Vec<(Id, Rect)>,
    lifted: Vec<(Id, Rect)>,
    pub pressed: Option<Id>,
    memory: HashMap<(Id, TypeId), Arc<dyn Any + Send + Sync>>,
    pub sent: Vec<(u32, Value)>,
    /// Who caused each of them.
    pub causes: Vec<Cause>,
    /// How its one player is in the frame, what that was told to do, and at which of its times the view
    /// changes.
    pub player: Option<PlayerNow>,
    pub steered: Vec<Steer>,
    pub changes_at: Vec<f64>,
    /// What the hand did for the next frame, and where it is.
    pub events: Vec<Event>,
    pub pointer: Option<Pos>,
    pub keys: Vec<(&'static str, Keys)>,
    /// What the hand carries, whether it lets go of it now, and what comes of that.
    pub carried: Option<Arc<Carried>>,
    pub lets_go: bool,
    pub landing: Option<Landing>,
    pub focus: Option<Id>,
    /// Where Tab stops, in the order it is drawn.
    stops: Vec<Id>,
    /// What stood over the view in the last frame.
    over: Option<Rect>,
    pub now: f64,
    pub width: f32,
    /// When it wants to be drawn again.
    pub due: Option<f64>,
    pub answers: u64,
    /// How much of what the user did the add-on is done with.
    pub heard: u64,
    /// The tool that watches, for the tests of one: a painter has no part in it.
    pub probe: Option<Rc<Probe>>,
}

/// What of a floor shows, and whether it lies over the others.
#[derive(Clone, Copy)]
pub struct Floor {
    pub seen: Rect,
    pub is_over: bool,
}

#[expect(clippy::cast_precision_loss, reason = "a few letters")]
fn long(text: &str) -> f32 {
    text.chars().count() as f32 * LETTER
}

/// What a node says itself, without its children.
fn own_words(node: &Node) -> String {
    Node::from(node.kind.clone()).words().join(" ")
}

fn read(words: &Words<'_>) -> String {
    let pieces: String = words.pieces.iter().map(|own| own.text.as_ref()).collect();
    format!("{}{pieces}", words.text)
}

impl Tiny {
    fn touched(&mut self, id: Id, rect: Rect) -> bool {
        self.reached.push((id, rect));
        self.pressed == Some(id)
    }

    /// Enter is pressed on it. Who else hears the key is the core's to say.
    fn enters(&self, id: Id) -> bool {
        self.focus == Some(id) && self.keys.iter().any(|(own, _)| *own == "Enter")
    }

    fn write(&mut self, text: &str, rect: Rect) {
        self.drawn.push((text.to_owned(), rect));
    }

    /// Where these words stand.
    pub fn at(&self, words: &str) -> Option<Rect> {
        self.drawn.iter().find(|(own, _)| own == words).map(|(_, rect)| *rect)
    }

    pub fn sees(&self, words: &str) -> bool {
        self.at(words).is_some()
    }
}

impl<'d> Stage<'d> for Tiny {
    type Floor = Floor;

    #[expect(clippy::cast_precision_loss, reason = "a few lines")]
    fn measure(&mut self, _: &Floor, words: &Words<'_>, width: f32) -> Measured {
        let widest = |own: &str, text: &str| long(own).max(long(text));
        let pieces: f32 = words.pieces.iter().map(|own| widest(&own.widest, &own.text)).sum();
        let (whole, width) = (long(words.text) + pieces, width.max(LETTER));
        let fits = |lines: &usize| words.is_one_line || whole <= *lines as f32 * width;
        let lines = (1..100).find(fits).unwrap_or(100);
        Measured { size: Size::new(whole.min(width), lines as f32 * LINE), baseline: 12.0, lines }
    }

    fn pieces(&mut self, _: &Floor, words: &Words<'_>, rect: Rect, _: bool) -> Vec<(usize, Rect)> {
        let mut left = rect.min.x;
        let place = |(at, own): (usize, &bsp_view::Piece<'_>)| {
            let own = Rect::sized(Pos::new(left, rect.min.y), Size::new(long(&own.text), LINE));
            left = own.max.x;
            (at, own)
        };
        words.pieces.iter().enumerate().map(place).collect()
    }

    fn own_wide(_: &mut View<'d, Self>, _: &Floor, node: &'d Node, _: Id) -> f32 {
        long(&own_words(node)) + LINE
    }

    fn own_high(view: &mut View<'d, Self>, on: &Floor, node: &'d Node, id: Id, width: f32) -> f32 {
        CONTROL + view.stacked(on, node, id, width)
    }

    /// A line of words that is pressed as one, over whatever lies in it.
    fn own(view: &mut View<'d, Self>, on: &mut Floor, node: &'d Node, id: Id, rect: Rect) {
        let line = rect.with_bottom(rect.max.y.min(rect.min.y + CONTROL));
        if view.keyed(node, id) {
            view.stage.stops.push(id);
        }
        let is_pressed = view.stage.touched(id, line) || view.stage.enters(id);
        if let Kind::Toggle { is_on, .. } = &node.kind {
            if is_pressed {
                let now = !view.shown(on, id, is_on);
                view.changed(on, id, (is_on, now));
                view.act(node, On::Change, Value::Bool(now));
            }
            let says = if view.shown(on, id, is_on) { "on" } else { "off" };
            view.stage.write(says, line);
        } else if is_pressed {
            view.clicked(on, node);
        }
        view.stage.write(&own_words(node), line);
        view.column(on, node, id, rect.with_top(line.max.y));
    }

    fn settings_high(
        view: &mut View<'d, Self>,
        on: &Floor,
        rows: &[(&'d Node, Id)],
        width: f32,
    ) -> f32 {
        rows.iter().map(|(node, id)| Self::own_high(view, on, node, *id, width)).sum()
    }

    fn settings(view: &mut View<'d, Self>, on: &mut Floor, rows: &[(&'d Node, Id)], rect: Rect) {
        let mut top = rect.min.y;
        for (node, id) in rows {
            let bottom = top + Self::own_high(view, on, node, *id, rect.width());
            Self::own(view, on, node, *id, rect.with_top(top).with_bottom(bottom));
            top = bottom;
        }
    }

    fn paint(&mut self, _: &mut Floor, what: Paint<'_>) {
        match what {
            Paint::Words { words, rect, .. } => {
                let own = read(&words);
                let wide = long(&own).min(rect.width());
                self.write(&own, rect.with_right(rect.min.x + wide));
            }
            Paint::Title { text, rect } | Paint::Chip { text, rect, .. } => self.write(text, rect),
            Paint::Skeleton { .. } => self.quiet += 1,
            Paint::Surface(own) => self.surfaces.push(own.clone()),
            Paint::Plate { .. }
            | Paint::Card { .. }
            | Paint::Felt { .. }
            | Paint::Line { .. }
            | Paint::Disc { .. }
            | Paint::Icon { .. }
            | Paint::Picture { .. }
            | Paint::Shapes { .. }
            | Paint::Bar { .. }
            | Paint::Code { .. } => {}
        }
    }

    fn tint(&self, _: Color) -> Rgba {
        Rgba([200, 200, 200, 255])
    }

    fn color(&self, own: Hue) -> Rgba {
        match own {
            Hue::Rgba(red, green, blue, alpha) => Rgba([red, green, blue, alpha]),
            _ => Rgba([200, 200, 200, 255]),
        }
    }

    fn group(
        view: &mut View<'d, Self>,
        on: &mut Floor,
        group: &Group,
        then: impl FnOnce(&mut View<'d, Self>, &mut Floor),
    ) {
        view.stage.groups.push(*group);
        let (drawn, reached) = (view.stage.drawn.len(), view.stage.reached.len());
        then(view, on);
        if group.opacity <= 0.0 {
            view.stage.drawn.truncate(drawn);
            view.stage.reached.truncate(reached);
        }
    }

    fn inside(
        view: &mut View<'d, Self>,
        on: &mut Floor,
        _: &'d Node,
        _: Id,
        _: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Floor),
    ) {
        then(view, on);
    }

    fn cut(
        view: &mut View<'d, Self>,
        on: &mut Floor,
        rect: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Floor),
    ) {
        then(view, &mut Floor { seen: on.seen.cut(rect), ..*on });
    }

    fn scroll(
        view: &mut View<'d, Self>,
        on: &mut Floor,
        scroll: Scrolled<'_>,
        long: impl FnOnce(&mut View<'d, Self>, &Floor, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Floor, Rect),
    ) {
        let rect = scroll.rect;
        let whole = rect.with_bottom(rect.min.y + long(view, on, rect.width()));
        Self::cut(view, on, rect, |view, on| draw(view, on, whole));
    }

    fn seen(&self, on: &Floor) -> Rect {
        on.seen
    }

    fn window(&self, _: &Floor) -> Rect {
        PAGE
    }

    fn above(
        view: &mut View<'d, Self>,
        _: &mut Floor,
        floating: Floating,
        then: impl FnOnce(&mut View<'d, Self>, &mut Floor),
    ) {
        view.stage.over = Some(floating.rect);
        let before = view.stage.reached.len();
        then(view, &mut Floor { seen: PAGE, is_over: true });
        // It lies over what is drawn after it too.
        let own = view.stage.reached.split_off(before);
        view.stage.lifted.extend(own);
    }

    fn closes(&mut self, _: &Floor, floating: Floating) -> bool {
        let is_beside = |at: Pos| !floating.rect.holds(at) && !floating.anchor.holds(at);
        self.events.iter().any(|own| match own {
            Event::Pressed(_, at, _) => is_beside(*at),
            Event::Gone => true,
            _ => false,
        })
    }

    fn touch(&mut self, _: &mut Floor, reach: &Reach<'d>) -> Touch {
        if reach.is_stop {
            self.stops.push(reach.id);
        }
        let is_clicked = self.touched(reach.id, reach.rect) || self.enters(reach.id);
        Touch { is_hovered: is_clicked, is_clicked, ..Touch::default() }
    }

    fn carried(&self, _: &Floor) -> Option<Arc<Carried>> {
        self.carried.clone()
    }

    fn events(&mut self, _: &Floor) -> Vec<Event> {
        self.events.clone()
    }

    fn pointer(&self, _: &Floor) -> Option<Pos> {
        self.pointer
    }

    fn is_free(&self, on: &Floor, at: Pos) -> bool {
        on.is_over || !self.over.is_some_and(|own| own.holds(at))
    }

    fn keys(&self, _: &Floor) -> Keys {
        Keys::default()
    }

    fn key(&mut self, _: &Floor, key: &str, takes: &dyn Fn(Keys) -> bool) -> Option<Keys> {
        let at = self.keys.iter().position(|(own, keys)| *own == key && takes(*keys))?;
        Some(self.keys.remove(at).1)
    }

    fn focus(&self, _: &Floor) -> Option<(Rect, bool)> {
        let all = self.reached.iter().chain(&self.lifted);
        let own = all.rev().find(|(id, _)| Some(*id) == self.focus)?;
        Some((own.1, true))
    }

    fn has_focus(&self, _: &Floor, id: Id) -> bool {
        self.focus == Some(id)
    }

    fn focus_on(&mut self, _: &Floor, id: Id) {
        self.focus = Some(id);
    }

    fn cursor(&mut self, _: &Floor, _: Cursor) {}

    fn scroll_to(&mut self, _: &mut Floor, _: Rect) {}

    fn slide(&mut self, _: &mut Floor, _: Id, slide: Slide) -> f32 {
        slide.first
    }

    fn came(&mut self, _: &Floor, _: Id) -> Option<bool> {
        None
    }

    fn says(&mut self, _: &mut Floor, _: Rect, _: Role, _: &str) {}

    fn recall<T: Any + Clone + Send + Sync>(&self, _: &Floor, id: Id) -> Option<T> {
        self.memory.get(&(id, TypeId::of::<T>()))?.downcast_ref().cloned()
    }

    fn keep<T: Any + Clone + Send + Sync>(&mut self, _: &Floor, id: Id, value: Option<T>) {
        let key = (id, TypeId::of::<T>());
        match value {
            Some(value) => drop(self.memory.insert(key, Arc::new(value))),
            None => drop(self.memory.remove(&key)),
        }
    }

    fn world(&self, on: &Floor) -> World {
        World { now: self.now, place: on.seen.size(), ..World::default() }
    }

    fn again(&mut self, _: &Floor, seconds: f64) {
        self.due = Some(seconds);
    }

    fn number(&self, own: f64, digits: u8) -> String {
        format!("{own:.*}", usize::from(digits))
    }

    fn point(&self) -> char {
        '.'
    }

    fn send(&mut self, action: u32, value: Value, cause: Cause) {
        self.sent.push((action, value));
        self.causes.push(cause);
    }

    fn player(&mut self, _: &str, _: &Played) -> Option<PlayerNow> {
        self.player
    }

    fn steers(&mut self, _: &str, _: &Played, to: Steer) {
        self.steered.push(to);
    }

    fn watches(&mut self, _: &str, _: &Played, at: Vec<f64>) {
        self.changes_at = at;
    }

    fn keep_typed(&mut self, _: &Floor, _: &[String]) {}

    fn opens_under(&mut self, _: Id, _: Rect) {}

    fn show(&mut self, _: &Shows) {}

    fn is_shown(&self, _: &Shows) -> bool {
        false
    }

    fn is_picked(&self, _: ClipId) -> bool {
        false
    }

    fn shown_count(&self) -> String {
        "3 clips".to_owned()
    }
}

/// The next frame of `node`, with a finger at `press`; what the painter has after it.
pub fn frame(mut stage: Tiny, node: &Node, press: Option<Pos>) -> Tiny {
    let reached = stage.reached.clone();
    let on_top = |at: Pos| reached.iter().rev().find(|(_, rect)| rect.holds(at)).map(|own| own.0);
    stage.pressed = press.and_then(on_top);
    stage.next(node)
}

#[expect(clippy::multiple_inherent_impl, reason = "what a test does with it stands apart")]
impl Tiny {
    /// The next frame of `node`, with what the hand did since the last one.
    pub fn next(mut self, node: &Node) -> Self {
        let width = if self.width > 0.0 { self.width } else { PAGE.width() };
        (self.drawn, self.quiet, self.due) = (Vec::new(), 0, None);
        (self.surfaces, self.groups) = (Vec::new(), Vec::new());
        let reached = std::mem::take(&mut self.reached);
        let focused = reached.iter().rev().find(|(id, _)| Some(*id) == self.focus).copied();
        self.reached = focused.into_iter().collect();
        let stops = std::mem::take(&mut self.stops);
        if self.keys.iter().any(|(key, _)| *key == "Tab") && !stops.is_empty() {
            let now = stops.iter().position(|own| Some(*own) == self.focus);
            self.focus = Some(stops[now.map_or(0, |at| (at + 1) % stops.len())]);
        }
        let had_over = self.over;
        // A control is clicked where the button is let go over it.
        for event in &self.events {
            if let Event::Released(Button::Left, at, _) = event {
                let on_top = reached.iter().rev().find(|(_, rect)| rect.holds(*at));
                self.pressed = on_top.map(|(id, _)| *id);
            }
        }
        let (answers, heard) = (self.answers, self.heard);
        let probe = self.probe.clone();
        let mut view = View::new(self, answers, heard).watched(probe);
        let id = Id::of("view");
        let page = PAGE.with_right(width);
        let mut floor = Floor { seen: page, is_over: false };
        view.begin(&floor, node, id, width);
        view.hear(&floor);
        let height = view.high(&floor, node, id, width);
        view.draw(&mut floor, node, id, page.with_bottom(height.max(page.max.y)));
        view.finish(&mut floor);
        let lets_go = std::mem::take(&mut view.stage.lets_go);
        let landing = view.lands(&floor, None, lets_go);
        let mut own = view.stage;
        own.landing = landing;
        if lets_go {
            own.carried = None;
        }
        own.reached.append(&mut own.lifted);
        if own.over == had_over && !own.drawn.is_empty() {
            // It is drawn anew in each frame it is open.
            own.over = None;
        }
        (own.events, own.keys, own.pressed) = (Vec::new(), Vec::new(), None);
        own
    }

    /// The hand presses and lets go at `at`, with these keys held.
    pub fn click(mut self, node: &Node, at: Pos, keys: Keys) -> Self {
        let button = Button::Left;
        self.pointer = Some(at);
        self.events = vec![Event::Pressed(button, at, keys), Event::Released(button, at, keys)];
        self.next(node)
    }

    pub fn takes(&mut self) -> Vec<(u32, Value)> {
        std::mem::take(&mut self.sent)
    }
}

pub fn text(text: &str) -> Node {
    Kind::text(text, TextStyle::Body).into()
}

pub fn on(kind: Kind, on: On, action: u32) -> Node {
    Node { on: vec![Reaction { on, action }], ..kind.into() }
}

pub fn with(mut node: Node, children: Vec<Node>) -> Node {
    node.children = children;
    node
}
