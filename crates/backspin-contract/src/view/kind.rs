//! What a node is: a widget each.

use serde::{Deserialize, Serialize};

use super::{
    Amount, Arranged, Effect, Icon, Letters, MenuEntry, Picture, SheetParts, TextStyle, Tone,
    Weight,
};
use crate::clip::ClipId;
use crate::drawing::{Color, Drawing};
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
    /// A dot in this colour: there is something to say about this one, and `hint` says it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Tone>,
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
        /// The first is above the second.
        #[serde(default, skip_serializing_if = "is_default")]
        is_down: bool,
        /// The least each of them has, in points.
        #[serde(default, skip_serializing_if = "is_default")]
        least: [f32; 2],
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
    /// One of the cards that stand over the app like those of the clip viewer. In a sheet that is a
    /// stage the last one has the sheet's head and its foot.
    Surface,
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
        /// What stands behind `text` in the same lines, each with a look of its own.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runs: Vec<Run>,
    },
    /// How many clips the wall shows now, `6 clips`: the app says it, as it follows the filter and
    /// the search. For what stands over the wall ([`crate::place::Place::ShownHead`]).
    ShownCount,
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
    /// Looks like a search field and opens something when it is clicked
    /// ([`On::Click`](super::On::Click)). Its key does the same while its place is on the screen
    /// and nobody types.
    Opener {
        label: String,
        #[serde(default, skip_serializing_if = "is_default")]
        key: String,
    },
    /// Small words in one box with a field behind them: `×` takes one out
    /// ([`On::Remove`](super::On::Remove)), Enter adds what was typed
    /// ([`On::Submit`](super::On::Submit)) and empties the field. [`On::Leave`](super::On::Leave)
    /// is when the keyboard goes elsewhere.
    Tokens {
        tokens: Vec<String>,
        placeholder: String,
        /// The field takes the keyboard when this begins to be said.
        #[serde(default, skip_serializing_if = "is_default")]
        takes_focus: bool,
    },
    /// A field over what it finds, with the keyboard in it from the start. Its children are the
    /// lines it found, the first one marked; its [`Node::tools`](super::Node::tools) stand between
    /// the two. The arrows walk the lines while the field keeps the keyboard. Enter changes the
    /// line the user walked to; without a walk it is [`On::Submit`](super::On::Submit) with the
    /// words. Every letter is [`On::Change`](super::On::Change). Escape empties the field, then it
    /// is [`On::Leave`](super::On::Leave), which also comes when the place closes.
    Finder {
        /// As [`Kind::Field`]'s.
        text: String,
        placeholder: String,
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
    /// [`Node::tools`](super::Node::tools) show under the pointer.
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
    /// The lines a user sorts by, whose names stand in other places of the app too: the root of a
    /// [`crate::place::Place::Rail`]. Its lines are its children, its
    /// [`Node::tools`](super::Node::tools) stand at the end of its title. Those that show clips
    /// ([`super::Shows`]) are also the choices of a field in the wall's filter. The keys of its
    /// [`super::Look::menu`] work on the whole page.
    Shelf {
        /// What one of them is, `Collection`: the name of the field.
        one: String,
        /// The field's choice for none of them: `All collections`.
        all: String,
        /// The buttons that show and hide the list, with the app's key for it: `Show collections`.
        show: String,
        hide: String,
        /// What a screen reader says for the field over a line's name: `Collection name`.
        naming: String,
    },
    /// One thing among others that is switched as a whole: a folder the clip is in, a tag it has.
    Tick {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
        is_on: bool,
        /// Its place among its kind: the app gives each its own of a few colours, so that
        /// neighbours differ.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hue: Option<u32>,
        /// Why it is on without the user, `Auto`: it cannot be switched then.
        #[serde(default, skip_serializing_if = "is_default")]
        by_itself: String,
    },
    /// A line in a frame that reads as one sentence. Each value is a button that opens its choice
    /// ([`On::Pick`](super::On::Pick) with the phrase's key). The children stand at its end. What
    /// does not fit is cut and said under the pointer.
    Sentence {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
        /// `Clips`, before the phrases; all there is without them.
        start: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        phrases: Vec<Phrase>,
    },
    /// Rows to pick from, with a field over them while it has a placeholder. The app narrows them
    /// itself while the user types: those that start with the words first, then those that hold
    /// them, each in the order given. A click and Space switch a row; Enter on a row switches it,
    /// Enter in the field the first one, or it creates, and both close the sheet the picker stands
    /// in.
    Picker {
        rows: Vec<PickRow>,
        #[serde(default, skip_serializing_if = "is_default")]
        placeholder: String,
        /// Offered for a name no row has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        create: Option<Create>,
        /// The rows that stand there at once; the user reaches more by typing. All without it.
        #[serde(default, skip_serializing_if = "is_default")]
        most: u32,
        /// One pick is all: a click closes the sheet it stands in too.
        #[serde(default, skip_serializing_if = "is_default")]
        is_one: bool,
    },
    /// Rows drawn as far as they are in view. The children are the rows from `first`; the app asks
    /// for others with [`Value::Range`](super::Value::Range).
    List {
        count: u32,
        row_height: f32,
        #[serde(default, skip_serializing_if = "is_default")]
        first: u32,
        /// Where they are not all as high: so many rows of that height, one after the other.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        heights: Vec<(u32, f32)>,
        /// The rows that head those below them: the one whose part is at the top stays there.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        heads: Vec<u32>,
        /// The first child is the head of the first row, which stands before it in the list.
        #[serde(default, skip_serializing_if = "is_default")]
        has_head: bool,
    },

    // The app's own parts.
    /// Clips as the library shows them, with picture, moments and menu.
    Clips {
        clips: Vec<ClipId>,
        #[serde(default, skip_serializing_if = "is_default")]
        in_one_line: bool,
    },
    Player(ClipId),
    /// A place for others ([`crate::place::Place::Region`]): one this add-on opens, whose children
    /// stand there while nobody replaces them; or, in what stands around or instead of an area, one
    /// that lies in that area, where the app says itself what it is about.
    Region {
        name: String,
        #[serde(default)]
        subject: crate::Blob,
    },
    /// What stood in the region before the add-on whose view this is stood around or instead of it.
    Original,
    /// In what stands instead of an area: what other add-ons have there, beside what is in it or by
    /// an older place that lies in it (`crate::area::AppArea::holds`). Its own children stand
    /// before them, each a [`Kind::Titled`] where the user has a word for it.
    Added,
    /// How those who stand in the [`Kind::Region`] or the [`Kind::Added`] it is a child of stand to
    /// each other; below each other without one. It takes no room itself.
    Arranged(Arranged),
    /// In the tree of a [`Kind::Arranged`]: where one of them goes, by [`super::Guest::name`]. A
    /// child of a [`Kind::Added`] is called `#0` by its place among them. What stands around one
    /// alone is not there while it has nothing to show.
    Guest(String),
    /// The view of a sheet with what stands around it: five children in this order, each
    /// [`Self::Nothing`] where there is none. What stands over its title, its view, what stands in its
    /// foot, and the buttons that lead to the one before and the one after.
    Sheet(Box<SheetParts>),
    /// What the user calls its child where that is one of several.
    Titled {
        title: String,
    },

    /// Parts the user moves and sizes: the app does the dragging, the lines they land on and the
    /// keys, and says where a part ends ([`On::Change`](super::On::Change) with
    /// [`Value::Placed`](super::Value::Placed)).
    Board {
        /// In units of the add-on's own; the app fits the board into its room.
        size: [f32; 2],
        /// Parts land on multiples of it; zero for anywhere.
        #[serde(default, skip_serializing_if = "is_default")]
        step: f32,
        /// At most [`BoardPart::MOST`]; the app draws no more.
        parts: Vec<BoardPart>,
        /// The key of the part that has its handles; empty for none. A click on another one is
        /// [`On::Pick`](super::On::Pick) with [`Value::Picked`](super::Value::Picked).
        #[serde(default, skip_serializing_if = "is_default")]
        picked: String,
        /// Else a part goes back when it is dropped on another one.
        #[serde(default, skip_serializing_if = "is_default")]
        may_overlap: bool,
    },
    /// Something this version does not know yet: it draws nothing and takes no room.
    #[serde(other)]
    Newer,
}

