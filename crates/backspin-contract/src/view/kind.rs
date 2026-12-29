//! What a node is: a widget each.

use serde::{Deserialize, Serialize};

use super::{Icon, MenuEntry, Picture, TextStyle, Weight};
use crate::clip::ClipId;
use crate::drawing::Drawing;
use crate::is_default;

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

/// One number of [`Kind::Figures`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Figure {
    /// `None` while it is not known: a dash stands there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub label: String,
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
    /// The first child beside the second in halves, as on the app's own settings pages; below each
    /// other where one of them would get less than `least`. The first keeps to its half while the
    /// second is [`Kind::Nothing`].
    Columns {
        least: f32,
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
    /// A line between two parts. In a card of settings [`super::Look::height`] is the room under
    /// it.
    Divider,

    // Beside [`Kind::Setting`] in a card of settings.
    /// A line about the rows above it, with the sign of its tone. A button as its child stands at
    /// its end.
    Message {
        text: String,
    },
    /// Big numbers over what they count, in even columns.
    Figures(Vec<Figure>),
    /// How far something is, 0 to 1, below words that say it: `text` at the start, `detail` at the
    /// end.
    Meter {
        text: String,
        #[serde(default, skip_serializing_if = "is_default")]
        detail: String,
        part: f32,
    },
    /// How much of something is used, 0 to 1, in the colour of its tone. However little is, it
    /// shows; [`super::Look::hint`] says it for a screen reader.
    Level(f32),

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
    /// A word with a check mark that shows for a moment and fades: `Saved`. It does so whenever
    /// `times` has risen while it is on the screen; without words it is gone at once.
    Flash {
        text: String,
        times: u32,
    },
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
    /// A secret of the add-on ([`crate::package::SettingKind::Secret`]) to type in. What is typed
    /// never comes to the add-on: a change says whether something stands there
    /// ([`super::Value::Bool`]), and a button that names it keeps it ([`super::Look::keeps`]). It
    /// starts empty each time.
    Secret {
        name: String,
        #[serde(default, skip_serializing_if = "is_default")]
        placeholder: String,
        /// Its letters show, as those of a user name: for the half of a key that is none.
        #[serde(default, skip_serializing_if = "is_default")]
        is_shown: bool,
    },
    /// A number with its two signs, which [`super::Look::signs`] names.
    Number {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        unit: String,
    },
    /// Bits a second, shown in a unit the user picks beside it.
    Rate {
        value: f64,
        min: f64,
        max: f64,
    },
    /// A time of the day in minutes from midnight; its two signs go by whole hours.
    Hour(u16),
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
