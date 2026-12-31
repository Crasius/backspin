//! What an add-on shows: a tree of the app's own widgets.
//!
//! A [`Node`] says what stands there, never how it is painted: the app draws it with the widgets
//! and the theme it uses itself, keeps it, and draws it again without asking. What a user can
//! do to it comes back as an action: the number the add-on gave it ([`Node::on`], [`Hand`]) with a
//! [`Value`].
//!
//! Beyond what it is, any node has a look ([`Paint`], [`Room`]), which can change with what happens
//! to it ([`When`]), hands ([`Hand`]) and a behaviour of its own ([`Behaviour`]).

mod action;
mod arrange;
mod fill;
mod hands;
pub mod icons;
mod kind;
mod lay;
mod live;
mod lives;
mod player;
mod run;
mod sheet;
mod style;
pub(crate) mod when;

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::drawing::Shape;
use crate::{Blob, is_default};
pub use action::{
    Counted, Drop, EmptyWall, MenuEntry, On, Reaction, Refuses, Shows, Spot, Takes, Value,
};
pub use arrange::{Arrange, Arranged, Guest};
pub use fill::{Fill, Fit, Stop};
pub use hands::{
    Above, Behaviour, Button, Effect, Gesture, Hand, HandAt, Held, Keys, Need, Phase, Place, Point,
    Range, Side, Turn, Walk, answering,
};
pub use kind::{BoardPart, Choice, Count, Create, Figure, Kind, Phrase, PickRow, Sizing};
pub use live::{Amount, Curve, Ease, Follows, Live, LiveValue, Motion};
pub use lives::{Heard, Lives, Ticked, eased};
pub use player::{Played, PlayerNow, PlayerPart, SPEEDS, Steer, speed_near};
pub use run::{Form, Run, Says, WordLine, time};
pub use sheet::{SheetParts, SheetWidth};
pub use style::{
    Axis, Column, Corners, Cursor, Dist, Edge, Length, Letters, Pads, Paint, Room, Scrolls, Shade,
    Sides, Spread,
};
pub use when::{Around, Cond, State, When};

/// One of the app's icons, by its name (`trophy`); the SDK has a constant for each. A name the
/// app does not know is drawn as a plain dot.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Icon(pub std::borrow::Cow<'static, str>);

/// What a colour says. The theme decides how it looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tone {
    Accent,
    Good,
    Warning,
    Bad,
    /// None of its own, and what a tone reads as that this version does not know yet.
    #[default]
    #[serde(other)]
    Neutral,
}

/// Where a picture comes from. The app loads it off the frame and keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Picture {
    /// A file of the add-on's package, `pictures/ahri.png`.
    Asset(String),
    /// A picture the add-on stored (`pictures::keep`).
    Kept(String),
    /// The clip's own picture.
    Clip(ClipId),
    /// The clip's picture at a time.
    ClipAt { clip: ClipId, at: Span },
    /// The art of a game by its id.
    Game(String),
    /// The first letter or two of a name on a quiet surface, for a face whose picture is not here.
    Letters(String),
}

/// The space between children, or around them. The theme's density decides the points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Space {
    None,
    Tiny,
    Small,
    #[default]
    Medium,
    Large,
}

/// How a text reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextStyle {
    #[default]
    Body,
    Small,
    /// A row's or a group's name.
    Label,
    /// The head of a card or a section.
    Heading,
    /// The head of a sheet.
    Lead,
    /// The head of a page.
    Title,
    /// One big number.
    Display,
}

/// Where children stand across the direction they run in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    /// In the middle for a row, stretched for a column.
    #[default]
    Auto,
    Start,
    Center,
    End,
    Stretch,
    /// Words of different sizes on one line of writing; where children do not run sideways, as
    /// `Auto`.
    Baseline,
}

/// How loud a button is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weight {
    #[default]
    Normal,
    /// The one thing to do here.
    Primary,
    /// Quiet: no surface until the pointer is over it.
    Quiet,
    /// Something that cannot be taken back.
    Danger,
}

