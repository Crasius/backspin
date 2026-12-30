//! How those who stand in one place stand to each other, where the add-on that opened the place
//! says it.
//!
//! The app lays them out by [`Arrange`] itself, at once, whoever comes and goes. An add-on that
//! wants something else arranges them in a tree of its own, from what it is told of them ([`Guest`]):
//! a [`Kind::Guest`](super::Kind::Guest) stands where each is to go. It does so again when others are
//! there, and whom it did not know when it last answered stands below the rest until then.

use serde::{Deserialize, Serialize};

use super::Icon;
use crate::group::Group;
use crate::is_default;

/// How those who stand in a place stand to each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arrange {
    /// Below each other.
    #[default]
    Below,
    /// Beside each other in one line, each as wide as the others.
    Beside,
    /// Beside each other, each as wide as it is, and on in the next line.
    Flow,
    /// In so many columns, each as wide as the others.
    Grid(u16),
    /// One at a time, with a tab for each. The app remembers which one the user picked.
    Tabs,
    /// Each behind a line with its title, which opens it.
    Fold,
    /// Something this version does not know yet: [`Arrange::Below`].
    #[serde(other)]
    Newer,
}

/// What a [`Kind::Arranged`](super::Kind::Arranged) says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arranged {
    pub how: Arrange,
    /// The title of each stands over it.
    #[serde(skip_serializing_if = "is_default")]
    pub is_titled: bool,
    /// Whom the add-on's own tree was made for, by [`Guest::name`]; that tree is the child of the node.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<String>,
    /// With [`Arrange::Tabs`]: whose tab the add-on opens, by [`Guest::name`]. The user can pick
    /// another one, which the node hears as its `Change` with that name; until this says something
    /// else, theirs stands open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
}

/// Somebody who has something in a place, for the add-on that arranges them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guest {
    /// `<add-on>/<contribution>`, which stays.
    pub name: String,
    /// What the user calls it; empty where it says nothing.
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
    /// The name of its add-on.
    pub addon: String,
}
