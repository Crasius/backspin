//! The look values of the keyboard and their presets.
//!
//! - **Whole numbers.** Every value is an integer in a stated unit, so a look compares exactly and
//!   a hand-edited one clamps into a range ([`KeysLook::normalized`]) instead of failing.
//! - **Lengths** are tenths of a pixel on a cap of [`KeysLook::DESIGN_CAP_PX`] and scale with the
//!   cap.
//! - **Content colours.** The colours are the overlay's own and the same in the app's light and
//!   dark palette, like the clip's pixels: white `#f1f1f3`, the accent blue `#4f8cff`, the dark text
//!   `#121214`, the idle cap `#1a1a1a`. Each has its opacity beside it, of 255.
//! - **Presets.** A preset is a name with its values: Fill, Edge and Rail, one per way to show the
//!   press depth. It sets the look and not which keys there are ([`crate::board`]). A changed value
//!   makes a look the user's own.

use backspin::layer;
use backspin::prelude::*;

/// An opaque colour.
#[data]
#[derive(Copy, Eq)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// The overlay's white.
    pub const WHITE: Self = Self(0xf1, 0xf1, 0xf3);
    /// The accent blue.
    pub const BLUE: Self = Self(0x4f, 0x8c, 0xff);
    pub const AMBER: Self = Self(0xff, 0xb3, 0x47);
    /// The text on a pressed cap.
    pub const INK: Self = Self(0x12, 0x12, 0x14);
    /// An idle cap.
    pub const CAP: Self = Self(0x1a, 0x1a, 0x1a);
    pub const BLACK: Self = Self(0, 0, 0);

    /// The colour at `alpha` of 255.
    pub const fn with_alpha(self, alpha: u8) -> Rgba {
        Rgba(self.0, self.1, self.2, alpha)
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Self, String> {
        let [red, green, blue] = layer::from_hex(&text).ok_or("no colour")?;
        Ok(Self(red, green, blue))
    }
}

impl From<Rgb> for String {
    fn from(Rgb(red, green, blue): Rgb) -> Self {
        layer::hex([red, green, blue])
    }
}

/// A colour with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

/// How a cap shows how far its key is pressed. On a clip without live depth each one shows full or
/// empty.
#[data]
#[derive(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DepthShows {
    /// The pressed key colour fills the cap from its bottom edge up to the depth.
    #[default]
    Fill,
    /// The pressed outline lights from the cap's bottom edge up to the depth.
    Edge,
    /// A level bar under the letter fills from the left.
    Bar,
}

/// The face of the cap labels. Inter ships with the app; the other two are Windows' own. A look that
/// names a face this PC lacks draws in Inter.
#[data]
#[derive(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyFont {
    #[default]
    Inter,
    Bahnschrift,
    SegoeUi,
}

/// What lies behind the group of caps.
#[data]
#[derive(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeysBackdrop {
    #[default]
    None,
    /// A plate in [`KeysLook::plate`].
    Solid,
    /// The picture under that plate, smoothed, under the plate's colour.
    Blurred,
}

/// How a cap looks in one of its two states, idle and pressed. A colour at 0 does not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapLook {
    pub key: Rgba,
    pub outline: Rgba,
    /// The outline's width in tenths of a pixel; it is drawn inside the cap's box.
    pub outline_width: u8,
    /// The corner radius in tenths of a pixel.
    pub corners: u8,
    pub text: Rgba,
}

impl CapLook {
    /// The widest outline, in tenths of a pixel: 4 px.
    pub const MAX_OUTLINE_WIDTH: u8 = 40;
    /// The most corner radius, in tenths of a pixel: 22 px, half a cap.
    pub const MAX_CORNERS: u8 = 220;
}

/// The look of the keyboard (module doc). The default is the preset Fill.
///
/// No value moves or sizes a cap: a cap's box comes from its place alone.
#[data]
#[derive(Copy, Eq)]
#[serde(default)]
pub struct KeysLook {
    pub depth: DepthShows,
    /// A part-pressed key with live depth shows its percent in place of its letter.
    pub percent: bool,
    /// The gap between two caps.
    pub gap: u8,
    pub idle_key: Rgb,
    pub idle_key_alpha: u8,
    pub idle_outline: Rgb,
    pub idle_outline_alpha: u8,
    pub idle_outline_width: u8,
    pub idle_corners: u8,
    pub idle_text: Rgb,
    pub idle_text_alpha: u8,
    /// The pressed key colour is what the depth draws with; the pressed outline and corners
    /// show once the game got the key.
    pub pressed_key: Rgb,
    pub pressed_key_alpha: u8,
    pub pressed_outline: Rgb,
    pub pressed_outline_alpha: u8,
    pub pressed_outline_width: u8,
    pub pressed_corners: u8,
    pub pressed_text: Rgb,
    pub pressed_text_alpha: u8,
    /// The glow around a pressed key's outline; a radius of 0 is none.
    pub glow: Rgb,
    pub glow_alpha: u8,
    pub glow_radius: u8,
    pub font: KeyFont,
    /// Weight 700 in place of 500.
    pub bold: bool,
    pub backdrop: KeysBackdrop,
    pub plate: Rgb,
    pub plate_alpha: u8,
    /// How far the plate reaches beyond the caps.
    pub plate_padding: u8,
    pub plate_corners: u8,
}

impl KeysLook {
    /// The cap, in pixels on a 1080p picture, the look's lengths are meant on.
    pub const DESIGN_CAP_PX: u16 = 44;
    /// The most gap, in tenths of a pixel: 16 px.
    pub const MAX_GAP: u8 = 160;
    /// The glow's most radius, in tenths of a pixel: 24 px.
    pub const MAX_GLOW_RADIUS: u8 = 240;
    /// The plate's most padding, in tenths of a pixel: 24 px.
    pub const MAX_PLATE_PADDING: u8 = 240;

