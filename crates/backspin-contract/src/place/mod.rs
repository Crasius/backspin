//! Where an add-on can add something, and what it answers there.
//!
//! Every place works the same way. The add-on names a [`Contribution`] once, when it is set up.
//! When the app wants to show the place it sends `Show` with a [`Subject`], the add-on answers
//! with [`Content`], and answers again by itself whenever what it read has changed, until
//! `Hide`. The app never waits for the answer inside a frame.

pub mod point;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipId, Moment, Origin, Span};
use crate::drawing::Drawing;
use crate::group::{self, Known};
use crate::layer::{Drawn, Layer};
use crate::op::Track;
use crate::storage::Storage;
use crate::view::{Icon, MenuEntry, Node, Picture, Tone};
use crate::{Blob, is_default};
use point::Point;

/// A place in Backspin.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Place {
    // The window.
    /// A page with an entry in the navigation. Subject: none. Content: a view.
    Page,
    /// A dialog over the app, opened by the add-on. Subject: what it was opened with.
    Sheet,
    /// A small word or icon in the window's head. Content: a view of one line.
    Status,
    /// Something to do, found in the command search and by its key. It runs.
    Command,
    /// One step of the first start. Content: a view.
    FirstStart,

    // The wall.
    /// How a game's clips are grouped. Subject: the game with all its clips. Content: groups.
    /// Where only some clips of a group stand together (a filter is on, or it goes on over days)
    /// it is asked again with those alone, so its heading is about the clips under it.
    Wall,
    /// Above the wall while its game is picked. Subject: the game. Content: a view.
    WallHead,
    /// Above the wall while it shows something of this add-on ([`crate::view::Shows::key`]).
    /// Subject: that key. Content: a view.
    ShownHead,
    /// What a clip's card says. Subject: the clips in view. Content: cards.
    Card,
    /// A section of the list on the left of the wall, under its title; the first line, `All
    /// clips`, is the app's. Content: a view, whose [`Node::tools`] stand at the end of the title.
    Rail,
    /// A button above the wall. It runs with what that shows ([`Subject::Wall`]).
    WallTool,
    /// An entry in a clip's menu, also for a selection. Subject: the clips. Content: entries.
    ClipMenu,
    /// A part of a clip's details beside the wall, under its title. Subject: the clip. Content: a
    /// view.
    Details,
    /// An entry in the menu of a day or a group. Subject: its clips. Content: entries.
    GroupMenu,

    // The player.
    /// A panel beside the player. Subject: the clip. Content: a view.
    PlayerPanel,
    /// A part of the clip's details beside the player, above its moments and its sound. Subject:
    /// the clip. Content: a view that brings its own heading. The [`Node::tools`] of its root stand
    /// in the head of the details. One with [`crate::view::Look::is_alone`] has the whole room for
    /// that long. The keys of its nodes ([`crate::view::Look::key`]) work in the whole player.
    PlayerDetails,
    /// More moments on the timeline, or more about those there. Subject: the clip. Content: marks.
    Moments,
    /// A lane of its own under the timeline. Subject: the clip. Content: marks.
    Lane,
    /// Drawn over the picture, in the player and in an export. Subject: a stretch of frames.
    Overlay,

    // Settings.
    /// A page of the settings. Content: a view.
    Settings,
    /// A part of a game's page in the settings. Subject: the game. Content: a view.
    GameSettings,
    /// A row of the quick settings. Content: a view.
    Quick,
    /// An entry in the recorder's tray menu. It runs.
    Tray,

    // Behind the scenes.
    /// A place that keeps clips elsewhere ([`crate::storage`]). Subject: none. Content: a
    /// storage, or nothing while none is set up.
    Storage,
    /// An area of the app ([`crate::area`]) or a region another add-on opened, by its name:
    /// `backspin/player`, `league/match-heading`. How it stands there says [`Contribution::stands`].
    /// Subject: what the area is about, or what the region was opened with. Content: a view.
    Region(String),
    /// A place another add-on draws itself, from the values that are given to it
    /// ([`crate::point`]). Subject: what it is about, the reader's own data. Content: a value.
    Point(Point),
}

