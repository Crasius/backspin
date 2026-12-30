//! The layers over a clip's picture: whether they show, where each one stands and how it looks,
//! whatever the add-ons draw in them. Of the input a layer may show, the movement and the keys
//! themselves are in the clip's companion file `<stem>.bspinput` (`bsp-input`); this is only what
//! the user chose.
//!
//! - **One overlay, its layers.** [`InputOverlay`] has one switch for what add-ons draw and what the user
//!   chose for each layer of theirs ([`LayerLook`]), by `<add-on>/<contribution>`: its own
//!   switch, place and style. A layer without an entry stands as its add-on says.
//! - **The user's own pictures and videos** are part of it ([`films`]), each with a switch of its own alone, and
//!   so is the order all of it lies in.
//! - **Place.** A layer's centre and a height as fractions of the picture in [`PLACE_UNIT`]ths
//!   ([`Place`]), so it holds at every window size and in an export. A square layer's height is its
//!   side. A layer of pieces has the height of one unit of its grid, so another set of pieces keeps
//!   their size; its width and height are the box around the pieces it shows. A size is told in
//!   percent of the add-on's ([`Place::percent_of`], [`height_at`]), from 50 to 250 %.
//! - **Style.** One of the add-on's looks by its id, or the user's own values ([`Style`]), whose
//!   meaning is the add-on's.
//! - **Pieces.** What a layer of pieces shows is a set of the add-on's or the pieces the user chose
//!   ([`LayerLook::pieces`], "Custom"), which win; each piece stands at its home unless the user
//!   gave it a place and size of its own ([`LayerLook::places`]).
//! - **Whose value.** A sidecar's `overlay` is the clip's own; a clip without one follows its
//!   game's, else the all-games one (`crate::settings::OverlaySettings::of_clip`).
//! - **The file has another shape** (`file`), the one it had when the app drew the mouse and the
//!   keyboard itself; it is read and written there and nowhere else is it known.
//! - **A file this build cannot read.** An `overlay` in a shape this build does not know loads as
//!   none (`read`): the clip still opens and shows the defaults. That holds for a newer
//!   version's shape and for the first version's (the presets Drift, Movement, Shooter,
//!   Pressed only and Outline, the look with a press effect), which was replaced; the user's
//!   picks are then what shows. The clip never fails to load over the look of a layer.
//!
//! - [`look`]: the look values and the presets of the file.
//! - [`keys`]: key positions, key sets and the caps.
//! - [`films`]: the user's own pictures and videos, which are no add-on's drawings but files.

pub mod file;
pub mod films;
pub mod keys;
mod layers;
pub mod look;

use std::collections::BTreeMap;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

pub use file::{File, KeysPart, KeysStyle, MousePart, MouseStyle};
pub use films::Films;
pub use keys::{Cap, CapCell, CapKey, CapPlace, CapPreset, KeyPos, KeySet, MouseCap};
pub use look::{
    Backdrop, CapLook, DepthShows, KeyFont, KeysBackdrop, KeysLook, KeysPreset, MouseLook,
    MousePreset, Rgb, Rgba, Sensitivity, SpeedShows, TrailMode,
};

/// The picture's width and its height in a place's units.
pub const PLACE_UNIT: u16 = 10_000;

/// Where a part sits on the picture (module doc, Place).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    /// The centre, from the picture's left edge, in [`PLACE_UNIT`]ths of its width.
    pub x: u16,
    /// The centre, from the picture's top edge, in [`PLACE_UNIT`]ths of its height.
    pub y: u16,
    /// One unit of the layer, in [`PLACE_UNIT`]ths of the picture's height: a square layer's side,
    /// one unit of the grid of a layer of pieces.
    pub height: u16,
}

impl Place {
    /// The place with its centre on the picture and its height within `heights`.
    #[must_use]
    pub fn normalized(self, heights: (u16, u16)) -> Self {
        Self {
            x: self.x.min(PLACE_UNIT),
            y: self.y.min(PLACE_UNIT),
            height: self.height.clamp(heights.0, heights.1),
        }
    }

    /// The height as a whole percent of `default`.
    pub fn percent_of(self, default: u16) -> u16 {
        let percent = (u32::from(self.height) * 100 + u32::from(default) / 2) / u32::from(default);
        u16::try_from(percent).unwrap_or(u16::MAX)
    }
}

/// The sizes the Size slider offers, in percent of a layer's own size.
pub const SIZE_PERCENT: (u16, u16) = (50, 250);

/// The height that is `percent` of `default`, within [`SIZE_PERCENT`].
pub fn height_at(default: u16, percent: u16) -> u16 {
    let percent = u32::from(percent.clamp(SIZE_PERCENT.0, SIZE_PERCENT.1));
    u16::try_from((u32::from(default) * percent + 50) / 100).unwrap_or(u16::MAX)
}

