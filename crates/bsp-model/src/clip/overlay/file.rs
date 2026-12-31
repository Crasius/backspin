//! An overlay as the files of a clip and of the settings hold it: the mouse pad and the keyboard by
//! name, as they were when they were the app's own.
//!
//! - **One shape for every version.** An earlier version of the app reads what this one writes, and
//!   the other way round; the layers of other add-ons and the user's own pictures lie beside the two
//!   ([`File::layers`], [`File::films`]), where an earlier version passes over them.
//! - **Style.** A preset's name or the user's own values ([`MouseStyle`], [`KeysStyle`]): a clip
//!   on a preset follows that preset when a later version tunes it.
//! - **Keys.** The keyboard part names a preset of shown keys ([`CapPreset`]) or holds the caps
//!   the user chose ([`KeysPart::caps`], "Custom"), which win; each cap stands at its key's
//!   home on the board unless the user gave it a place and size of its own
//!   ([`KeysPart::places`]; `keys`, Places). A style never changes which caps show, and a
//!   preset never moves a cap. A file of the first builds loads: its `layout` is read as the
//!   preset (Compact as Movement) and its own caps keep their keys and labels, their cells are
//!   dropped; a file without `places` has every cap at home.
//! - `layers`: the way from here to the overlay the app works with and back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::films::{self, Films};
use super::{
    Cap, CapCell, CapKey, CapPlace, CapPreset, KeysLook, KeysPreset, LayerLook, MouseLook,
    MousePreset, Place, height_at,
};

/// The mouse pad's style (module doc, Style).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseStyle {
    Preset(MousePreset),
    Custom(MouseLook),
}

impl MouseStyle {
    /// The values the pad is drawn with, in their ranges.
    pub fn look(&self) -> MouseLook {
        match self {
            Self::Preset(preset) => preset.look(),
            Self::Custom(look) => look.normalized(),
        }
    }
}

impl Default for MouseStyle {
    fn default() -> Self {
        Self::Preset(MousePreset::default())
    }
}

/// The keyboard's style (module doc, Style).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeysStyle {
    Preset(KeysPreset),
    Custom(KeysLook),
}

impl KeysStyle {
    /// The values the caps are drawn with, in their ranges.
    pub fn look(&self) -> KeysLook {
        match self {
            Self::Preset(preset) => preset.look(),
            Self::Custom(look) => look.normalized(),
        }
    }
}

impl Default for KeysStyle {
    fn default() -> Self {
        Self::Preset(KeysPreset::default())
    }
}

/// The mouse pad of an overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct MousePart {
    pub on: bool,
    pub place: Place,
    pub style: MouseStyle,
}

impl MousePart {
    /// The pad's side at 100 %: 238 px on a 1080p picture.
    pub const DEFAULT_HEIGHT: u16 = 2204;
    /// The pad's sides, 50 to 250 % of the default.
    pub const HEIGHTS: (u16, u16) = (1102, 5510);

    /// The pad's size in percent of the default.
    pub fn size_percent(&self) -> u16 {
        self.place.percent_of(Self::DEFAULT_HEIGHT)
    }

    /// Makes the pad `percent` of the default size.
    pub fn set_size_percent(&mut self, percent: u16) {
        self.place.height = height_at(Self::DEFAULT_HEIGHT, percent);
    }
}

impl Default for MousePart {
    /// On, in the lower right corner, 238 px on a 1080p picture, as Plate.
    fn default() -> Self {
        Self {
            on: true,
            place: Place { x: 9000, y: 8100, height: Self::DEFAULT_HEIGHT },
            style: MouseStyle::default(),
        }
    }
}

/// The keyboard of an overlay.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysPart {
    pub on: bool,
    pub place: Place,
    pub style: KeysStyle,
    /// The preset whose keys the part shows while the user has no caps of their own; a file of
    /// the first builds calls it `layout`.
    #[serde(alias = "layout")]
    pub preset: CapPreset,
    /// The caps the user chose ("Custom"), with their labels where they changed them; `None`
    /// shows the caps of [`KeysPart::preset`] ([`KeysPart::shown`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caps: Option<Vec<Cap>>,
    /// The caps the user gave a place and size of their own, shown or not; only those that
    /// differ from their key's home.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<CapPlace>,
}

impl KeysPart {
    /// The most caps a keyboard part shows (ours): a full board has 104 keys.
    pub const MAX_CAPS: usize = 128;
    /// One key unit at 100 %: a 44 px cap on a 1080p picture.
    pub const DEFAULT_HEIGHT: u16 = 407;
    /// The key units, 50 to 250 % of the default.
    pub const HEIGHTS: (u16, u16) = (204, 1018);