impl Kind {
    /// Whether it takes no room and no gap.
    pub const fn is_nothing(&self) -> bool {
        matches!(self, Self::Nothing | Self::Newer | Self::Arranged(_))
    }

    /// So many rows, all of them as high, of which the node holds those from `first` on.
    pub const fn list(count: u32, row_height: f32, first: u32) -> Self {
        let heights = Vec::new();
        Self::List { count, row_height, first, heights, heads: Vec::new(), has_head: false }
    }

    /// Words in one look.
    pub fn text(text: impl Into<String>, style: TextStyle) -> Self {
        Self::Text { text: text.into(), style, runs: Vec::new() }
    }
}

/// A piece of a [`Kind::Text`] with a look of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    /// `{}` in it stands for what [`Run::says`] comes to.
    pub text: String,
    /// Before the words, as high as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ink: Option<Color>,
    /// Behind the words: a marked place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    #[serde(skip_serializing_if = "is_default")]
    pub letters: Letters,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<WordLine>,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<Says>,
    /// It is a link, and this is what the add-on hears of a click on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
    /// What a click on it does in the app before that; with either of them it is a link.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub does: Vec<Effect>,
}

impl Run {
    pub const fn is_link(&self) -> bool {
        self.action.is_some() || !self.does.is_empty()
    }
}