impl Place {
    /// Whether what stands there can do this.
    pub const fn takes(&self, does: Does) -> bool {
        match self {
            Self::Command | Self::WallTool | Self::Tray => matches!(does, Does::Runs),
            Self::ClipMenu | Self::GroupMenu => matches!(does, Does::Runs | Does::Asks),
            Self::Page
            | Self::Region(_)
            | Self::Details
            | Self::PlayerPanel
            | Self::PlayerDetails
            | Self::Settings => matches!(does, Does::Shows | Does::Asks),
            _ => matches!(does, Does::Shows),
        }
    }

    /// Whether what stands there can say a group. In a region the one who arranges them hears it. A
    /// part of a clip's details can only be what sorts it, which stands before the facts; the others
    /// have headings of their own.
    pub fn takes_group(&self, group: &group::Group) -> bool {
        match self {
            Self::ClipMenu
            | Self::GroupMenu
            | Self::Tray
            | Self::Page
            | Self::Settings
            | Self::WallTool
            | Self::Region(_) => true,
            Self::Details => group.is_spot() && group.known() == Some(Known::Organise),
            _ => false,
        }
    }
}

/// What a [`Contribution`] does, one of three; which ones a place takes says [`Place::takes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Does {
    /// It shows something, whenever its place appears.
    #[default]
    Shows,
    /// It runs when the user picks it.
    Runs,
    /// It decides itself whether it is there: a page is asked with [`Subject::Whether`] before it
    /// stands in the navigation, what stands in a region or in a clip's details before it has a tab
    /// there, an entry of a menu for its [`Content::Menu`] once that opens.
    Asks,
}

/// How a [`Contribution`] stands in a [`Place::Region`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stands {
    /// Beside what is there, with those of other add-ons.
    #[default]
    Beside,
    /// Around it: its view holds a [`crate::view::Kind::Original`], where what is there stands.
    /// Those of several add-ons lie in each other.
    Around,
    /// Instead of it. The user picks one for each region.
    Instead,
    /// Something this version does not know yet: it is not there.
    #[serde(other)]
    Newer,
}

/// One thing an add-on adds to one place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "each is one independent word of the SDK")]
pub struct Contribution {
    /// Unique in its add-on and stable over versions: the user's choices hang on it.
    pub id: String,
    pub place: Place,
    /// In a [`Place::Region`], how it stands there.
    #[serde(default, skip_serializing_if = "is_default")]
    pub stands: Stands,
    /// What the user reads: the entry, the page's name, the name of the grouping.
    #[serde(default, skip_serializing_if = "is_default")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// The game it is for; without one it is for all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// What it is called on a selection of several, with [`COUNT`] where their number stands: `Add
    /// tag to {count} clips`. Its title without one. One with [`Contribution::alone`] is called so
    /// only where it stands alone.
    #[serde(default, skip_serializing_if = "is_default")]
    pub title_of_many: String,
    /// The group it stands in ([`crate::group`]). What a menu answers is in it too, as far as its
    /// entries name none themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<group::Group>,
    /// What it says while no other add-on is in its group, so that no word of that stands over it:
    /// `Upload to the NAS` in place of `NAS`. Without it the group stands with this one alone.
    #[serde(default, skip_serializing_if = "is_default")]
    pub alone: String,
    /// What it does, by a name of its own that stays: entries of one add-on with the same one are
    /// one thing to the user and share a key. Without one it is its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Its key, `Ctrl+D`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Before the others when lower.
    #[serde(default, skip_serializing_if = "is_default")]
    pub order: i32,
    /// Only for clips whose video lies on this PC. The app checks it without asking.
    #[serde(default, skip_serializing_if = "is_default")]
    pub needs_video: bool,
    /// Only for clips with this track of sound ([`Clip::tracks`]). The app checks it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_track: Option<Track>,
    /// A layer that draws from the clip's recorded mouse and keys: only for clips that have them.
    /// The app checks it too.
    #[serde(default, skip_serializing_if = "is_default")]
    pub needs_input: bool,
    /// A wall tool that works on the app's filter ([`WallFilter`]): it stands in the filter's
    /// popover, above Clear all, and rests while nothing narrows the wall (the search is no
    /// filter) or while the add-on's own list beside it takes no new line, so has no menu.
    #[serde(default, skip_serializing_if = "is_default")]
    pub needs_filter: bool,
    /// Only for one clip. On a selection of several it is not there; one that is asked for its
    /// entries ([`Does::Asks`]) is asked about the clip whose menu it is.
    #[serde(default, skip_serializing_if = "is_default")]
    pub one_clip: bool,
    /// It changes the clip: it rests while another change of the clip is being saved, as the app's
    /// own entries that write do.
    #[serde(default, skip_serializing_if = "is_default")]
    pub changes_clip: bool,
    /// It stands as a button too in the bar that shows while clips are selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_selection_bar: Option<SelectionButton>,
    /// What becomes of it when its place appears or the user picks it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub does: Does,
    /// What the app's editor knows of an overlay. One without it covers the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<Box<Layer>>,
}