/// How a node stands in its place, beyond what it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is one independent word of the SDK")]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad: Option<Space>,
    #[serde(skip_serializing_if = "is_default")]
    pub align: Align,
    /// Its share of the space left over; zero takes only what it needs.
    #[serde(skip_serializing_if = "is_default")]
    pub grow: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f32>,
    #[serde(skip_serializing_if = "is_default")]
    pub tone: Tone,
    #[serde(skip_serializing_if = "is_default")]
    pub is_strong: bool,
    /// One step back: secondary words.
    #[serde(skip_serializing_if = "is_default")]
    pub is_muted: bool,
    /// Digits of one width, for numbers that stand below each other.
    #[serde(skip_serializing_if = "is_default")]
    pub is_number: bool,
    /// A circle for a picture.
    #[serde(skip_serializing_if = "is_default")]
    pub is_round: bool,
    /// One line, cut with an ellipsis.
    #[serde(skip_serializing_if = "is_default")]
    pub is_one_line: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub is_selected: bool,
    /// Its label is a field with the keyboard in it, all of it selected, as after F2; what it is
    /// folded in opens. The field stays, with what was typed, for as long as this is set: a
    /// handler that refuses a name leaves it set.
    #[serde(skip_serializing_if = "is_default")]
    pub is_renaming: bool,
    /// Said why it cannot be used; empty where something beside it says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_because: Option<String>,
    /// What the minus and the plus of a number do, for a screen reader: `Slower`, `Faster`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signs: Option<[String; 2]>,
    /// The other words a button has at times: it is as wide as the longest from the start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_for: Vec<String>,
    /// The secrets a click keeps before the add-on hears of it, by their names: those typed into
    /// the [`Kind::Secret`]s of this view. All of them or, while one is empty, none; the fields are
    /// empty after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keeps: Vec<String>,
    /// The words of its tooltip; a picture's or an icon's name for a screen reader.
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// What a screen reader says in place of its words: `All tags` on a button `All`.
    #[serde(skip_serializing_if = "is_default")]
    pub name: String,
    /// Its key, `Ctrl+Z`, does what a click on it does. Only for places that say so
    /// ([`crate::place::Place::PlayerDetails`]); a [`Kind::Opener`] has its key by itself.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// What its key does, for the app's list of all keys: `Add to collection`. Empty when it is not
    /// listed.
    #[serde(skip_serializing_if = "is_default")]
    pub key_does: String,
    /// It can be dragged, and this is what a drop of it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drags: Option<String>,
    /// All that is picked, itself among them: they go together when one of them is dragged. One that
    /// is not among them goes alone ([`Look::carries`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drags_too: Vec<String>,
    /// What is under the pointer while it is dragged; itself as it stands where this says nothing.
    /// No hand reaches it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drags_as: Option<Box<Node>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<Takes>,
    /// The clips a click puts on the wall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shows: Option<Shows>,
    /// It is this clip to the app, whatever it looks like: a click opens it, and in the library its
    /// menu, its keys, the selection and a drag are those of the app's own picture of the clip.
    /// What it has of its own, a [`Self::menu`] or something it carries ([`Self::drags`]), stands in
    /// place of the clip's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipId>,
    /// Its own menu, on a right click.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<MenuEntry>,
    /// While it is set on the root of a view that stands among other things, the view stands there
    /// alone: a list the user opened to find something in.
    #[serde(skip_serializing_if = "is_default")]
    pub is_alone: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint: Option<Box<Paint>>,
    /// Where it says the same as an older word of this look, it counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<Box<Room>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<When>,
    /// Its paint runs to what a `when` or a new view makes of it; without one it jumps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ease: Option<Ease>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appears: Option<Box<Motion>>,
    /// Its name for what stands in it ([`Cond::Within`]) and for a pointer over it
    /// ([`LiveValue::Pointer`]).
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hands: Vec<Hand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub does: Option<Box<Behaviour>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above: Option<Box<Above>>,
    /// The values of the view that live in the app; on its root.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lives: Vec<Live>,
    /// Said why its value will not do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid_because: Option<String>,
    /// It can be read, marked and copied, and not changed.
    #[serde(skip_serializing_if = "is_default")]
    pub is_read_only: bool,
    /// It is at work.
    #[serde(skip_serializing_if = "is_default")]
    pub is_busy: bool,
    /// What scrolls around it goes to where it is seen, once, when this begins to be said.
    #[serde(skip_serializing_if = "is_default")]
    pub comes_into_view: bool,
}