/// A line at words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WordLine {
    Under,
    Through,
}

/// A number in words that follows a value in the app. Its room is that of the widest it can be, so
/// nothing around it moves while it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Says {
    pub number: Amount,
    pub form: Form,
}

/// How a number is said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Form {
    /// With so many digits behind the point.
    Number(u8),
    /// Seconds as `1:05`.
    Time,
    /// The one of these at this place, the first at 0.
    OneOf(Vec<String>),
}

impl Default for Form {
    fn default() -> Self {
        Self::Number(0)
    }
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

/// A part of a [`Kind::Sentence`]: `from Counter-Strike 2`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phrase {
    pub key: String,
    /// `from`
    pub lead: String,
    /// `Counter-Strike 2`
    pub value: String,
    /// What the value is, for a screen reader: `Game`.
    pub name: String,
    pub hint: String,
}

/// What a [`Kind::Picker`] offers for a name no row has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Create {
    /// `{name}` stands for the name: `Create “{name}”`. Where rows have a path ([`PickRow::path`])
    /// and the typed one begins with a path that is there, it is the name behind that.
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
}

/// A row of a [`Kind::Picker`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickRow {
    pub key: String,
    pub label: String,
    /// Quieter words before it, `For video / `: where it is. Typing `for video / raw` means it.
    #[serde(skip_serializing_if = "is_default")]
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Whether it is picked; `None` when it is for some of what this is about.
    pub is_on: Option<bool>,
    /// It has no box: it is something to do.
    #[serde(skip_serializing_if = "is_default")]
    pub is_action: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub is_danger: bool,
    /// Quieter words at its end: `1 of 3`.
    #[serde(skip_serializing_if = "is_default")]
    pub detail: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// Rows that follow each other with the same group stand under it as their heading; under a
    /// line when the next ones have none. While the user types there are neither.
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
    /// A number that belongs to it, at its end between `−` and `+` ([`On::Set`](super::On::Set)).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<Count>,
    /// In place of a row that is picked: its label and these side by side, one of them chosen
    /// ([`On::Set`](super::On::Set) with its place).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub chosen: u32,
}

/// The number of a [`PickRow`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Count {
    pub value: u32,
    pub least: u32,
    /// What `−` and `+` do, for a screen reader: `Fewer kills`, `More kills`.
    pub fewer: String,
    pub more: String,
}

impl PickRow {
    /// Quieter words before it: where it is.
    #[must_use]
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    /// The words of its tooltip.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Something that cannot be taken back.
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.is_danger = true;
        self
    }

    /// A number at its end, at least `least`, and what `−` and `+` are called.
    #[must_use]
    pub fn count(
        mut self,
        (value, least): (u32, u32),
        fewer: impl Into<String>,
        more: impl Into<String>,
    ) -> Self {
        self.count = Some(Count { value, least, fewer: fewer.into(), more: more.into() });
        self
    }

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
