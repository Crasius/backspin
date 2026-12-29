//! The smallest painter there can be, and a view of every kind drawn by it: letters of one width, a
//! list of the words it drew as its pixels, one finger as its hand. What it needs is all a painter
//! needs; a new one starts here.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::view::{
    BoardPart, Figure, Icon, Kind, MenuEntry, Node, On, Phrase, PickRow, Picture, Reaction, Shows,
    TextStyle, Value, Weight,
};
use bsp_view::{
    Id, Measured, Paint, Pos, Reach, Rect, Role, Size, Slide, Stage, Touch, View, Words,
};

const LETTER: f32 = 7.0;
const LINE: f32 = 16.0;
const CONTROL: f32 = 32.0;
const PAGE: Rect = Rect::new(Pos::new(0.0, 0.0), Pos::new(640.0, 480.0));

#[derive(Default)]
struct Tiny {
    drawn: Vec<(String, Rect)>,
    /// How many places of something that is not here yet it drew.
    quiet: usize,
    /// What a finger reaches, from the bottom up, and what it is on in this frame. Who lies on top is
    /// known when a frame is over, so it is found in the one before.
    reached: Vec<(Id, Rect)>,
    pressed: Option<Id>,
    memory: HashMap<(Id, TypeId), Arc<dyn Any + Send + Sync>>,
    sent: Vec<(u32, Value)>,
}

#[expect(clippy::cast_precision_loss, reason = "a few letters")]
fn long(text: &str) -> f32 {
    text.chars().count() as f32 * LETTER
}

/// What a node says itself, without its children.
fn own_words(node: &Node) -> String {
    Node::from(node.kind.clone()).words().join(" ")
}

impl Tiny {
    fn touched(&mut self, id: Id, rect: Rect) -> bool {
        self.reached.push((id, rect));
        self.pressed == Some(id)
    }

    fn write(&mut self, text: &str, rect: Rect) {
        self.drawn.push((text.to_owned(), rect));
    }
}

/// A floor is what of it shows.
impl<'d> Stage<'d> for Tiny {
    type Floor = Rect;

    #[expect(clippy::cast_precision_loss, reason = "a few lines")]
    fn measure(&mut self, _: &Rect, words: &Words<'_>, width: f32) -> Measured {
        let (whole, width) = (long(words.text), width.max(LETTER));
        let fits = |lines: &usize| words.is_one_line || whole <= *lines as f32 * width;
        let lines = (1..100).find(fits).unwrap_or(100);
        Measured { size: Size::new(whole.min(width), lines as f32 * LINE), baseline: 12.0, lines }
    }

    fn own_wide(_: &mut View<'d, Self>, _: &Rect, node: &'d Node, _: Id) -> f32 {
        long(&own_words(node)) + LINE
    }

    fn own_high(view: &mut View<'d, Self>, on: &Rect, node: &'d Node, id: Id, width: f32) -> f32 {
        CONTROL + view.stacked(on, node, id, width)
    }

    /// A line of words that is pressed as one, over whatever lies in it.
    fn own(view: &mut View<'d, Self>, on: &mut Rect, node: &'d Node, id: Id, rect: Rect) {
        let line = rect.with_bottom(rect.max.y.min(rect.min.y + CONTROL));
        let is_pressed = view.stage.touched(id, line);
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
        on: &Rect,
        rows: &[(&'d Node, Id)],
        width: f32,
    ) -> f32 {
        rows.iter().map(|(node, id)| Self::own_high(view, on, node, *id, width)).sum()
    }

    fn settings(view: &mut View<'d, Self>, on: &mut Rect, rows: &[(&'d Node, Id)], rect: Rect) {
        let mut top = rect.min.y;
        for (node, id) in rows {
            let bottom = top + Self::own_high(view, on, node, *id, rect.width());
            Self::own(view, on, node, *id, rect.with_top(top).with_bottom(bottom));
            top = bottom;
        }
    }

    fn paint(&mut self, _: &mut Rect, what: Paint<'_>) {
        match what {
            Paint::Words { words, rect, .. } => self.write(words.text, rect),
            Paint::Title { text, rect } | Paint::Chip { text, rect, .. } => self.write(text, rect),
            Paint::Skeleton { .. } => self.quiet += 1,
            Paint::Plate { .. }
            | Paint::Line { .. }
            | Paint::Disc { .. }
            | Paint::Icon { .. }
            | Paint::Picture { .. }
            | Paint::Drawing { .. }
            | Paint::Bar { .. }
            | Paint::Code { .. } => {}
        }
    }