    pub const fn idle(&self) -> CapLook {
        CapLook {
            key: self.idle_key.with_alpha(self.idle_key_alpha),
            outline: self.idle_outline.with_alpha(self.idle_outline_alpha),
            outline_width: self.idle_outline_width,
            corners: self.idle_corners,
            text: self.idle_text.with_alpha(self.idle_text_alpha),
        }
    }

    pub const fn pressed(&self) -> CapLook {
        CapLook {
            key: self.pressed_key.with_alpha(self.pressed_key_alpha),
            outline: self.pressed_outline.with_alpha(self.pressed_outline_alpha),
            outline_width: self.pressed_outline_width,
            corners: self.pressed_corners,
            text: self.pressed_text.with_alpha(self.pressed_text_alpha),
        }
    }

    /// The look with every value clamped into its range.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.gap = self.gap.min(Self::MAX_GAP);
        for width in [&mut self.idle_outline_width, &mut self.pressed_outline_width] {
            *width = (*width).min(CapLook::MAX_OUTLINE_WIDTH);
        }
        for corners in [&mut self.idle_corners, &mut self.pressed_corners, &mut self.plate_corners]
        {
            *corners = (*corners).min(CapLook::MAX_CORNERS);
        }
        self.glow_radius = self.glow_radius.min(Self::MAX_GLOW_RADIUS);
        self.plate_padding = self.plate_padding.min(Self::MAX_PLATE_PADDING);
        self
    }
}

impl Default for KeysLook {
    fn default() -> Self {
        KeysPreset::Fill.look()
    }
}

/// The keys presets, one per way to show the depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeysPreset {
    /// A dark cap that fills white from its bottom edge to the exact depth, with a white outline
    /// once the game got the key.
    Fill,
    /// Only the outline answers; the cap turns white as the key bottoms out.
    Edge,
    /// No caps: letters on one plate, each with a level bar under it.
    Rail,
}

impl KeysPreset {
    pub const ALL: [Self; 3] = [Self::Fill, Self::Edge, Self::Rail];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Edge => "edge",
            Self::Rail => "rail",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => t!("overlay.depth.fill"),
            Self::Edge => t!("overlay.depth.edge"),
            Self::Rail => t!("overlay.depth.rail"),
        }
    }

    /// The preset's look values.
    pub const fn look(self) -> KeysLook {
        let fill = KeysLook {
            depth: DepthShows::Fill,
            percent: false,
            gap: 40,
            idle_key: Rgb::CAP,
            idle_key_alpha: 209,
            idle_outline: Rgb::WHITE,
            idle_outline_alpha: 46,
            idle_outline_width: 10,
            idle_corners: 80,
            idle_text: Rgb::WHITE,
            idle_text_alpha: 184,
            pressed_key: Rgb::WHITE,
            pressed_key_alpha: 255,
            pressed_outline: Rgb::WHITE,
            pressed_outline_alpha: 255,
            pressed_outline_width: 20,
            pressed_corners: 80,
            pressed_text: Rgb::INK,
            pressed_text_alpha: 255,
            glow: Rgb::BLUE,
            glow_alpha: 230,
            glow_radius: 0,
            font: KeyFont::Inter,
            bold: false,
            backdrop: KeysBackdrop::None,
            plate: Rgb::BLACK,
            plate_alpha: 140,
            plate_padding: 80,
            plate_corners: 100,
        };
        match self {
            Self::Fill => fill,
            Self::Edge => KeysLook {
                depth: DepthShows::Edge,
                idle_key: Rgb::BLACK,
                idle_key_alpha: 115,
                pressed_outline_width: 25,
                ..fill
            },
            Self::Rail => KeysLook {
                depth: DepthShows::Bar,
                gap: 20,
                idle_key: Rgb::BLACK,
                idle_key_alpha: 0,
                idle_outline: Rgb::BLACK,
                idle_outline_alpha: 0,
                idle_outline_width: 0,
                idle_text_alpha: 140,
                pressed_outline: Rgb::BLACK,
                pressed_outline_alpha: 0,
                pressed_outline_width: 0,
                pressed_text: Rgb::WHITE,
                backdrop: KeysBackdrop::Solid,
                ..fill
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_edited_look_clamps_into_its_ranges() {
        let keys = KeysLook {
            gap: 255,
            idle_outline_width: 255,
            idle_corners: 255,
            glow_radius: 255,
            plate_padding: 255,
            plate_corners: 255,
            ..KeysLook::default()
        }
        .normalized();
        assert_eq!((keys.gap, keys.glow_radius, keys.plate_padding), (160, 240, 240));
        assert_eq!(
            (keys.idle_outline_width, keys.idle_corners, keys.plate_corners),
            (40, 220, 220)
        );
        for preset in KeysPreset::ALL {
            assert_eq!(preset.look().normalized(), preset.look(), "{preset:?} is in range");
        }
    }

    #[test]
    fn a_look_file_with_some_values_keeps_the_default_of_the_rest() {
        let values: layer::Values = [
            ("depth".to_owned(), layer::Value::Text("edge".to_owned())),
            ("percent".to_owned(), layer::Value::Switch(true)),
        ]
        .into();
        let some: KeysLook = layer::Look { values, ..layer::Look::default() }.values_as().unwrap();
        assert_eq!(
            some,
            KeysLook { depth: DepthShows::Edge, percent: true, ..KeysLook::default() }
        );
        // What the editor keeps of a preset is the preset.
        for (preset, look) in KeysPreset::ALL.iter().zip(crate::inspector::layer().looks) {
            assert_eq!(look.values_as::<KeysLook>().unwrap(), preset.look());
        }
    }
}
