//! An add-on as a package, before any of its code runs.
//!
//! ```text
//! addons/<id>/
//!   addon.json      this module: written by `backspin pack`, never by hand
//!   addon.wasm      the code; absent for a theme or a game the screen rules alone read
//!   pictures/ words/ game/
//! ```
//!
//! `pack` builds the add-on, sends it [`crate::message::ToAddon::Setup`] and writes down what
//! it answered ([`Setup`]). So the app can draw its entries, the recorder can know its game and
//! the user can read what it may do, all without starting it.

use serde::{Deserialize, Serialize};

use crate::is_default;
use crate::place::Contribution;
use crate::view::{Choice, Icon};

/// `addon.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Package {
    /// The folder's name too: small letters, digits and `-`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// The generation of the contract it was built with ([`crate::CONTRACT`]).
    pub contract: u32,
    /// What it is good for, in one sentence.
    pub description: String,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Whether it has code.
    pub has_code: bool,
    #[serde(flatten)]
    pub setup: Setup,
}

/// What an add-on says about itself when it is set up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub contributions: Vec<Contribution>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Wish>,
    /// The topics it listens to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    /// The interfaces it provides, `backspin.tags/1`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<String>,
    /// The interfaces it cannot work without.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// The settings the app draws for it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    /// The regions it opens to others.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    /// Whether it works while no window is open and no game of it runs.
    #[serde(skip_serializing_if = "is_default")]
    pub works_in_background: bool,
    /// The games it brings, each as the JSON `bsp-integration` reads.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    /// Colours and corners. The user can pick them for the whole app; the add-on's own pages wear
    /// them always.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
}

/// A permission with the reason the user reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub permission: Permission,
    pub reason: String,
}

/// What an add-on may do beyond showing things and keeping its own data.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// A host by its name, `discord.com`; `*.example.com` for all below it.
    Internet(String),
    /// Send a clip's video or picture to the hosts it may reach.
    SendClips,
    /// Read a folder: `steam:730/game/csgo` for a game's install, `appdata:Name` for a
    /// program's data. Never written.
    Files(String),
    /// Offer a clip to other devices at home.
    HomeNetwork,
    /// Titles, tags, favourites, pictures, sound.
    ChangeClips,
    /// Put new clips into the library.
    MakeClips,
    DeleteClips,
    /// Start and stop recordings of its own.
    Record,
    /// Say what happens in the game it brings.
    Game,
}

impl Permission {
    /// Whether this one, granted, covers `asked`.
    pub fn covers(&self, asked: &Self) -> bool {
        match (self, asked) {
            (Self::Internet(own), Self::Internet(host)) => match own.strip_prefix("*.") {
                Some(domain) => host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')),
                None => own == host,
            },
            _ => self == asked,
        }
    }
}

/// One setting; the app draws it and keeps its value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setting {
    /// The field's name.
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// The heading it stands under.
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
    pub kind: SettingKind,
    /// Whether a game can have a value of its own.
    #[serde(skip_serializing_if = "is_default")]
    pub is_per_game: bool,
    /// The key of a switch that must be on for this one to matter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

/// What a setting holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SettingKind {
    #[default]
    Switch,
    Number { min: f64, max: f64, step: f64, unit: String },
    Text { placeholder: String },
    /// Kept by Windows; the add-on never sees the value.
    Secret { placeholder: String },
    /// One of the variants of an enum: its names, and what the user reads.
    Choice { values: Vec<String>, choices: Vec<Choice> },
    Folder,
    Key,
}

/// A look: colours by role as `#rrggbb`, for dark and for light.
///
/// `frame`, `text_primary` and `accent` are enough: the other surfaces, words and lines follow them,
/// and a colour that would not read is moved until it does. A half that names nothing is ours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// What the user picks it by; the add-on's name when empty.
    #[serde(skip_serializing_if = "is_default")]
    pub name: String,
    #[serde(skip_serializing_if = "is_default")]
    pub dark: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub light: std::collections::BTreeMap<String, String>,
    /// The corner of a card in points; the others follow it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<u8>,
}

impl Theme {
    /// A look for the dark half; the light one stays Backspin's.
    pub fn dark<const N: usize>(colors: [(&str, &str); N]) -> Self {
        Self::both(colors, [])
    }

    /// A look for both halves.
    pub fn both<const N: usize, const M: usize>(
        dark: [(&str, &str); N],
        light: [(&str, &str); M],
    ) -> Self {
        let own = |(role, color): (&str, &str)| (role.to_owned(), color.to_owned());
        Self { dark: dark.map(own).into(), light: light.map(own).into(), ..Self::default() }
    }
}