    fn inside(
        view: &mut View<'d, Self>,
        on: &mut Rect,
        _: &'d Node,
        _: Id,
        _: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Rect),
    ) {
        then(view, on);
    }

    fn cut(
        view: &mut View<'d, Self>,
        on: &mut Rect,
        rect: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Rect),
    ) {
        then(view, &mut on.cut(rect));
    }

    fn scroll(
        view: &mut View<'d, Self>,
        on: &mut Rect,
        _: Id,
        rect: Rect,
        high: impl FnOnce(&mut View<'d, Self>, &Rect, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Rect, Rect),
    ) {
        let whole = rect.with_bottom(rect.min.y + high(view, on, rect.width()));
        Self::cut(view, on, rect, |view, on| draw(view, on, whole));
    }

    fn seen(&self, on: &Rect) -> Rect {
        *on
    }

    fn touch(&mut self, _: &mut Rect, reach: Reach<'d>) -> Touch {
        let is_clicked = self.touched(reach.id, reach.rect);
        Touch { is_hovered: is_clicked, is_clicked, is_double_clicked: false }
    }

    fn slide(&mut self, _: &mut Rect, _: Id, slide: Slide) -> f32 {
        slide.width
    }

    fn came(&mut self, _: &Rect, _: Id) -> Option<bool> {
        None
    }

    fn says(&mut self, _: &mut Rect, _: Rect, _: Role, _: &str) {}

    fn recall<T: Any + Clone + Send + Sync>(&self, _: &Rect, id: Id) -> Option<T> {
        self.memory.get(&(id, TypeId::of::<T>()))?.downcast_ref().cloned()
    }

    fn keep<T: Any + Clone + Send + Sync>(&mut self, _: &Rect, id: Id, value: Option<T>) {
        let key = (id, TypeId::of::<T>());
        match value {
            Some(value) => drop(self.memory.insert(key, Arc::new(value))),
            None => drop(self.memory.remove(&key)),
        }
    }

    fn send(&mut self, action: u32, value: Value) {
        self.sent.push((action, value));
    }

    fn keep_typed(&mut self, _: &Rect, _: &[String]) {}

    fn opens_under(&mut self, _: Id, _: Rect) {}

    fn show(&mut self, _: &Shows) {}

    fn is_shown(&self, _: &Shows) -> bool {
        false
    }

    fn shown_count(&self) -> String {
        "3 clips".to_owned()
    }
}

/// The next frame of `node`, with a finger at `press`; what the painter has after it.
fn frame(mut stage: Tiny, node: &Node, press: Option<Pos>) -> Tiny {
    let reached = std::mem::take(&mut stage.reached);
    let on_top = |at: Pos| reached.iter().rev().find(|(_, rect)| rect.holds(at)).map(|own| own.0);
    (stage.pressed, stage.drawn, stage.quiet) = (press.and_then(on_top), Vec::new(), 0);
    let mut view = View::new(stage, 0);
    let id = Id::of("view");
    let mut floor = PAGE;
    let height = view.high(&floor, node, id, PAGE.width());
    view.draw(&mut floor, node, id, PAGE.with_bottom(height.max(PAGE.max.y)));
    view.stage
}

fn text(text: &str) -> Node {
    Kind::Text { text: text.into(), style: TextStyle::Body }.into()
}

fn on(kind: Kind, on: On, action: u32) -> Node {
    Node { on: vec![Reaction { on, action }], ..kind.into() }
}

fn with(mut node: Node, children: Vec<Node>) -> Node {
    node.children = children;
    node
}