impl Look {
    /// What a drag of it carries: itself, and what goes with it.
    pub fn carries(&self) -> Option<(&str, Vec<&str>)> {
        let item = self.drags.as_deref()?;
        let is_picked = self.drags_too.iter().any(|own| own == item);
        let others = self.drags_too.iter().map(String::as_str);
        let others = others.filter(|own| is_picked && *own != item).collect();
        Some((item, others))
    }

    /// Every number of an action in it, as [`Node::each_action`].
    pub fn each_action(&mut self, change: &mut impl FnMut(&mut u32)) {
        entries(&mut self.menu, change);
        let hands = self.hands.iter_mut().filter_map(|own| own.action.as_mut());
        let lives = self.lives.iter_mut().filter_map(|own| own.action.as_mut());
        hands.chain(lives).for_each(&mut *change);
        if let Some(own) = &mut self.above {
            own.node.each_action(change);
        }
        if let Some(own) = &mut self.drags_as {
            own.each_action(change);
        }
    }

    /// The name a screen reader says for it where it has no words of its own.
    pub fn said(&self) -> &str {
        if self.name.is_empty() { &self.hint } else { &self.name }
    }

    /// What its paint and its room are now. Without `hands` it is what they would be if nothing the
    /// hand does did anything: where the pointer finds the node.
    pub fn now(&self, own: &dyn Around, hands: bool) -> (Paint, Room) {
        when::now(self, own, hands)
    }

    /// Whether something the hand does would show it: Tab reaches it then although it is hidden.
    pub fn can_be_revealed(&self) -> bool {
        let shows = |own: &When| own.paint.is_hidden == Some(false) && own.on.is_of_the_hand();
        self.when.iter().any(shows)
    }
}

/// One piece of a view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    pub kind: Kind,
    /// Apart from the node, so that many of them in each other are read with little stack.
    #[serde(skip_serializing_if = "is_default")]
    pub look: Box<Look>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// Buttons at the end of an [`Kind::Item`] while the pointer is over it; at the end of the
    /// heading of a [`Kind::Section`], always.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Node>,
    /// Keeps its state (a field's text, a scroll position) when its neighbours change.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// The components of the add-on that drew it, the outer one first, as the one around it tells them
    /// from others it shows. The SDK writes it when it sends a view. The app reads it together with
    /// `key`: a node that other components drew is another one, and its state begins anew.
    ///
    /// It is no part of `key`, for that is the add-on's own word, which it gets back as it said it
    /// ([`HandAt::over`]).
    #[serde(skip_serializing_if = "is_default")]
    pub drawn_by: String,
    /// The actions, by what the user does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<Reaction>,
    /// Where its author made it, `src/lib.rs:42`, while the add-on is being worked on; empty in a
    /// package.
    #[serde(skip_serializing_if = "is_default")]
    pub source: String,
}

pub(crate) fn reactions(all: &mut [Reaction], change: &mut impl FnMut(&mut u32)) {
    for own in all {
        change(&mut own.action);
    }
}

fn entries(all: &mut [MenuEntry], change: &mut impl FnMut(&mut u32)) {
    for own in all {
        own.action.iter_mut().for_each(&mut *change);
        entries(&mut own.entries, change);
    }
}

pub(crate) fn shapes(all: &mut [Shape], change: &mut impl FnMut(&mut u32)) {
    for own in all {
        match own {
            Shape::Cut { shapes: inside, .. } => shapes(inside, change),
            Shape::Part(own) => own.each_action(change),
            _ => {}
        }
    }
}

impl From<Kind> for Node {
    fn from(kind: Kind) -> Self {
        Self { kind, ..Self::default() }
    }
}

impl Node {
    /// The action of `on`.
    pub fn action(&self, on: On) -> Option<u32> {
        self.on.iter().find(|own| own.on == on).map(|own| own.action)
    }

    /// Whether it is in this state by what it says itself; `None` for what only the app knows.
    pub fn is_by_itself(&self, state: State) -> Option<bool> {
        when::is_by_itself(&self.look, Some(&self.kind), state)
    }

    /// How many nodes the tree has.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }

