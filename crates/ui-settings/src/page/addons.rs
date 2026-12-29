//! The add-ons' switches, which the app's Add-ons page draws, and the places off this PC that keep
//! copies of the clips, which Storage's "Where clips go" shows (`crate::ui::bind::places`).
//!
//! This crate knows no add-on: the shell hands over each [`Place`] as plain data with its state in
//! words ([`SettingsPage::set_places`]) and carries out what the user asked ([`PlaceAsked`]). The
//! same way Storage's "Move clips" shows a move from one place to another ([`Moving`],
//! `crate::ui::bind::moving`), which the shell runs ([`MoveAsked`]).

use bsp_model::addon::AddonId;
use bsp_model::settings::Hotkey;

use super::SettingsPage;
use crate::logic::fields::Field;
use crate::save::When;

/// A place off this PC that can keep copies of the clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: AddonId,
    pub name: String,
    pub standing: Standing,
}

/// What an add-on adds to games' pages, as a tab beside the game's own; the shell draws it
/// ([`SettingsPage::shown_part`]).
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

/// The add-ons' keys and the one the user just changed.
#[derive(Default)]
pub(crate) struct AddonKeys {
    pub all: Vec<AddonKey>,
    pub asked: Option<(String, Option<Hotkey>)>,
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

/// What "Move clips" shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Moving {
    Plan(MovePlan),
    Run(MoveRun),
}

/// A move the user can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    /// The places that are on, two at least.
    pub places: Vec<(AddonId, String)>,
    /// The picked ones, as indices of `places`.
    pub from: usize,
    pub to: usize,
    /// The copies in the first place go once the second has its own.
    pub is_delete: bool,
    /// How many clips that is and how large they are, or why there is nothing to move.
    pub amount: String,
    pub can_start: bool,
    /// What is in the way, or what the user should know first.
    pub warning: Option<String>,
    /// The question before a move that deletes: its title, then its lines.
    pub question: Vec<String>,
}

/// A move that runs, waits or ended.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveRun {
    /// How many clips are moved, of all.
    pub title: String,
    /// From where to where.
    pub places: String,
    /// The part of the bytes that is moved, 0 to 1, and in words.
    pub fraction: f32,
    pub amount: String,
    pub lines: Vec<MoveLine>,
}

/// A line under a move, with its button: the label, the accessible name and what it asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveLine {
    pub words: String,
    pub tone: PlaceTone,
    pub fix: Option<(&'static str, String, MoveAsked)>,
}

/// What the user asked of a move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveAsked {
    From(AddonId),
    To(AddonId),
    /// Whether the copies in the first place go.
    Delete(bool),
    Start,
    Stop,
    /// Go on after a hold or a stop, the clips that failed again too.
    Continue,
    /// Take a move that ended off the page.
    Close,
    /// Start the add-on of this place again, which the move waits for.
    StartAgain(AddonId),
    StartRecorder,
}

/// "Move clips" as the page holds it.
#[derive(Default)]
pub(crate) struct MoveCard {
    pub(crate) shown: Option<Moving>,
    /// The question before a move that deletes stands; whether it opened in this frame.
    pub(crate) asking: Option<bool>,
}

/// The places and the move between two of them.
#[derive(Default)]
pub(crate) struct Places {
    pub(crate) all: Vec<Place>,
    pub(crate) moving: MoveCard,
}

impl Places {
    pub(super) fn set_moving(&mut self, moving: Option<Moving>) {
        if !matches!(moving, Some(Moving::Plan(_))) {
            self.moving.asking = None;
        }
        self.moving.shown = moving;
    }
}

/// Switches add-on `id` on or off; saved at once, and only when it changes.
pub(super) fn set(settings: &mut SettingsPage, id: AddonId, enabled: bool, now: f64) {
    if settings.draft.addons.enabled(id.as_str()) != enabled {
        settings.draft.addons.set_enabled(id, enabled);
        settings.commit(Field::Addons, When::Now, now);
    }
}