/// The kind after `own`, and nothing after the last: no kind can be left out here and compile.
#[expect(clippy::too_many_lines, reason = "one arm per kind")]
fn after(own: &Kind) -> Option<Kind> {
    let icon = || Icon("star".into());
    let choices = || vec!["one".into(), "two".into()];
    let (value, min, max, step, unit) = (3.0, 0.0, 9.0, 1.0, String::new());
    let next = match own {
        Kind::Nothing => Kind::Row,
        Kind::Row => Kind::Column,
        Kind::Column => Kind::Wrap,
        Kind::Wrap => Kind::Grid { columns: 2 },
        Kind::Grid { .. } => Kind::Table,
        Kind::Table => Kind::Stack,
        Kind::Stack => Kind::Split { share: 0.4 },
        Kind::Split { .. } => Kind::Columns { least: 200.0 },
        Kind::Columns { .. } => Kind::Scroll,
        Kind::Scroll => Kind::Card,
        Kind::Card => Kind::Section { title: "section".into() },
        Kind::Section { .. } => Kind::Setting { label: "setting".into() },
        Kind::Setting { .. } => Kind::Message { text: "message".into() },
        Kind::Message { .. } => {
            Kind::Figures(vec![Figure { value: Some("9".into()), label: "waiting".into() }])
        }
        Kind::Figures(_) => {
            Kind::Meter { text: "meter".into(), detail: "3 of 12".into(), part: 0.25 }
        }
        Kind::Meter { .. } => Kind::Level(0.9),
        Kind::Level(_) => Kind::Spacer,
        Kind::Spacer => Kind::Divider,
        Kind::Divider => Kind::Text { text: "a text".into(), style: TextStyle::Small },
        Kind::Text { .. } => Kind::ShownCount,
        Kind::ShownCount => Kind::Icon(icon()),
        Kind::Icon(_) => Kind::Picture(Picture::Clip(ClipId(1))),
        Kind::Picture(_) => Kind::Chip { text: "chip".into(), icon: None },
        Kind::Chip { .. } => Kind::Stat { value: "24".into(), label: "kills".into() },
        Kind::Stat { .. } => Kind::Progress(Some(0.5)),
        Kind::Progress(_) => Kind::Flash { text: "saved".into(), times: 1 },
        Kind::Flash { .. } => Kind::Skeleton,
        Kind::Skeleton => {
            Kind::Empty { icon: icon(), title: "empty".into(), text: "nothing here".into() }
        }
        Kind::Empty { .. } => Kind::Qr("code".into()),
        Kind::Qr(_) => Kind::Drawing(Drawing::new(20.0, 10.0)),
        Kind::Drawing(_) => Kind::Button {
            label: "button".into(),
            icon: None,
            weight: Weight::Primary,
            is_busy: false,
        },
        Kind::Button { .. } => Kind::Link { label: "link".into() },
        Kind::Link { .. } => Kind::Toggle { label: "toggle".into(), is_on: false },
        Kind::Toggle { .. } => Kind::Check { label: "check".into(), is_on: true },
        Kind::Check { .. } => Kind::Field {
            text: "field".into(),
            placeholder: String::new(),
            is_secret: false,
            lines: 0,
            suggestions: Vec::new(),
            takes_focus: false,
            icon: None,
        },
        Kind::Field { .. } => {
            Kind::Secret { name: "key".into(), placeholder: String::new(), is_shown: false }
        }
        Kind::Secret { .. } => Kind::Opener { label: "opener".into(), key: String::new() },
        Kind::Opener { .. } => Kind::Tokens {
            tokens: vec!["token".into()],
            placeholder: String::new(),
            takes_focus: false,
        },
        Kind::Tokens { .. } => Kind::Finder { text: "finder".into(), placeholder: String::new() },
        Kind::Finder { .. } => Kind::Number { value, min, max, step, unit },
        Kind::Number { .. } => Kind::Rate { value, min, max },
        Kind::Rate { .. } => Kind::Hour(90),
        Kind::Hour(_) => Kind::Slider { value, min, max, step, unit },
        Kind::Slider { .. } => Kind::Select { choices: choices(), chosen: None },
        Kind::Select { .. } => Kind::Segments { choices: choices(), chosen: Some(1) },
        Kind::Segments { .. } => Kind::Tabs { choices: choices(), chosen: 0 },
        Kind::Tabs { .. } => {
            let entries = vec![MenuEntry { label: "entry".into(), ..MenuEntry::default() }];
            Kind::Menu { label: "menu".into(), icon: None, entries }
        }
        Kind::Menu { .. } => Kind::Item {
            label: "item".into(),
            icon: None,
            trailing: "7".into(),
            starts_closed: false,
        },
        Kind::Item { .. } => Kind::Shelf {
            one: "tag".into(),
            all: "tags".into(),
            show: String::new(),
            hide: String::new(),
            naming: String::new(),
        },
        Kind::Shelf { .. } => Kind::Tick {
            label: "tick".into(),
            icon: None,
            is_on: true,
            hue: None,
            by_itself: String::new(),
        },
        Kind::Tick { .. } => {
            let own = Phrase { lead: "from".into(), value: "today".into(), ..Phrase::default() };
            Kind::Sentence { icon: None, start: "Clips".into(), phrases: vec![own] }
        }
        Kind::Sentence { .. } => Kind::Picker {
            rows: vec![PickRow { label: "picked".into(), ..PickRow::default() }],
            placeholder: String::new(),
            create: None,
            most: 0,
            is_one: false,
        },
        Kind::Picker { .. } => Kind::List { count: 5, row_height: 24.0, first: 0 },
        Kind::List { .. } => Kind::Clips { clips: vec![ClipId(1)], in_one_line: true },
        Kind::Clips { .. } => Kind::Player(ClipId(1)),
        Kind::Player(_) => Kind::Region { name: "region".into(), subject: Blob::default() },
        Kind::Region { .. } => Kind::Board {
            size: [16.0, 9.0],
            step: 0.0,
            parts: vec![BoardPart { label: "part".into(), size: [4.0; 2], ..BoardPart::default() }],
            picked: String::new(),
            may_overlap: false,
        },
        Kind::Board { .. } => return None,
    };
    Some(next)
}

