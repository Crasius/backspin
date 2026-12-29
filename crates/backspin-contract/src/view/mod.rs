//! What an add-on shows: a tree of the app's own widgets.
//!
//! A [`Node`] says what stands there, never how it is painted: the app draws it with the widgets
//! and the theme it uses itself, keeps it, and draws it again without asking. What a user can
//! do to it comes back as an action: the number the add-on gave it ([`Node::on`]) with a
//! [`Value`].

mod action;
pub mod icons;
mod kind;

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::is_default;
pub use action::{
    Counted, Drop, EmptyWall, MenuEntry, On, Reaction, Refuses, Shows, Spot, Takes, Value,
};
pub use kind::{BoardPart, Choice, Count, Create, Figure, Kind, Phrase, PickRow, Sizing};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<Takes>,
    /// The clips a click puts on the wall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shows: Option<Shows>,
    /// Its own menu, on a right click.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<MenuEntry>,
    /// While it is set on the root of a view that stands among other things, the view stands there
    /// alone: a list the user opened to find something in.
    #[serde(skip_serializing_if = "is_default")]
    pub is_alone: bool,
}

/// One piece of a view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    pub kind: Kind,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// Buttons at the end of an [`Kind::Item`] while the pointer is over it; at the end of the
    /// heading of a [`Kind::Section`], always.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Node>,
    /// Keeps its state (a field's text, a scroll position) when its neighbours change.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// The actions, by what the user does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<Reaction>,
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

    /// How many nodes the tree has.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }

    /// Every word of the tree in reading order, for a test and a screen reader.
    pub fn words(&self) -> Vec<&str> {
        let mut words = Vec::new();
        self.collect_words(&mut words);
        words
    }

    fn collect_words<'a>(&'a self, words: &mut Vec<&'a str>) {
        match &self.kind {
            Kind::Text { text, .. }
            | Kind::Chip { text, .. }
            | Kind::Field { text, .. }
            | Kind::Finder { text, .. } => {
                words.push(text);
            }
            Kind::Sentence { start, phrases, .. } => {
                words.push(start);
                words.extend(phrases.iter().flat_map(|own| [own.lead.as_str(), &own.value]));
            }
            Kind::Tokens { tokens, .. } => words.extend(tokens.iter().map(String::as_str)),
            Kind::Section { title } => words.push(title),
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
            Kind::Board { parts, .. } => words.extend(parts.iter().map(|part| part.label.as_str())),
            Kind::Stat { value, label } => words.extend([value.as_str(), label.as_str()]),
            Kind::Empty { title, text, .. } => words.extend([title.as_str(), text.as_str()]),
            Kind::Select { choices, .. }
            | Kind::Segments { choices, .. }
            | Kind::Tabs { choices, .. } => {
                words.extend(choices.iter().map(|choice| choice.label.as_str()));
            }
            _ => {}
        }
        for child in &self.children {
            child.collect_words(words);
        }
    }
}