impl Contribution {
    /// The name of what it does ([`Contribution::action`]).
    pub fn action(&self) -> &str {
        self.action.as_ref().unwrap_or(&self.id)
    }

    /// One that does what its place is for; what else it says is set after.
    pub fn new(id: impl Into<String>, place: Place, title: impl Into<String>) -> Self {
        let does = if place.takes(Does::Runs) { Does::Runs } else { Does::Shows };
        Self {
            id: id.into(),
            place,
            stands: Stands::Beside,
            title: title.into(),
            icon: None,
            game: None,
            title_of_many: String::new(),
            group: None,
            alone: String::new(),
            action: None,
            key: None,
            order: 0,
            needs_video: false,
            needs_track: None,
            needs_input: false,
            needs_filter: false,
            one_clip: false,
            changes_clip: false,
            in_selection_bar: None,
            does,
            layer: None,
        }
    }
}

/// A button in the bar of a selection. It runs what the entry in the menu runs, with the
/// contribution's icon before its words, and the entry's key works on the selection too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectionButton {
    pub label: String,
    /// Its tooltip.
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// What a screen reader says for it with one clip selected: `Add the 1 clip selected to a
    /// collection`. The label without one.
    #[serde(skip_serializing_if = "is_default")]
    pub name_of_one: String,
    /// The same for several, with [`COUNT`] where their number stands.
    #[serde(skip_serializing_if = "is_default")]
    pub name_of_many: String,
}

/// What stands for the number of clips in the words of a [`Contribution`].
pub const COUNT: &str = "{count}";

/// `words` with `count` where [`COUNT`] stands.
pub fn counted(words: &str, count: usize) -> String {
    words.replace(COUNT, &count.to_string())
}

/// What a place is about at the moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Subject {
    #[default]
    None,
    /// Only whether the contribution is there now, about this ([`Does::Asks`]):
    /// [`Content::Nothing`] says no, anything else yes.
    Whether(Box<Self>),
    Game(String),
    Clip(Box<Clip>),
    Clips(Vec<Clip>),
    /// What the wall shows, by the add-on's own key ([`crate::view::Shows::key`]). The rail is
    /// asked with it for the clips of that line ([`Content::Clips`]).
    Shown(String),
    Wall(Wall),
    /// A game with all its clips, the newest first.
    Library {
        game: String,
        clips: Vec<Clip>,
    },
    /// Frames to paint ahead: `count` of them, from `from`, `step_us` apart.
    Frames {
        clip: Box<Clip>,
        from: Span,
        step_us: u32,
        count: u32,
        drawn: Box<Drawn>,
    },
    /// What a sheet, a region or a point was opened with; the add-on's own data.
    Own(Blob),
    /// Something this version does not know yet, so it has nothing to show for it.
    #[serde(other)]
    Newer,
}

/// What the wall shows, without its clips: a library has thousands, and a view asks for those it
/// draws by their places ([`crate::op::Question::OnWall`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wall {
    /// Which wall it is. The clips asked for by it are always those the add-on was told of here,
    /// whatever the wall shows by then.
    pub id: u64,
    /// How the user narrowed it.
    pub filter: WallFilter,
    /// How many clips it shows, the newest first.
    pub count: u32,
    /// How many there are without the filter and the search.
    pub all: u32,
}

/// How the user narrowed the wall with the app's own filter; nothing set is the whole library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct WallFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moment: Option<MomentFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(skip_serializing_if = "is_default")]
    pub only_favourites: bool,
    /// When the user asked where a clip is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
    /// [`Clip::session`]
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub session: BTreeMap<String, String>,
    /// The key of what this add-on itself shows there ([`crate::view::Shows::key`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
}

/// Only clips with enough moments of one kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct MomentFilter {
    pub kind: String,
    pub at_least: u32,
}

