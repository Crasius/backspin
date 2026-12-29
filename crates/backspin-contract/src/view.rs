//! What an add-on shows: a tree of the app's own widgets.
//!
//! A [`Node`] says what stands there, never how it is painted: the app draws it with the widgets
//! and the theme it uses itself, keeps it, and draws it again without asking. What a user can
//! do to it comes back as an action: the number the add-on gave it ([`Node::on`]) with a
//! [`Value`].

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::drawing::Drawing;
use crate::is_default;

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

/// One entry of a select, tabs or segments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
}

impl<T: Into<String>> From<T> for Choice {
    fn from(label: T) -> Self {
        Self { label: label.into(), ..Self::default() }
    }
}

/// What a node is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// Nothing at all; takes no space and no gap.
    #[default]
    Nothing,

    // Layout.
    Row,
    Column,
    /// A row that goes on in the next line.
    Wrap,
    Grid {
        columns: u16,
    },
    /// Rows below each other whose parts stand in shared columns: the first part of each row is
    /// as wide as the widest first part, and so on. A part that grows takes what is left.
    Table,
    /// Children over each other.
    Stack,
    /// Two parts with a handle between them; the first gets `share` of the width until the user
    /// moves it.
    Split {
        share: f32,
    },
    /// Scrolls its children when they are higher than its space.
    Scroll,
    /// A surface with padding.
    Card,
    /// A headed part of a page or a panel.
    Section {
        title: String,
    },
    /// A line of a settings page: name and hint on the left, its child on the right.
    Setting {
        label: String,
    },
    /// Pushes its neighbours apart.
    Spacer,
    Divider,

    // Content.
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "is_default")]
        style: TextStyle,
    },
    Icon(Icon),
    Picture(Picture),
    /// A small rounded word.
    Chip {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
    },
    /// A big number and what it counts.
    Stat {
        value: String,
        label: String,
    },
    /// How far something is, 0 to 1; without a number it only runs.
    Progress(Option<f32>),
    /// Stands for content that is on its way, in its final size.
    Skeleton,
    /// Nothing here yet: an icon, a line, and what to do about it as children.
    Empty {
        icon: Icon,
        title: String,
        text: String,
    },
    Qr(String),
    Drawing(Drawing),

    // Controls.
    Button {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
        #[serde(default, skip_serializing_if = "is_default")]
        weight: Weight,
        #[serde(default, skip_serializing_if = "is_default")]
        is_busy: bool,
    },
    /// A button that shows it opens the browser. Where it leads the add-on says when it is clicked
    /// (`Op::Open`), so the host asks what it asks of every address.
    Link {
        label: String,
    },
    Toggle {
        #[serde(default, skip_serializing_if = "is_default")]
        label: String,
        is_on: bool,
    },
    Check {
        label: String,
        is_on: bool,
    },
    /// Keeps its text in the app while the user types; `text` replaces it when it changes here.
    Field {
        text: String,
        #[serde(default, skip_serializing_if = "is_default")]
        placeholder: String,
        #[serde(default, skip_serializing_if = "is_default")]
        is_secret: bool,
        /// More than one makes it a text area.
        #[serde(default, skip_serializing_if = "is_default")]
        lines: u16,
        /// Offered while typing.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        suggestions: Vec<String>,
        /// Takes the keyboard when it appears.
        #[serde(default, skip_serializing_if = "is_default")]
        takes_focus: bool,
        /// Before the words: a magnifier for a search.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
    },
    Number {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        unit: String,
    },
    Slider {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        unit: String,
    },
    Select {
        choices: Vec<Choice>,
        chosen: Option<u32>,
    },
    Segments {
        choices: Vec<Choice>,
        chosen: Option<u32>,
    },
    Tabs {
        choices: Vec<Choice>,
        chosen: u32,
    },
    /// A button that opens the entries below it.
    Menu {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
        entries: Vec<MenuEntry>,
    },

    // Many of something.
    /// A line of a list or a tree. Its children are the lines below it, which the app folds; its
    /// [`Node::tools`] show under the pointer.
    Item {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
        /// At the end of the line: a count.
        #[serde(default, skip_serializing_if = "is_default")]
        trailing: String,
        /// Whether its lines are folded until the user opens it.
        #[serde(default, skip_serializing_if = "is_default")]
        starts_closed: bool,
    },
    /// Rows to pick from while typing; the app narrows them itself: those that start with the
    /// words first, then those that hold them, each in the order given. A click and Space switch
    /// a row; Enter in the field switches the first one on, or creates, and closes the sheet the
    /// picker stands in.
    Picker {
        rows: Vec<PickRow>,
        placeholder: String,
        /// Offered for a name no row has: `Create`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        create: Option<String>,
    },
    /// Rows of one height, drawn as far as they are in view. The children are the rows from
    /// `first`; the app asks for others with [`Value::Range`].
    List {
        count: u32,
        row_height: f32,
        #[serde(default, skip_serializing_if = "is_default")]
        first: u32,
    },

    // The app's own parts.
    /// Clips as the library shows them, with picture, moments and menu.
    Clips {
        clips: Vec<ClipId>,
        #[serde(default, skip_serializing_if = "is_default")]
        in_one_line: bool,
    },
    Player(ClipId),
    /// A place this add-on opens to others ([`crate::place::Place::Region`]).
    Region {
        name: String,
        #[serde(default)]
        subject: crate::Blob,
    },

    /// Parts the user moves and sizes: the app does the dragging, the lines they land on and the
    /// keys, and says where a part ends ([`On::Change`] with [`Value::Placed`]).
    Board {
        /// In units of the add-on's own; the app fits the board into its room.
        size: [f32; 2],
        /// Parts land on multiples of it; zero for anywhere.
        #[serde(default, skip_serializing_if = "is_default")]
        step: f32,
        /// At most [`BoardPart::MOST`]; the app draws no more.
        parts: Vec<BoardPart>,
        /// The key of the part that has its handles; empty for none. A click on another one is
        /// [`On::Pick`] with [`Value::Picked`].
        #[serde(default, skip_serializing_if = "is_default")]
        picked: String,
        /// Else a part goes back when it is dropped on another one.
        #[serde(default, skip_serializing_if = "is_default")]
        may_overlap: bool,
    },
}