/// The layers over a clip, or a default for clips (module doc). What add-ons draw is off by default: it shows
/// when the user turns it on for a clip or as a game's default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "File", into = "File")]
pub struct InputOverlay {
    pub on: bool,
    /// What the user chose, by `<add-on>/<contribution>`.
    pub layers: BTreeMap<String, LayerLook>,
    /// What the user laid there themselves, whether [`Self::on`] or not.
    pub films: Films,
}

impl Default for InputOverlay {
    fn default() -> Self {
        File::default().into()
    }
}

impl InputOverlay {
    /// The overlay with every place and label of the layers its file knows in its bounds.
    #[must_use]
    pub fn normalized(self) -> Self {
        File::from(self).normalized().into()
    }
}

/// The values of a look, by name: a switch, a number or a text each.
pub type Values = BTreeMap<String, serde_json::Value>;

/// What the user chose for one layer (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LayerLook {
    #[serde(default = "is_on")]
    pub on: bool,
    pub place: Place,
    #[serde(default)]
    pub style: Style,
    /// The set of pieces it shows while the user chose none themselves; empty for the add-on's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub set: String,
    /// The pieces the user chose ("Custom"), with their labels where they changed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<Vec<Piece>>,
    /// The pieces the user gave a place and size of their own, shown or not; only those that
    /// differ from the piece's home.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<PiecePlace>,
}

const fn is_on() -> bool {
    true
}

impl LayerLook {
    /// A layer at `place` the user chose nothing else for.
    pub fn at(place: Place) -> Self {
        let (set, style) = (String::new(), Style::default());
        Self { on: true, place, style, set, pieces: None, places: Vec::new() }
    }
}

/// How a layer looks (module doc, Style).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// One of the add-on's looks, by its id; empty for its first.
    Preset(String),
    Custom(Values),
}

impl Default for Style {
    fn default() -> Self {
        Self::Preset(String::new())
    }
}

/// A piece the user shows, with their label; `None` reads its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Piece {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The user's own place and size of a piece: it wins over the piece's home, whether it shows or not.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PiecePlace {
    pub id: String,
    pub cell: CapCell,
}

/// A value this build reads, or anything else.
#[derive(Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Known(T),
    Other(IgnoredAny),
}

impl<T> Lenient<T> {
    fn known(self) -> Option<T> {
        match self {
            Self::Known(value) => Some(value),
            Self::Other(_) => None,
        }
    }
}

/// Reads a sidecar's `overlay`: the one this build knows, in its bounds; any other shape, and
/// `null`, is none (module doc, A file this build cannot read).
pub(crate) fn read<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<InputOverlay>, D::Error> {
    let read = Option::<Lenient<InputOverlay>>::deserialize(deserializer)?;
    Ok(read.and_then(Lenient::known).map(InputOverlay::normalized))
}

/// Reads a value of the settings' overlay section; a shape this build cannot read is the default.
pub(crate) fn read_or_default<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: Deserialize<'de> + Default,
    D: Deserializer<'de>,
{
    let read = Option::<Lenient<T>>::deserialize(deserializer)?;
    Ok(read.and_then(Lenient::known).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a first build's Left hand with the cells of its compact layout loads as Left
    /// hand's keys with no place of their own, so each stands at its home; the cells become no
    /// override, through a sidecar's reader and the settings' alike.
    #[test]
    fn a_first_builds_left_hand_with_cells_loads_with_no_own_place() {
        let overlay = r#"{"on":true,"keys":{"layout":"left_hand","caps":[
            {"key":{"key":29},"cell":{"x":0,"y":18,"w":5,"h":4}},
            {"key":{"key":42},"cell":{"x":0,"y":14,"w":5,"h":4}},
            {"key":{"key":30},"cell":{"x":5,"y":14,"w":4,"h":4}},
            {"key":{"key":17},"cell":{"x":9,"y":10,"w":4,"h":4},"label":"Up"}
        ]}}"#;
        let read = read(&mut serde_json::Deserializer::from_str(overlay)).unwrap().unwrap();
        let own = File::from(read.clone());
        assert_eq!(own.keys.preset, CapPreset::LeftHand);
        assert!(own.keys.places.is_empty(), "no cell became a place: {:?}", own.keys.places);
        let caps = own.keys.caps.as_ref().expect("the first build's own caps");
        assert_eq!(caps.len(), 4);
        assert_eq!(caps[3], Cap { key: CapKey::Key(KeyPos::W), label: Some("Up".to_owned()) });
        let settings: InputOverlay =
            read_or_default(&mut serde_json::Deserializer::from_str(overlay)).unwrap();
        assert_eq!(settings, read, "the settings read it the same");
        let saved = serde_json::to_string(&read).unwrap();
        assert!(!saved.contains("places") && !saved.contains("cell"), "{saved}");
    }
}
