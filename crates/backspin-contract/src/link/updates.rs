//! What the host says of the versions there are of our add-ons ([`Updates`]), once somebody asked.

use serde::{Deserialize, Serialize};

use crate::is_default;
use crate::package::Other;

/// Whoever speaks so far knows [`super::FromHost::Updates`] and may ask for them.
pub const UPDATES: u32 = 4;

/// What there is beyond what is here ([`super::ToHost::LookForUpdates`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    pub looks: Looks,
    /// Every add-on of ours that has a version nobody has installed here, by their ids; also those
    /// that are not here at all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<NewVersion>,
}

/// How the look at the list went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Looks {
    /// Nobody asked since the last window came.
    #[default]
    Not,
    Looking,
    Done,
    /// Why there is no list, for the user.
    Failed(String),
}

/// The newest version of an add-on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewVersion {
    pub addon: String,
    pub name: String,
    pub version: String,
    /// The version that is here; none for an add-on that is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// How much there is to load.
    pub bytes: u64,
    /// What changed, in the user's language.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub news: String,
    /// The others it needs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Other>,
    /// Why it does not run here, for the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cannot: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub step: Step,
}

/// How far a version is that somebody wanted ([`super::ToHost::Update`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// Nobody did, or it waits for a yes ([`super::FromHost::WantsMore`]).
    #[default]
    Offered,
    /// So many hundredths of it are here.
    Loading(u8),
    Installing,
    Done,
    /// Why it is not installed, for the user.
    Failed(String),
}