/// A part of a [`Kind::Board`], in the board's units.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardPart {
    pub key: String,
    /// What a screen reader calls it.
    pub label: String,
    /// Its top left corner. A part outside the board stands at its edge.
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// The smallest it can be made.
    pub least: [f32; 2],
    pub sizing: Sizing,
    /// What it looks like, fitted into its size.
    pub drawing: Drawing,
}

impl BoardPart {
    /// The most parts of a board.
    pub const MOST: usize = 512;
}

/// How a part of a board is sized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sizing {
    /// It keeps its size.
    #[default]
    No,
    /// Its width and its height, each by itself.
    Free,
    /// As a whole: it keeps its shape.
    Shape,
}

/// A row of a [`Kind::Picker`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickRow {
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Whether it is picked; `None` when it is for some of what this is about.
    pub is_on: Option<bool>,
    /// Quieter words at its end: `1 of 3`.
    #[serde(skip_serializing_if = "is_default")]
    pub detail: String,
    /// Rows that follow each other with the same group stand under it as their heading; while
    /// the user types there are no headings.
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
}

impl PickRow {
    /// Quieter words at its end.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// The heading it stands under.
    #[must_use]
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Clips a node puts on the wall when it is clicked, without asking the add-on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shows {
    /// What the wall is called then.
    pub title: String,
    pub clips: Vec<ClipId>,
    /// The add-on's own name for it. By it the app knows the node again: it is lit while the
    /// wall shows it, the wall follows when its clips change, and goes back to all clips when no
    /// node has this key any more. [`crate::place::Place::ShownHead`] is asked with it.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
}

/// What a node takes when something is dropped on it, known before anything is dragged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Takes {
    /// Said under the pointer while clips are over it: `Add to Aces`. Empty when it takes none.
    #[serde(skip_serializing_if = "is_default")]
    pub clips: String,
    /// Said while Shift is held over it and the wall shows something of this add-on
    /// ([`Shows::key`]): the drop then takes the clips out of that ([`Drop::from`]). Empty when
    /// Shift means nothing here.
    #[serde(skip_serializing_if = "is_default")]
    pub moves: String,
    /// Said under the pointer while something another node carries is over it: `Move into Aces`.
    /// Empty when it takes nothing of that kind.
    #[serde(skip_serializing_if = "is_default")]
    pub items: String,
    /// Said over its upper and lower edge, where an item is dropped before or after it instead
    /// of on it: `Move here`. Empty when there is no order. With the keyboard, Alt and the arrows
    /// do the same to a focused line: up and down past its neighbour, right into the line above,
    /// left behind the line it is in.
    #[serde(skip_serializing_if = "is_default")]
    pub beside: String,
    /// The items it does not take, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refuses: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub because: String,
}