    /// It and all in it: what it holds, its tools, what opens over them and what is in the hand in
    /// place of them.
    pub fn each<'a>(&'a self, look: &mut impl FnMut(&'a Self)) {
        look(self);
        let above = self.look.above.as_deref().map(|own| &own.node);
        let in_hand = self.look.drags_as.as_deref();
        for own in self.children.iter().chain(&self.tools).chain(above).chain(in_hand) {
            own.each(look);
        }
    }

    /// Whether what stood in an area before has a place in it ([`Kind::Original`]).
    pub fn holds_original(&self) -> bool {
        self.holds(&Kind::Original)
    }

    /// Whether a node of this kind is in it.
    pub fn holds(&self, kind: &Kind) -> bool {
        self.kind == *kind || self.children.iter().any(|own| own.holds(kind))
    }

    /// The regions and areas in it from top to bottom, each with what it is about.
    pub fn regions(&self) -> Vec<(&str, &Blob)> {
        let mut all = Vec::new();
        self.gather_regions(&mut all);
        all
    }

    fn gather_regions<'a>(&'a self, all: &mut Vec<(&'a str, &'a Blob)>) {
        if let Kind::Region { name, subject } = &self.kind {
            all.push((name, subject));
        }
        for child in &self.children {
            child.gather_regions(all);
        }
    }

    /// Every number of an action in the tree ([`Reaction::action`] and wherever else one stands),
    /// for whoever puts a tree with numbers of its own into another.
    pub fn each_action(&mut self, change: &mut impl FnMut(&mut u32)) {
        reactions(&mut self.on, change);
        self.look.each_action(change);
        match &mut self.kind {
            Kind::Menu { entries: own, .. } => entries(own, change),
            Kind::Sheet(own) => entries(&mut own.keys, change),
            Kind::Text { runs, .. } => {
                runs.iter_mut().filter_map(|own| own.action.as_mut()).for_each(&mut *change);
            }
            Kind::Drawing(own) => shapes(&mut own.shapes, change),
            Kind::Board { parts, .. } => {
                for own in parts {
                    shapes(&mut own.drawing.shapes, change);
                }
            }
            _ => {}
        }
        self.children.iter_mut().chain(&mut self.tools).for_each(|own| own.each_action(change));
    }

    /// Every word of the tree in reading order, for a test and a screen reader.
    pub fn words(&self) -> Vec<&str> {
        let mut words = Vec::new();
        self.collect_words(&mut words);
        words
    }

    fn collect_words<'a>(&'a self, words: &mut Vec<&'a str>) {
        self.own_words(words);
        for child in &self.children {
            child.collect_words(words);
        }
    }

    /// The words it says itself, without those of its children.
    #[expect(clippy::too_many_lines, reason = "one arm per kind")]
    pub fn own_words<'a>(&'a self, words: &mut Vec<&'a str>) {
        match &self.kind {
            Kind::Text { text, runs, .. } => {
                words.push(text);
                words.extend(runs.iter().map(|own| own.text.as_str()));
            }
            Kind::Chip { text, .. } | Kind::Field { text, .. } | Kind::Finder { text, .. } => {
                words.push(text);
            }
            Kind::Sentence { start, phrases, .. } => {
                words.push(start);
                words.extend(phrases.iter().flat_map(|own| [own.lead.as_str(), &own.value]));
            }
            Kind::Drawing(own) => own.each_part(&mut |part| words.push(part.look.said())),
            Kind::Tokens { tokens, .. } => words.extend(tokens.iter().map(String::as_str)),
            Kind::Section { title } | Kind::Titled { title } => words.push(title),
            Kind::Message { text } | Kind::Flash { text, .. } => words.push(text),
            Kind::Meter { text, detail, .. } => {
                words.push(text);
                if !detail.is_empty() {
                    words.push(detail);
                }
            }
            Kind::Figures(figures) => {
                for Figure { value, label } in figures {
                    words.extend(value.as_deref().into_iter().chain([label.as_str()]));
                }
            }
            Kind::Setting { label }
            | Kind::Button { label, .. }
            | Kind::Link { label }
            | Kind::Toggle { label, .. }
            | Kind::Check { label, .. }
            | Kind::Tick { label, .. }
            | Kind::Opener { label, .. }
            | Kind::Menu { label, .. } => words.push(label),
            Kind::Item { label, trailing, .. } => {
                words.push(label);
                if !trailing.is_empty() {
                    words.push(trailing);
                }
            }
            Kind::Picker { rows, .. } => words.extend(rows.iter().map(|row| row.label.as_str())),
            Kind::Sheet(own) => words.extend(own.keys.iter().map(|key| key.label.as_str())),
            Kind::Board { parts, .. } => words.extend(parts.iter().map(|part| part.label.as_str())),
            Kind::Stat { value, label } => words.extend([value.as_str(), label.as_str()]),
            Kind::Empty { title, text, .. } => words.extend([title.as_str(), text.as_str()]),
            Kind::Select { choices, .. }
            | Kind::Segments { choices, .. }
            | Kind::Tabs { choices, .. } => {
                words.extend(choices.iter().map(|choice| choice.label.as_str()));
            }
            Kind::Nothing
            | Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Columns { .. }
            | Kind::Scroll
            | Kind::Card
            | Kind::Surface
            | Kind::Spacer
            | Kind::Divider
            | Kind::Level(_)
            | Kind::ShownCount
            | Kind::Icon(_)
            | Kind::Picture(_)
            | Kind::Progress(_)
            | Kind::Skeleton
            | Kind::Qr(_)
            | Kind::Secret { .. }
            | Kind::Number { .. }
            | Kind::Rate { .. }
            | Kind::Hour(_)
            | Kind::Slider { .. }
            | Kind::Shelf { .. }
            | Kind::List { .. }
            | Kind::Clips { .. }
            | Kind::Player { .. }
            | Kind::Region { .. }
            | Kind::Original
            | Kind::Added
            | Kind::Arranged(_)
            | Kind::Guest(_)
            | Kind::Newer => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, Part};

    /// Whatever can hold the number of an action holds one here. What a new place for one forgets
    /// is missing in the list.
    #[test]
    fn every_number_of_an_action_is_found_wherever_it_stands() {
        let hand = |action| Hand { action: Some(action), ..Hand::default() };
        let on = |action| vec![Reaction { on: On::Click, action }];
        let entry = |action, entries| MenuEntry { entries, action, ..MenuEntry::default() };
        let tip = Node { on: on(1), ..Node::default() };
        let look = Look {
            hands: vec![hand(2), Hand::default()],
            lives: vec![Live { action: Some(3), ..Live::default() }],
            menu: vec![entry(Some(4), vec![entry(Some(5), Vec::new())])],
            above: Some(Box::new(Above { node: tip, ..Above::default() })),
            ..Look::default()
        };
        let inside = Part { on: on(6), ..Part::default() };
        let part = Part {
            look: Look { hands: vec![hand(7)], ..Look::default() },
            shapes: vec![Shape::Cut {
                at: [0.0; 2],
                size: [1.0; 2],
                shapes: vec![Shape::Part(Box::new(inside))],
            }],
            ..Part::default()
        };
        let drawn = Drawing::new(1.0, 1.0).shape(Shape::Part(Box::new(part)));
        let run = Run { action: Some(8), ..Run::default() };
        let words = Kind::Text { text: String::new(), style: TextStyle::Body, runs: vec![run] };
        let menu = Kind::Menu {
            label: String::new(),
            icon: None,
            entries: vec![entry(Some(9), Vec::new())],
        };
        let board = Kind::Board {
            size: [1.0; 2],
            step: 0.0,
            parts: vec![BoardPart { drawing: drawn.clone(), ..BoardPart::default() }],
            picked: String::new(),
            may_overlap: false,
        };
        let keys = vec![entry(Some(10), Vec::new())];
        let sheet = Kind::Sheet(Box::new(SheetParts { keys, ..SheetParts::default() })).into();
        let mut tree = Node {
            on: on(0),
            look: Box::new(look),
            children: vec![Kind::Drawing(drawn).into(), words.into(), board.into(), sheet],
            tools: vec![menu.into()],
            ..Node::default()
        };
        let mut found = Vec::new();
        tree.each_action(&mut |own| found.push(*own));
        found.sort_unstable();
        assert_eq!(found, [0, 1, 2, 3, 4, 5, 6, 6, 7, 7, 8, 9, 10]);
    }
}
