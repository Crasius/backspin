//! The add-ons' switches, which the app's Add-ons page draws, and the places off this PC that keep
//! copies of the clips, which Storage's "Where clips go" shows (`crate::ui::bind::places`).
//!
//! This crate knows no add-on: the shell hands over each [`Place`] as plain data with its state in
//! words ([`SettingsPage::set_places`]) and carries out what the user asked ([`PlaceAsked`]).

use bsp_model::addon::AddonId;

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

/// Switches add-on `id` on or off; saved at once, and only when it changes.
pub(super) fn set(settings: &mut SettingsPage, id: AddonId, enabled: bool, now: f64) {
    if settings.draft.addons.enabled(id.as_str()) != enabled {
        settings.draft.addons.set_enabled(id, enabled);
        settings.commit(Field::Addons, When::Now, now);
    }
}