/// What was dropped, and where: the value of [`On::Drop`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drop {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipId>,
    /// What a node of this add-on carries ([`Look::drags`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub spot: Spot,
    /// The key of what the wall shows, when the user takes the clips out of it with this drop
    /// ([`Takes::moves`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// Where on a node something was dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spot {
    Before,
    After,
    /// On it, and what a spot reads as that this version does not know yet.
    #[default]
    #[serde(other)]
    On,
}

/// An entry of a menu. One without a label is a line between two groups.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuEntry {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Said beside a disabled entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_because: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub is_checked: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub is_danger: bool,
    /// Its key, `F2` or `Ctrl+Shift+N`, shown at its end. It works while the menu is open and
    /// while the node that has it has the focus; for a [`Kind::Menu`] while anything in its view
    /// has it. In [`crate::place::Place::Status`] it never does: a [`crate::place::Place::Command`]
    /// has the keys that always work.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<MenuEntry>,
    /// The action it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
}

/// What the user did to a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum On {
    Click,
    /// Its value changed: a toggle, a field while typing, a choice.
    Change,
    /// Enter in a field.
    Submit,
    /// Something was dropped on it ([`Takes`]). [`Value::Drop`].
    Drop,
    /// Its label was typed over: F2, or a double click on it. [`Value::Text`] with the new one.
    /// While [`Look::is_renaming`] is set it also comes when the user gives up, with the label as
    /// it was.
    Rename,
    /// A row of a picker was switched.
    Pick,
    /// A name no row has was typed into a picker.
    Create,
    /// A double click.
    Open,
}

/// What a node does when the user does something to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub on: On,
    /// The add-on's number for it, which comes back with [`crate::message::ToAddon::Act`].
    pub action: u32,
}

/// The value an action brings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Value {
    #[default]
    None,
    Bool(bool),
    Text(String),
    Number(f64),
    /// The place in the choices.
    Index(u32),
    Clips(Vec<ClipId>),
    Drop(Drop),
    /// Rows wanted of a list.
    Range {
        first: u32,
        count: u32,
    },
    /// A row of a picker by its key, and whether it is on now.
    Picked {
        key: String,
        is_on: bool,
    },
    /// Where a part of a board ended: its key, its corner and its size.
    Placed {
        key: String,
        at: [f32; 2],
        size: [f32; 2],
    },
    /// Something this version does not know yet; no handler takes it.
    #[serde(other)]
    Newer,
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
    /// Said why it cannot be used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_because: Option<String>,
    /// The words of its tooltip; a picture's or an icon's name for a screen reader.
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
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
            Kind::Text { text, .. } | Kind::Chip { text, .. } | Kind::Field { text, .. } => {
                words.push(text);
            }
            Kind::Section { title } => words.push(title),
            Kind::Setting { label }
            | Kind::Button { label, .. }
            | Kind::Link { label }
            | Kind::Toggle { label, .. }
            | Kind::Check { label, .. }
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
