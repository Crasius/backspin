//! What a user can do to a node, and what comes back.

use serde::{Deserialize, Serialize};

use super::Icon;
use crate::clip::ClipId;
use crate::is_default;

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
///
/// One with entries of its own opens them beside it. With an action as well it runs by itself, and
/// they are the other ways to do the same: the one it runs as has the check mark.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuEntry {
    pub label: String,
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
    /// Its key, `F2` or `Ctrl+Shift+N`, shown at its end. It works while the menu is open and
    /// while the node that has it has the focus; for a [`Kind::Menu`] while anything in its view
    /// has it. In [`crate::place::Place::Status`] it never does: a [`crate::place::Place::Command`]
    /// has the keys that always work.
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
    /// The user came to it: with [`Value::Bool`] true once it is on the screen, with false when
    /// the pointer is back in the window, as after a look at the browser.
    Arrive,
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
