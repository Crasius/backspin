//! The input overlay of a clip: whether the mouse pad and the keyboard show over the
//! picture, where each one sits and how it looks. The movement and the keys themselves are in the
//! clip's companion file `<stem>.bspinput` (`bsp-input`); this is only what the user chose.
//!
//! - **One overlay, two parts.** [`InputOverlay`] has one switch for the clip and two parts,
//!   [`MousePart`] and [`KeysPart`], each with its own switch, place and style.
//! - **Place.** A part's centre and a height as fractions of the picture in [`PLACE_UNIT`]ths
//!   ([`Place`]), so it holds at every window size and in an export. The pad is square and the
//!   height is its side. The keyboard's height is one key unit, so another set of keys keeps
//!   the caps' size; its width and height are the box around the caps it shows. The popover's Size slider sets the same
//!   number as a percent of the default ([`MousePart::size_percent`], [`KeysPart::size_percent`]:
//!   a 238 px pad and a 44 px cap on a 1080p picture), from 50 to 250 %.
//! - **Style.** A preset's name or the user's own values ([`MouseStyle`], [`KeysStyle`]): a clip
//!   on a preset follows that preset when a later version tunes it.
//! - **Keys.** The keyboard part names a preset of shown keys ([`CapPreset`]) or holds the caps
//!   the user chose ([`KeysPart::caps`], "Custom"), which win; each cap stands at its key's
//!   home on the board unless the user gave it a place and size of its own
//!   ([`KeysPart::places`]; `keys`, Places). A style never changes which caps show, and a
//!   preset never moves a cap. A file of the first builds loads: its `layout` is read as the
//!   preset (Compact as Movement) and its own caps keep their keys and labels, their cells are
//!   dropped; a file without `places` has every cap at home.
//! - **Whose value.** A sidecar's `overlay` is the clip's own; a clip without one follows its
//!   game's, else the all-games one (`crate::settings::OverlaySettings::of_clip`).
//! - **A file this build cannot read.** An `overlay` in a shape this build does not know loads as
//!   none (`read`): the clip still opens and shows the defaults. That holds for a newer
//!   version's shape and for the first version's (the presets Drift, Movement, Shooter,
//!   Pressed only and Outline, the look with a press effect), which was replaced; the user's
//!   picks are then what shows. The clip never fails to load over the look of a layer.
//!
//! - [`look`]: the look values and the presets.
//! - [`keys`]: key positions, key sets and the caps.

pub mod keys;
pub mod look;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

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
    /// The pad's side, or one key unit of the keyboard, in [`PLACE_UNIT`]ths of the picture's
    /// height.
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
    fn percent_of(self, default: u16) -> u16 {
        let percent = (u32::from(self.height) * 100 + u32::from(default) / 2) / u32::from(default);
        u16::try_from(percent).unwrap_or(u16::MAX)
    }
}

/// The sizes the Size slider offers, in percent of a part's default size.
pub const SIZE_PERCENT: (u16, u16) = (50, 250);

/// The height that is `percent` of `default`, within [`SIZE_PERCENT`].
fn height_at(default: u16, percent: u16) -> u16 {
    let percent = u32::from(percent.clamp(SIZE_PERCENT.0, SIZE_PERCENT.1));
    u16::try_from((u32::from(default) * percent + 50) / 100).unwrap_or(u16::MAX)
}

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

/// A clip's input overlay, or a default for clips (module doc). Off by default: the layer shows
/// when the user turns it on for a clip or as a game's default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct InputOverlay {
    pub on: bool,
    pub mouse: MousePart,
    pub keys: KeysPart,
}