    /// The caps the part shows: the user's, else the preset's.
    pub fn shown(&self) -> Vec<Cap> {
        self.caps.clone().unwrap_or_else(|| self.preset.caps())
    }

    /// The user's own cell of `key`, when it has one.
    pub fn place_of(&self, key: CapKey) -> Option<CapCell> {
        self.places.iter().find(|place| place.key == key).map(|place| place.cell)
    }

    /// The caps' size in percent of the default.
    pub fn size_percent(&self) -> u16 {
        self.place.percent_of(Self::DEFAULT_HEIGHT)
    }

    /// Makes the caps `percent` of the default size.
    pub fn set_size_percent(&mut self, percent: u16) {
        self.place.height = height_at(Self::DEFAULT_HEIGHT, percent);
    }

    /// The part with its place and its caps in their bounds: each key once, labels cut to
    /// [`Cap::MAX_LABEL_CHARS`], at most [`KeysPart::MAX_CAPS`] caps and places, every cell in
    /// its room.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.place = self.place.normalized(Self::HEIGHTS);
        let mut seen = Vec::with_capacity(self.places.len());
        self.places.retain(|place| {
            let fresh = !seen.contains(&place.key);
            seen.push(place.key);
            fresh
        });
        self.places.truncate(Self::MAX_CAPS);
        for place in &mut self.places {
            place.cell = place.cell.normalized();
        }
        if let Some(caps) = &mut self.caps {
            let mut seen = Vec::with_capacity(caps.len());
            caps.retain(|cap| {
                let fresh = !seen.contains(&cap.key);
                seen.push(cap.key);
                fresh
            });
            caps.truncate(Self::MAX_CAPS);
            for cap in caps.iter_mut() {
                cap.label = cap.label.take().and_then(|label| {
                    let cut: String = label.trim().chars().take(Cap::MAX_LABEL_CHARS).collect();
                    let label = cut.trim_end();
                    (!label.is_empty()).then(|| label.to_owned())
                });
            }
        }
        self
    }
}

impl Default for KeysPart {
    /// On, in the lower left corner, with 44 px caps on a 1080p picture, as Fill with the keys
    /// of Left hand.
    fn default() -> Self {
        Self {
            on: true,
            place: Place { x: 1700, y: 8400, height: Self::DEFAULT_HEIGHT },
            style: KeysStyle::default(),
            preset: CapPreset::default(),
            caps: None,
            places: Vec::new(),
        }
    }
}

/// An overlay as its file holds it (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub on: bool,
    pub mouse: MousePart,
    pub keys: KeysPart,
    /// The layers of other add-ons, by `<add-on>/<contribution>`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, LayerLook>,
    /// The user's own pictures and videos. A shape this build does not know costs these alone.
    #[serde(skip_serializing_if = "Films::is_empty", deserialize_with = "films::read")]
    pub films: Films,
}

impl File {
    /// The overlay with every place and label in its bounds; looks clamp where they are read
    /// ([`MouseStyle::look`], [`KeysStyle::look`]).
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.mouse.place = self.mouse.place.normalized(MousePart::HEIGHTS);
        self.keys = self.keys.normalized();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::{KeyPos, MouseCap, PLACE_UNIT, SIZE_PERCENT};
    use super::*;

