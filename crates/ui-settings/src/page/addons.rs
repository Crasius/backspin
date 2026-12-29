//! What add-ons bring into the settings.
//!
//! - **The places off this PC** that keep copies of the clips, which Storage's "Where clips go"
//!   shows (`crate::ui::bind::places`).
//! - **[`Added`]**: a tab on games' pages, keys on the page Keys, and looks on General. While none
//!   that is on brings any, nothing of it stands on a page.
//!
//! This crate knows no add-on: the shell hands over each [`Place`] as plain data with its state in
//! words ([`super::SettingsPage::set_places`]) and carries out what the user asked
//! ([`PlaceAsked`]).

use bsp_model::addon::AddonId;
use bsp_model::game::GameId;
use bsp_model::settings::Hotkey;
use egui::Rect;

/// A place off this PC that can keep copies of the clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: AddonId,
    pub name: String,
    pub standing: Standing,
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

/// What an add-on adds to games' pages, as a tab beside the game's own; the shell draws it
/// ([`Added::shown_part`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamePart {
    /// The game it is for; without one it is for all.
    pub game: Option<GameId>,
    pub title: String,
}

/// Something an add-on does by a key, a row of the page Keys (`crate::ui::bind::addon_keys`); the
/// shell says who has which key ([`Added::set_keys`]).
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

/// The looks add-ons bring, as the shell knows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub names: Vec<String>,
    /// The place of the one the app wears; `None` is Backspin's own.
    pub worn: Option<usize>,
}

/// What add-ons bring beside places (module doc).
#[derive(Default)]
pub struct Added {
    pub(crate) looks: Looks,
    pub(crate) parts: Vec<GamePart>,
    pub(crate) part_at: Option<(GameId, usize, Rect)>,
    pub(crate) keys: Vec<AddonKey>,
    pub(crate) changed_key: Option<(String, Option<Hotkey>)>,
}

impl Added {
    /// The looks as they are now.
    pub fn set_looks(&mut self, looks: Looks) {
        self.looks = looks;
    }

    /// The parts on games' pages, each a tab of its own beside the game's.
    pub fn set_parts(&mut self, parts: Vec<GamePart>) {
        self.parts = parts;
    }

    /// The part whose tab the page left empty for the shell this frame: the game, the place in the
    /// list the shell gave, and where the part goes, under [`crate::part_head`].
    pub fn shown_part(&mut self) -> Option<(GameId, usize, Rect)> {
        self.part_at.take()
    }

    /// What add-ons do by a key.
    pub fn set_keys(&mut self, keys: Vec<AddonKey>) {
        self.keys = keys;
    }

    /// The row whose key the user changed since the last call, with the new one or none.
    pub fn take_key(&mut self) -> Option<(String, Option<Hotkey>)> {
        self.changed_key.take()
    }
}
