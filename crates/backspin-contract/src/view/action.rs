//! What a user can do to a node, and what comes back.

use serde::{Deserialize, Serialize};

use super::{Effect, HandAt, Icon};
use crate::clip::ClipId;
use crate::group::Group;
use crate::is_default;

/// Clips a node puts on the wall when it is clicked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shows {
    /// What the wall is called then.
    pub title: String,
    /// They stand there in the same frame. A line of the rail with a key has none here: the app
    /// asks for them once the user comes to it and for as long as the wall shows it
    /// ([`crate::place::Subject::Shown`]), so the rail is as small with ten thousand clips as with
    /// ten.
    #[serde(skip_serializing_if = "is_default")]
    pub clips: Vec<ClipId>,
    /// The add-on's own name for it. By it the app knows the node again: it is lit while the
    /// wall shows it, the wall follows when its clips change, and goes back to all clips when no
    /// node has this key any more. [`crate::place::Place::ShownHead`] is asked with it.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// What stands on the wall while there is no clip in it and the user narrowed nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty: Option<Box<EmptyWall>>,
    /// Takes the filter away that is there: these clips stand for what it found.
    #[serde(skip_serializing_if = "is_default")]
    pub clears_filter: bool,
}

/// The words of a wall without clips, with one way out: back to all clips.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmptyWall {
    pub icon: Option<Icon>,
    pub title: String,
    pub text: String,
    /// The button that leads back.
    pub way: String,
}

/// Words with an amount in them, where the app knows the amount and the add-on the words:
/// `{count}` stands for the number in `many`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counted {
    pub one: String,
    pub many: String,
}

impl Counted {
    pub fn of(&self, count: usize) -> String {
        if count == 1 { self.one.clone() } else { self.many.replace("{count}", &count.to_string()) }
    }

    pub fn is_empty(&self) -> bool {
        self.one.is_empty() && self.many.is_empty()
    }
}

/// Things a node does not take, and why. A drop of one comes all the same: the handler refuses it
/// with the same words, and the user reads them after the drop too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refuses {
    pub items: Vec<String>,
    /// Without a word they are none of its business, and what is around it may take them.
    pub because: String,
    /// Only before and after it, or only on it; anywhere without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beside: Option<bool>,
}

/// What a node takes when something is dropped on it, known before anything is dragged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Takes {
    /// Said under the pointer while clips are over it: `Add 3 clips to Aces`. Empty when it takes
    /// none.
    #[serde(skip_serializing_if = "Counted::is_empty")]
    pub clips: Counted,
    /// Said while Shift is held over it and the wall shows something of this add-on
    /// ([`Shows::key`]): the drop then takes the clips out of that ([`Drop::from`]). Empty when
    /// Shift means nothing here.
    #[serde(skip_serializing_if = "Counted::is_empty")]
    pub moves: Counted,
    /// Said under the pointer while something another node carries is over it: `Move into Aces`.
    /// Empty when it takes nothing of that kind.
    #[serde(skip_serializing_if = "is_default")]
    pub items: String,
    /// Said over its edges, where an item is dropped before or after it instead of on it: `Move
    /// here`. Empty when there is no order. They are the upper and the lower one, or the left and
    /// the right one where its neighbours stand beside it. With the keyboard, Alt and the arrows do
    /// the same: along the way past a neighbour, the other way into what stands beside the one it
    /// is in. A [`super::Kind::Item`] goes up and down past its neighbour, right into the line
    /// above, left behind the line it is in.
    #[serde(skip_serializing_if = "is_default")]
    pub beside: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refuses: Vec<Refuses>,
}

impl Takes {
    /// Why `item` is not taken at `spot`, where it is not.
    pub fn refusal(&self, item: &str, spot: Spot) -> Option<&str> {
        let is_beside = spot != Spot::On;
        let holds = |own: &&Refuses| {
            own.beside.is_none_or(|beside| beside == is_beside)
                && own.items.iter().any(|own| own == item)
        };
        self.refuses.iter().find(holds).map(|own| own.because.as_str())
    }
}

/// What was dropped, and where: the value of [`On::Drop`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drop {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipId>,
    /// What a node of this add-on carries ([`Look::drags`](super::Look::drags)).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// What went with it ([`Look::drags_too`](super::Look::drags_too)), in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<String>,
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
///
/// One with entries of its own opens them beside it. With an action as well it runs by itself, and
/// they are the other ways to do the same: the one it runs as has the check mark.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuEntry {
    pub label: String,
    /// The group it stands in, where the menu holds what several add-ons have
    /// ([`crate::group`]); one without words has nothing itself and puts its `entries` there.
    /// Without a group it stands in that of its contribution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
    /// What it says while no other add-on is in its group ([`crate::place::Contribution::alone`]).
    #[serde(skip_serializing_if = "is_default")]
    pub alone: String,
    /// A quiet word at its end: what it comes to, `1080p60 · 12 MB`.
    #[serde(skip_serializing_if = "is_default")]
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Said beside a disabled entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_because: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub is_checked: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub is_danger: bool,
    /// Its key, `F2` or `Ctrl+Shift+N`, shown at its end. It works while the menu is open and while
    /// the node that has it has the focus; for a [`Kind::Menu`](super::Kind::Menu) while anything
    /// in its view has it. In [`crate::place::Place::Status`] it never does: a
    /// [`crate::place::Place::Command`] has the keys that always work.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<MenuEntry>,
    /// A quiet line below `entries`.
    #[serde(skip_serializing_if = "is_default")]
    pub note: String,
    /// The action it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
    /// What happens in the app at once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub does: Vec<Effect>,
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
    /// While [`Look::is_renaming`](super::Look::is_renaming) is set it also comes when the user
    /// gives up, with the label as it was.
    Rename,
    /// A row of a picker was switched.
    Pick,
    /// A name no row has was typed into a picker.
    Create,
    /// A double click.
    Open,
    /// The user came to it: with [`Value::Bool`] true once it is on the screen, with false when
    /// the pointer is back in the window, as after a look at the browser.
    Arrive,
    /// The `×` of a chip, or of a word in [`Kind::Tokens`](super::Kind::Tokens); there with
    /// [`Value::Text`].
    Remove,
    /// The number or the choice of a picker's row. [`Value::Set`].
    Set,
    /// The user is done with a [`Kind::Finder`](super::Kind::Finder), or its place closed.
    Leave,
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
    /// What a [`super::Hand`] did.
    Hand(HandAt),
    /// Where a [`super::Behaviour::Point`] is.
    Point([f64; 2]),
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
    /// The number of a picker's row, or the place of its choice.
    Set {
        key: String,
        value: u32,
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

impl From<bool> for Value {
    fn from(is_on: bool) -> Self {
        Self::Bool(is_on)
    }
}

impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