/// Where a clip is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// [`Clip::is_here`]
    pub is_here: bool,
    /// [`Clip::has_copy`]
    pub has_copy: bool,
}

/// What an add-on answers for a place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[expect(clippy::large_enum_variant, reason = "one exists per shown view, never a list of them")]
pub enum Content {
    /// Nothing to show here; the place stays as if the add-on were not there.
    #[default]
    Nothing,
    View(Node),
    Groups(Vec<Group>),
    /// One per clip that has something to say.
    Cards(Vec<Card>),
    Menu(Vec<MenuEntry>),
    Marks(Vec<Mark>),
    /// One per frame asked for.
    Frames(Vec<Drawing>),
    Storage(Box<Storage>),
    /// What it gives to a point, in the type of that.
    Value(Blob),
    /// What a line of the rail puts on the wall ([`Subject::Shown`]), with the key of the line.
    Clips {
        key: String,
        clips: Vec<ClipId>,
    },
}

/// What an add-on puts on the timeline: a moment of its own, or more about one that is there
/// (the same kind at the same time).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub moment: Moment,
    /// Below the preview while the pointer rests on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<Node>,
}

/// Clips that belong together on the wall. While only its game is shown the groups stand whole, in
/// the order the add-on gives them. Among other games' clips a group stands where its newest clip
/// does, and one that goes on over days (a scenario, a map) once for each time it was played.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    /// The add-on's own name for it, unique in its game.
    pub key: String,
    pub clips: Vec<ClipId>,
    pub heading: Heading,
    /// Its clips in one line that scrolls sideways, in place of rows.
    #[serde(skip_serializing_if = "is_default")]
    pub in_one_line: bool,
    /// The heading's menu.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<MenuEntry>,
}

/// Over the clips of a group. Every game's heading has this one form where games stand side by
/// side; over a single clip it is no heading at all, and its title and line stand on the card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heading {
    pub title: String,
    /// Before the title: a champion, a map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// Quieter words behind the title: `Ranked · 31 min`.
    #[serde(skip_serializing_if = "is_default")]
    pub line: String,
    /// Short words with a tone: `Victory`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chips: Vec<Badge>,
    /// Small ones at the end: the items of a build.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<NamedPicture>,
    /// Behind them, 96 by 24 points: how a score went, how close a match was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing: Option<Drawing>,
    /// A view of its own in place of all that, on the wall of this game alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_game_view: Option<Box<Node>>,
}

/// A picture and what it shows, for the user who does not know it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedPicture {
    pub picture: Picture,
    #[serde(default)]
    pub name: String,
}

/// What an add-on says on a clip's card. The picture, the length and the moments stay the app's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub clip: ClipId,
    /// In the picture's corner.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Badge>,
    /// Stands in the place of the clip's title when the user gave it none.
    #[serde(skip_serializing_if = "is_default")]
    pub title: String,
    /// The second line.
    #[serde(skip_serializing_if = "is_default")]
    pub line: String,
    /// A small round picture before the words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

/// A small mark on a card, in white on a dark ground. An icon alone in [`Tone::Accent`] stands on
/// that colour; in another tone it has the tone's colour itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Badge {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "is_default")]
    pub text: String,
    /// Words for an icon alone where there is more room than on a card: beside the player.
    #[serde(skip_serializing_if = "is_default")]
    pub long_text: String,
    #[serde(skip_serializing_if = "is_default")]
    pub tone: Tone,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// How far something is, 0 to 1: a ring around an icon alone, with words a bar along the
    /// picture's foot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    /// For a job in steps, which one `progress` is of, and of how many: `[2, 3]`. The bar has a
    /// piece for each, the last one a short one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<[u8; 2]>,
}

impl Badge {
    /// The words of its tooltip.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    /// Words for an icon alone where there is more room than on a card: beside the player.
    #[must_use]
    pub fn long_text(mut self, text: impl Into<String>) -> Self {
        self.long_text = text.into();
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// How far it is, 0 to 1.
    #[must_use]
    pub fn progress(mut self, part: f32) -> Self {
        self.progress = Some(part);
        self
    }

    /// The step of a job that [`Self::progress`] is of, and how many it has.
    #[must_use]
    pub fn step(mut self, at: u8, of: u8) -> Self {
        self.step = Some([at, of]);
        self
    }
}