impl InputOverlay {
    /// The overlay with every place and label in its bounds; looks clamp where they are read
    /// ([`MouseStyle::look`], [`KeysStyle::look`]).
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.mouse.place = self.mouse.place.normalized(MousePart::HEIGHTS);
        self.keys = self.keys.normalized();
        self
    }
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

    #[test]
    fn an_overlay_round_trips_and_writes_presets_by_name() {
        let default = InputOverlay::default();
        assert!(!default.on && default.mouse.on && default.keys.on);
        let json = serde_json::to_string(&default).unwrap();
        assert!(json.contains(r#""style":{"preset":"plate"}"#), "{json}");
        assert!(json.contains(r#""style":{"preset":"fill"},"preset":"left_hand""#), "{json}");
        assert!(!json.contains("caps"));
        assert_eq!(serde_json::from_str::<InputOverlay>(&json).unwrap(), default);

        let mut own = default;
        own.on = true;
        own.mouse.style =
            MouseStyle::Custom(MouseLook { mode: TrailMode::Spring, ..MouseLook::default() });
        own.keys.caps = Some(vec![
            Cap::of(CapKey::Key(KeyPos::W)),
            Cap { key: CapKey::Mouse(MouseCap::Left), label: Some("Fire".to_owned()) },
        ]);
        let json = serde_json::to_string(&own).unwrap();
        assert_eq!(serde_json::from_str::<InputOverlay>(&json).unwrap(), own);
        assert_eq!(serde_json::from_str::<InputOverlay>("{}").unwrap(), InputOverlay::default());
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

    /// The Size slider's number: a percent of a 238 px pad and of a 44 px cap at 1080p, from 50
    /// to 250 %. The keyboard's height is one key unit, so another preset keeps the caps' size.
    #[test]
    fn a_parts_size_is_a_percent_of_its_default_and_a_preset_keeps_the_caps_size() {
        let mut overlay = InputOverlay::default();
        assert_eq!((overlay.mouse.size_percent(), overlay.keys.size_percent()), (100, 100));
        assert_eq!((overlay.mouse.place.height, overlay.keys.place.height), (2204, 407));
        overlay.mouse.set_size_percent(250);
        overlay.keys.set_size_percent(60);
        assert_eq!((overlay.mouse.place.height, overlay.keys.place.height), (5510, 244));
        assert_eq!((overlay.mouse.size_percent(), overlay.keys.size_percent()), (250, 60));
        overlay.keys.set_size_percent(9);
        assert_eq!(overlay.keys.size_percent(), 50, "the slider's least");
        let height = overlay.keys.place.height;
        overlay.keys.preset = CapPreset::Minimal;
        assert_eq!(overlay.clone().normalized().keys.place.height, height);
        let range =
            |default| (height_at(default, SIZE_PERCENT.0), height_at(default, SIZE_PERCENT.1));
        assert_eq!(MousePart::HEIGHTS, range(MousePart::DEFAULT_HEIGHT));
        assert_eq!(KeysPart::HEIGHTS, range(KeysPart::DEFAULT_HEIGHT));
    }

    #[test]
    fn a_hand_edited_overlay_clamps_places_and_labels_and_keeps_each_key_once() {
        let w = CapKey::Key(KeyPos::W);
        let wild = InputOverlay {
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

    /// Files of the shipped build (a preset, own caps, no places) and of the first
    /// builds (a layout, caps with cells) load with every cap at its home.
    #[test]
    fn files_without_places_load_with_every_cap_at_home() {
        let keys = |json: &str| serde_json::from_str::<KeysPart>(json).unwrap();
        let shipped = keys(r#"{"on":true,"preset":"shooter","caps":[{"key":{"key":17}}]}"#);
        assert_eq!((shipped.preset, shipped.places.len()), (CapPreset::Shooter, 0));
        let first = keys(
            r#"{"layout":"compact","caps":[{"key":{"key":17},"cell":{"x":9,"y":0,"w":6,"h":4}}]}"#,
        );
        assert!(first.places.is_empty(), "a first build's cell is no place of the user's");
    }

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
        assert_eq!(read.keys.preset, CapPreset::LeftHand);
        assert!(read.keys.places.is_empty(), "no cell became a place: {:?}", read.keys.places);
        let caps = read.keys.caps.as_ref().expect("the first build's own caps");
        assert_eq!(caps.len(), 4);
        assert_eq!(caps[3], Cap { key: CapKey::Key(KeyPos::W), label: Some("Up".to_owned()) });
        let settings: InputOverlay =
            read_or_default(&mut serde_json::Deserializer::from_str(overlay)).unwrap();
        assert_eq!(settings, read, "the settings read it the same");
        let saved = serde_json::to_string(&read).unwrap();
        assert!(!saved.contains("places") && !saved.contains("cell"), "{saved}");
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
        // Through a sidecar's reader and the settings' too: nothing falls back to the default.
        let overlay = r#"{"on":true,"keys":{"layout":"movement","caps":[{"key":{"key":57}}]}}"#;
        let read = read(&mut serde_json::Deserializer::from_str(overlay)).unwrap().unwrap();
        assert!(read.on && read.keys.caps.is_some());
        let kept: InputOverlay =
            read_or_default(&mut serde_json::Deserializer::from_str(overlay)).unwrap();
        assert_eq!(kept, read);
    }
}