    #[test]
    fn an_overlay_writes_presets_by_name() {
        let json = serde_json::to_string(&File::default()).unwrap();
        assert!(json.contains(r#""style":{"preset":"plate"}"#), "{json}");
        assert!(json.contains(r#""style":{"preset":"fill"},"preset":"left_hand""#), "{json}");
        assert!(!json.contains("caps"));
    }

    #[test]
    fn a_keyboard_part_shows_its_own_caps_else_its_presets_whatever_its_style() {
        let mut part = KeysPart::default();
        assert_eq!(part.shown().len(), 26, "Left hand");
        part.style = KeysStyle::Preset(KeysPreset::Rail);
        assert_eq!(part.shown().len(), 26, "a look's preset sets the look and not the keys");
        part.preset = CapPreset::Movement;
        part.style = KeysStyle::Custom(KeysLook::default());
        assert_eq!(part.shown(), CapPreset::Movement.caps());
        part.caps = Some(vec![Cap::of(CapKey::Key(KeyPos::SPACE))]);
        assert_eq!(part.shown(), [Cap::of(CapKey::Key(KeyPos::SPACE))], "the user's caps win");
    }

    #[test]
    fn a_hand_edited_overlay_clamps_places_and_labels_and_keeps_each_key_once() {
        let w = CapKey::Key(KeyPos::W);
        let wild = File {
            on: true,
            mouse: MousePart {
                place: Place { x: 60_000, y: 5, height: 1 },
                ..MousePart::default()
            },
            keys: KeysPart {
                caps: Some(vec![
                    Cap { key: w, label: Some("  a label far too long  ".to_owned()) },
                    Cap { key: w, label: Some("   ".to_owned()) },
                ]),
                ..KeysPart::default()
            },
            ..File::default()
        };
        let clean = wild.normalized();
        assert_eq!(clean.mouse.place, Place { x: PLACE_UNIT, y: 5, height: 1102 });
        let caps = clean.keys.caps.unwrap();
        assert_eq!(caps.len(), 1, "the second W goes");
        assert_eq!(caps[0].label.as_deref(), Some("a label far"));
    }

    /// The user's own places: written only when there are some, kept through
    /// another preset and hidden caps, each key once and every cell in its room.
    #[test]
    fn own_places_are_written_only_when_there_are_some_and_outlive_a_preset() {
        let space = CapKey::Key(KeyPos::SPACE);
        let wide = CapCell { x: 15, y: 20, w: 48, h: 4 };
        let mut part = KeysPart::default();
        assert!(!serde_json::to_string(&part).unwrap().contains("places"));
        part.places = vec![
            CapPlace { key: space, cell: wide },
            CapPlace { key: space, cell: CapCell { x: 0, y: 0, w: 4, h: 4 } },
            CapPlace { key: CapKey::Key(KeyPos::Q), cell: CapCell { x: 900, y: 8, w: 4, h: 4 } },
        ];
        let part = part.normalized();
        assert_eq!(part.places.len(), 2, "the second Space goes");
        assert_eq!(part.place_of(space), Some(wide));
        assert_eq!(part.place_of(CapKey::Key(KeyPos::Q)).map(|cell| cell.x), Some(92));
        let json = serde_json::to_string(&part).unwrap();
        assert!(json.contains(r#""places":[{"key":{"key":57},"cell":[15,20,48,4]}"#), "{json}");
        assert_eq!(serde_json::from_str::<KeysPart>(&json).unwrap(), part);
        // Another preset and hidden caps change what shows, never a place.
        let other = KeysPart {
            preset: CapPreset::Minimal,
            caps: Some(vec![Cap::of(CapKey::Key(KeyPos::W))]),
            ..part.clone()
        };
        assert_eq!(other.normalized().places, part.places);
    }

    /// The regression for files of the first builds: a named layout loads as its
    /// preset, the own caps with their cells load as Custom with their keys and labels.
    #[test]
    fn an_overlay_of_the_first_builds_loads_its_layout_as_a_preset_and_its_caps_as_custom() {
        let keys = |json: &str| serde_json::from_str::<KeysPart>(json).unwrap();
        assert_eq!(keys(r#"{"layout":"left_hand"}"#).preset, CapPreset::LeftHand);
        assert_eq!(keys(r#"{"layout":"movement"}"#).preset, CapPreset::Movement);
        assert_eq!(keys(r#"{"layout":"compact"}"#).preset, CapPreset::Movement);
        let own = keys(
            r#"{"layout":"compact","caps":[
                {"key":{"key":17},"cell":{"x":10,"y":0,"w":4,"h":4}},
                {"key":{"mouse":"left"},"cell":{"x":0,"y":20,"w":5,"h":4},"label":"Fire"}
            ]}"#,
        );
        let wanted = vec![
            Cap::of(CapKey::Key(KeyPos::W)),
            Cap { key: CapKey::Mouse(MouseCap::Left), label: Some("Fire".to_owned()) },
        ];
        assert_eq!(own.caps, Some(wanted), "Custom, the cells dropped");
    }

    /// The Size slider's number: a percent of a 238 px pad and of a 44 px cap at 1080p, from 50
    /// to 250 %.
    #[test]
    fn a_parts_size_is_a_percent_of_its_default() {
        let mut overlay = File::default();
        assert_eq!((overlay.mouse.size_percent(), overlay.keys.size_percent()), (100, 100));
        overlay.mouse.set_size_percent(250);
        overlay.keys.set_size_percent(60);
        assert_eq!((overlay.mouse.place.height, overlay.keys.place.height), (5510, 244));
        assert_eq!((overlay.mouse.size_percent(), overlay.keys.size_percent()), (250, 60));
        overlay.keys.set_size_percent(9);
        assert_eq!(overlay.keys.size_percent(), 50, "the slider's least");
        let range =
            |default| (height_at(default, SIZE_PERCENT.0), height_at(default, SIZE_PERCENT.1));
        assert_eq!(MousePart::HEIGHTS, range(MousePart::DEFAULT_HEIGHT));
        assert_eq!(KeysPart::HEIGHTS, range(KeysPart::DEFAULT_HEIGHT));
    }
}
