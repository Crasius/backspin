//! The places off this PC that keep
//! copies of the clips, which Storage's "Where clips go" shows (`crate::ui::bind::places`).
//!
//! This crate knows no add-on: the shell hands over each [`Place`] as plain data with its state in
//! words ([`SettingsPage::set_places`]) and carries out what the user asked ([`PlaceAsked`]).

use bsp_model::addon::AddonId;
use bsp_model::settings::Hotkey;

/// A place off this PC that can keep copies of the clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: AddonId,
    pub name: String,
    pub standing: Standing,
}

/// What an add-on adds to games' pages, as a tab beside the game's own; the shell draws it
/// ([`super::SettingsPage::shown_part`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamePart {
    /// The game it is for; without one it is for all.
    pub game: Option<bsp_model::game::GameId>,
    pub title: String,
}

/// Something an add-on does by a key, a row of the page Keys (`crate::ui::addon_keys`); the shell
/// says who has which key ([`SettingsPage::set_addon_keys`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonKey {
    pub id: String,
    /// What it does, and whose it is.
    pub label: String,
    pub addon: String,
    pub key: Option<Hotkey>,
    /// Why it does not have the key it would.
    pub note: Option<String>,
}

/// Something of an add-on's the search finds (`crate::ui::table::search`): the add-on, one of its
/// settings or a page of its own. The shell opens it ([`super::Action::OpenAddon`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonRow {
    pub label: String,
    pub hint: String,
    /// What it is found by, in lower case.
    pub words: String,
}

/// The add-ons' keys, the one the user just changed, and what the search finds beside them.
#[derive(Default)]
pub(crate) struct AddonKeys {
    pub all: Vec<AddonKey>,
    pub asked: Option<(String, Option<Hotkey>)>,
    pub rows: Vec<AddonRow>,
}

/// Whether a place gets copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The user can pick it.
    Off,
    /// It is picked, and this is what it does now.
    On(PlaceState),
    /// It is switched on but cannot run here, so it is no entry of the list; the words say so.
    Missing(String),
}

/// What a picked place does now, in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceState {
    pub words: String,
    pub tone: PlaceTone,
    pub fix: PlaceFix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceTone {
    /// Every clip that is due is there.
    Good,
    /// It works, waits or starts.
    Quiet,
    /// No clip goes there until the user acts.
    Warning,
}

/// The button at the end of a place's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceFix {
    Open,
    StartAgain,
}

/// What the user asked of the places.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceAsked {
    /// The list's entry: keep copies there, or only on this PC.
    Pick(Option<AddonId>),
    /// Open the place's page.
    Open(AddonId),
    StartAgain(AddonId),
}

/// The places.
#[derive(Default)]
pub(crate) struct Places {
    pub(crate) all: Vec<Place>,
}