/// Whether a kind is there for what stands in it.
const fn holds(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Columns { .. }
            | Kind::Scroll
            | Kind::Card
            | Kind::Section { .. }
            | Kind::Setting { .. }
            | Kind::Empty { .. }
            | Kind::Item { .. }
            | Kind::List { .. }
    )
}

#[test]
fn a_view_of_every_kind_stands_on_the_page_and_says_all_its_words() {
    let mut kinds: Vec<Kind> = std::iter::successors(Some(Kind::Nothing), after).collect();
    // A setting that stands among others is one of the painter's rows, and says its name there.
    kinds.retain(|kind| !matches!(kind, Kind::Setting { .. }));
    let parts = kinds.into_iter().map(|kind| {
        let inside = if holds(&kind) { vec![text("inside"), text("beside")] } else { Vec::new() };
        with(kind.into(), inside)
    });
    let setting = with(Kind::Setting { label: "setting".into() }.into(), vec![text("its value")]);
    for own in parts.chain([setting]) {
        let name = format!("{:?}", own.kind);
        let view = with(Kind::Column.into(), vec![own, text("below")]);
        let drawn = frame(Tiny::default(), &view, None).drawn;
        let said: Vec<&str> = drawn.iter().map(|(words, _)| words.as_str()).collect();
        for word in view.words() {
            assert!(said.iter().any(|own| own.contains(word)), "{name}: {word:?} of {said:?}");
        }
        for (words, rect) in &drawn {
            let is_on_page = rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= PAGE.max.x;
            assert!(is_on_page && rect.width() > 0.0, "{name}: {words:?} at {rect:?}");
        }
        let below = drawn.iter().find(|(words, _)| words == "below").map(|(_, rect)| rect.min.y);
        let above = drawn.iter().filter(|(words, _)| words != "below");
        let lowest = above.map(|(_, rect)| rect.max.y).fold(0.0, f32::max);
        assert!(below.is_some_and(|below| below >= lowest), "{name}: {below:?} under {lowest}");
    }
}

#[test]
fn a_click_reaches_what_lies_on_top_and_a_change_shows_before_the_answer() {
    let toggle = on(Kind::Toggle { label: "sound".into(), is_on: false }, On::Change, 2);
    let card = with(on(Kind::Card, On::Click, 1), vec![text("a card"), toggle]);
    let view = with(Kind::Column.into(), vec![card]);
    let at = |stage: &Tiny, words: &str| {
        stage.drawn.iter().find(|(own, _)| own == words).map(|(_, rect)| rect.center())
    };
    let stage = frame(Tiny::default(), &view, None);
    assert!(at(&stage, "off").is_some() && stage.sent.is_empty());
    let (card, sound) = (at(&stage, "a card"), at(&stage, "sound"));
    let stage = frame(stage, &view, card);
    assert_eq!(stage.sent, [(1, Value::None)]);
    let stage = frame(stage, &view, sound);
    assert_eq!(stage.sent, [(1, Value::None), (2, Value::Bool(true))]);
    let stage = frame(stage, &view, None);
    assert!(at(&stage, "on").is_some(), "the add-on has not answered yet");
}

#[test]
fn a_long_list_draws_what_shows_and_asks_once_for_the_rows_it_misses() {
    let list = on(Kind::List { count: 1_000, row_height: 24.0, first: 0 }, On::Change, 5);
    let list = with(list, vec![text("the first")]);
    let stage = frame(Tiny::default(), &list, None);
    let rows = stage.drawn.len() + stage.quiet;
    assert!((20..=22).contains(&rows), "{rows} rows of 24 in a page of 480");
    let asked = stage.sent.clone();
    assert!(matches!(asked.as_slice(), [(5, Value::Range { .. })]), "{asked:?}");
    assert_eq!(frame(stage, &list, None).sent, asked, "it is on its way");
}
