//! The look values of the two overlay parts and their presets.
//!
//! - **Whole numbers.** Every value is an integer in a stated unit (tenths of a pixel, percent,
//!   milliseconds), so a look compares exactly, a sidecar stays `Eq` and a hand-edited file
//!   clamps into a range ([`MouseLook::normalized`], [`KeysLook::normalized`]) instead of failing.
//! - **Padding.** [`MouseLook::inset`] is the margin, in percent of the pad's side, the trail
//!   keeps from the pad's edge; the plate still fills the whole pad.
//! - **Lengths.** The pad's are tenths of a pixel on a 1080p picture; the keyboard's are tenths
//!   of a pixel on a cap of [`KeysLook::DESIGN_CAP_PX`] and scale with the cap.
//! - **Content colours.** The colours are the overlay's own and the same in the app's light and
//!   dark palette, like the clip's pixels: white `#f1f1f3`, the accent blue `#4f8cff`, the warm
//!   end of the speed ramp `#ffb347`, the dark text `#121214`, the idle cap `#1a1a1a`.
//! - **Presets.** A preset is a name with its values ([`MousePreset::look`],
//!   [`KeysPreset::look`]): Plate, Ink and Heat for the pad; Fill, Edge and Rail for the keys,
//!   one per way to show the press depth. A keys preset sets the look and not the layout
//!   (`KeyLayout` in the module `keys`). A changed value makes a look the user's own
//!   (`MouseStyle::Custom` in the parent module).
//! - **Older files.** A [`KeysLook`] refuses a field it does not know, so the look values of the
//!   first version (one colour per state, a press effect) are no look of this one, and a
//!   preset that went (Drift; Movement, Shooter, Pressed only, Outline) is no preset. The part
//!   that held one takes the default style (the parent module's `read_or_default`).
//! - **What `bsp-input` adds.** The values only say what the user chose. How a trail fades, how a
//!   press shows over time and the fixed parts of the drawing (the dark edge under the line, the
//!   click ring's 300 ms) are `bsp_input`'s (`look`, `trail`, `mesh`).

use serde::{Deserialize, Serialize};

/// An opaque colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// The overlay's white.
    pub const WHITE: Self = Self(0xf1, 0xf1, 0xf3);
    /// The accent blue.
    pub const BLUE: Self = Self(0x4f, 0x8c, 0xff);
    /// The warm end of the speed ramp.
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

/// A colour with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

/// How the pad shows movement that leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailMode {
    /// The line leaves at one edge and comes back in at the opposite one.
    #[default]
    Wrap,
    /// The cursor stays in the centre and the path moves under it.
    Pan,
    /// The position is pulled back to the centre, so a flick shows as an excursion.
    Spring,
}

impl TrailMode {
    pub const ALL: [Self; 3] = [Self::Wrap, Self::Pan, Self::Spring];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Wrap => "Wrap",
            Self::Pan => "Pan",
            Self::Spring => "Spring",
        }
    }
}

/// How many mouse counts cross the pad once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    /// One value per clip, from its movement (`bsp_input::look::auto_counts`).
    #[default]
    Auto,
    /// The user's value.
    CountsPerPad(u32),
}

/// What the line shows of the mouse's speed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedShows {
    #[default]
    Off,
    /// Fast is thin, like ink.
    Width,
    /// A ramp from the line's colour to [`MouseLook::fast`].
    Colour,
}

impl SpeedShows {
    pub const ALL: [Self; 3] = [Self::Off, Self::Width, Self::Colour];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Width => "Width",
            Self::Colour => "Colour",
        }
    }
}

/// What lies behind the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    None,
    /// A rounded square in [`MouseLook::plate`].
    #[default]
    Plate,
    /// That plate with a dot grid on it, which moves with the path in pan mode.
    Grid,
}

impl Backdrop {
    pub const ALL: [Self; 3] = [Self::None, Self::Plate, Self::Grid];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Plate => "Plate",
            Self::Grid => "Grid",
        }
    }
}

/// The look of the mouse pad (module doc). The default is the preset Plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseLook {
    pub mode: TrailMode,
    /// How long a point of the trail stays, in milliseconds.
    pub trail_ms: u16,
    pub sensitivity: Sensitivity,
    /// The time constant of [`TrailMode::Spring`] in milliseconds.
    pub spring_ms: u16,
    /// The margin the trail keeps from each edge of the pad, in percent of the pad's side: the
    /// line wraps at it, Pan clips at it and Spring stays inside it. The sensitivity's counts
    /// cross the square inside it.
    pub inset: u8,
    /// The line's width in tenths of a pixel on a 1080p picture; it scales with the picture.
    pub width: u8,
    /// How much thinner the line is at its tail, in percent: 100 ends in a hair.
    pub taper: u8,
    pub speed: SpeedShows,
    /// The held left button turns the line to [`MouseLook::highlight`], and a press leaves a ring.
    pub clicks: bool,
    /// The dot at the cursor.
    pub head: bool,
    pub backdrop: Backdrop,
    /// The plate's colour with its opacity ([`Backdrop::Plate`], [`Backdrop::Grid`]).
    pub plate: Rgba,
    /// The plate's corner radius in tenths of a pixel on a 1080p picture.
    pub plate_corners: u16,
    pub colour: Rgb,
    pub highlight: Rgb,
    /// The line's colour at full speed ([`SpeedShows::Colour`]).
    pub fast: Rgb,
    /// The whole part's opacity in percent.
    pub opacity: u8,
}

impl MouseLook {
    /// The trail lengths the user can set, in milliseconds.
    pub const TRAIL_MS: (u16, u16) = (100, 5000);
    /// The spring's time constants, in milliseconds.
    pub const SPRING_MS: (u16, u16) = (100, 1000);
    /// The insets, in percent of the pad's side (ours): at the most a quarter on each side
    /// leaves half the pad to the line.
    pub const INSET: (u8, u8) = (0, 25);
    /// The line widths, in tenths of a pixel at 1080p: 1 to 6 px.
    pub const WIDTH: (u8, u8) = (10, 60);
    /// The counts that cross the pad once, for the user's own sensitivity.
    pub const COUNTS_PER_PAD: (u32, u32) = (50, 200_000);
    /// The opacities, in percent.
    pub const OPACITY: (u8, u8) = (10, 100);
    /// The plate's most corner radius, in tenths of a pixel at 1080p (ours): 40 px.
    pub const MAX_PLATE_CORNERS: u16 = 400;

    /// The look with every value clamped into its range.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.trail_ms = self.trail_ms.clamp(Self::TRAIL_MS.0, Self::TRAIL_MS.1);
        self.spring_ms = self.spring_ms.clamp(Self::SPRING_MS.0, Self::SPRING_MS.1);
        self.inset = self.inset.clamp(Self::INSET.0, Self::INSET.1);
        self.width = self.width.clamp(Self::WIDTH.0, Self::WIDTH.1);
        self.taper = self.taper.min(100);
        self.opacity = self.opacity.clamp(Self::OPACITY.0, Self::OPACITY.1);
        self.plate_corners = self.plate_corners.min(Self::MAX_PLATE_CORNERS);
        if let Sensitivity::CountsPerPad(counts) = self.sensitivity {
            let (least, most) = Self::COUNTS_PER_PAD;
            self.sensitivity = Sensitivity::CountsPerPad(counts.clamp(least, most));
        }
        self
    }
}

impl Default for MouseLook {
    fn default() -> Self {
        MousePreset::Plate.look()
    }
}

/// The mouse presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MousePreset {
    /// The user's pick: the white line on a dark plate, blue and one step wider while
    /// the left button is held. Reads on any scene.
    #[default]
    Plate,
    /// A bare white line that wraps, thinner where the mouse is fast: the least on the picture.
    Ink,
    /// Spring mode coloured by speed: flick size and speed at a glance.
    Heat,
}

impl MousePreset {
    pub const ALL: [Self; 3] = [Self::Plate, Self::Ink, Self::Heat];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Plate => "Plate",
            Self::Ink => "Ink",
            Self::Heat => "Heat",
        }
    }

    /// The preset's values.
    pub const fn look(self) -> MouseLook {
        let plate = MouseLook {
            mode: TrailMode::Wrap,
            trail_ms: 900,
            sensitivity: Sensitivity::Auto,
            spring_ms: 350,
            inset: 0,
            width: 20,
            taper: 100,
            speed: SpeedShows::Off,
            clicks: true,
            head: true,
            backdrop: Backdrop::Plate,
            plate: Rgb::BLACK.with_alpha(140),
            plate_corners: 100,
            colour: Rgb::WHITE,
            highlight: Rgb::BLUE,
            fast: Rgb::AMBER,
            opacity: 100,
        };
        match self {
            Self::Plate => plate,
            Self::Ink => MouseLook { speed: SpeedShows::Width, backdrop: Backdrop::None, ..plate },
            Self::Heat => MouseLook {
                mode: TrailMode::Spring,
                trail_ms: 1200,
                speed: SpeedShows::Colour,
                colour: Rgb::BLUE,
                highlight: Rgb::WHITE,
                ..plate
            },
        }
    }
}

/// How a cap shows how far its key is pressed. On a
/// clip without live depth each one shows full or empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

impl DepthShows {
    pub const ALL: [Self; 3] = [Self::Fill, Self::Edge, Self::Bar];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Edge => "Edge",
            Self::Bar => "Bar",
        }
    }
}

/// The face of the cap labels. Inter ships with the app; the other two are Windows' own, read
/// from the system's font folder and never shipped. A look that names a face this PC lacks
/// draws in Inter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyFont {
    #[default]
    Inter,
    Bahnschrift,
    SegoeUi,
}

impl KeyFont {
    pub const ALL: [Self; 3] = [Self::Inter, Self::Bahnschrift, Self::SegoeUi];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::Bahnschrift => "Bahnschrift",
            Self::SegoeUi => "Segoe UI",
        }
    }
}

/// What lies behind the group of caps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeysBackdrop {
    #[default]
    None,
    /// A plate in [`KeysLook::plate`].
    Solid,
    /// The picture under that plate, smoothed, under the plate's colour.
    Blurred,
}

impl KeysBackdrop {
    pub const ALL: [Self; 3] = [Self::None, Self::Solid, Self::Blurred];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Solid => "Solid",
            Self::Blurred => "Blurred",
        }
    }
}

/// How a cap looks in one of its two states, idle and pressed. A colour at 0 % does not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CapLook {
    /// The key's colour with its opacity.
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

    #[must_use]
    fn normalized(mut self) -> Self {
        self.outline_width = self.outline_width.min(Self::MAX_OUTLINE_WIDTH);
        self.corners = self.corners.min(Self::MAX_CORNERS);
        self
    }
}

/// The look of the keyboard part (module doc; lengths in tenths of a pixel on a cap of
/// [`KeysLook::DESIGN_CAP_PX`]). The default is the preset Fill.
///
/// No value moves or sizes a cap: a cap's box comes from the layout and the part's place alone
/// (the user's rule).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeysLook {
    pub depth: DepthShows,
    /// A part-pressed key with live depth shows its percent in place of its letter.
    pub percent: bool,
    /// The gap between two caps.
    pub gap: u8,
    pub idle: CapLook,
    /// The pressed key colour is what the depth draws with; the pressed outline and corners
    /// show once the game got the key.
    pub pressed: CapLook,
    /// The glow around a pressed key's outline; a radius of 0 is none.
    pub glow: Rgba,
    pub glow_radius: u8,
    pub font: KeyFont,
    /// Weight 700 in place of 500.
    pub bold: bool,
    pub backdrop: KeysBackdrop,
    /// The backdrop plate's colour with its opacity.
    pub plate: Rgba,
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

    /// The look with every value clamped into its range.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.gap = self.gap.min(Self::MAX_GAP);
        self.idle = self.idle.normalized();
        self.pressed = self.pressed.normalized();
        self.glow_radius = self.glow_radius.min(Self::MAX_GLOW_RADIUS);
        self.plate_padding = self.plate_padding.min(Self::MAX_PLATE_PADDING);
        self.plate_corners = self.plate_corners.min(CapLook::MAX_CORNERS);
        self
    }
}

impl Default for KeysLook {
    fn default() -> Self {
        KeysPreset::Fill.look()
    }
}

/// The keys presets, one per way to show the depth. A preset sets the look
/// and not the layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeysPreset {
    /// The user's pick: a dark cap that fills white from its bottom edge to the exact
    /// depth, with a white outline once the game got the key.
    #[default]
    Fill,
    /// Only the outline answers; the cap turns white as the key bottoms out.
    Edge,
    /// No caps: letters on one plate, each with a level bar under it.
    Rail,
}

impl KeysPreset {
    pub const ALL: [Self; 3] = [Self::Fill, Self::Edge, Self::Rail];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Edge => "Edge",
            Self::Rail => "Rail",
        }
    }

    /// The preset's look values.
    pub const fn look(self) -> KeysLook {
        const CLEAR: Rgba = Rgba(0, 0, 0, 0);
        let fill = KeysLook {
            depth: DepthShows::Fill,
            percent: false,
            gap: 40,
            idle: CapLook {
                key: Rgb::CAP.with_alpha(209),
                outline: Rgb::WHITE.with_alpha(46),
                outline_width: 10,
                corners: 80,
                text: Rgb::WHITE.with_alpha(184),
            },
            pressed: CapLook {
                key: Rgb::WHITE.with_alpha(255),
                outline: Rgb::WHITE.with_alpha(255),
                outline_width: 20,
                corners: 80,
                text: Rgb::INK.with_alpha(255),
            },
            glow: Rgb::BLUE.with_alpha(230),
            glow_radius: 0,
            font: KeyFont::Inter,
            bold: false,
            backdrop: KeysBackdrop::None,
            plate: Rgb::BLACK.with_alpha(140),
            plate_padding: 80,
            plate_corners: 100,
        };
        match self {
            Self::Fill => fill,
            Self::Edge => KeysLook {
                depth: DepthShows::Edge,
                idle: CapLook { key: Rgb::BLACK.with_alpha(115), ..fill.idle },
                pressed: CapLook { outline_width: 25, ..fill.pressed },
                ..fill
            },
            Self::Rail => KeysLook {
                depth: DepthShows::Bar,
                gap: 20,
                idle: CapLook {
                    key: CLEAR,
                    outline: CLEAR,
                    outline_width: 0,
                    text: Rgb::WHITE.with_alpha(140),
                    ..fill.idle
                },
                pressed: CapLook {
                    outline: CLEAR,
                    outline_width: 0,
                    text: Rgb::WHITE.with_alpha(255),
                    ..fill.pressed
                },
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
        let wild = MouseLook {
            trail_ms: 9,
            spring_ms: 60_000,
            inset: 90,
            width: 255,
            taper: 200,
            opacity: 0,
            plate_corners: 9999,
            sensitivity: Sensitivity::CountsPerPad(0),
            ..MouseLook::default()
        };
        let look = wild.normalized();
        assert_eq!((look.trail_ms, look.spring_ms, look.width), (100, 1000, 60));
        assert_eq!((look.taper, look.opacity, look.plate_corners), (100, 10, 400));
        assert_eq!(look.sensitivity, Sensitivity::CountsPerPad(50));
        assert_eq!(look.inset, MouseLook::INSET.1, "a quarter of the pad at the most");
        assert_eq!(MouseLook { inset: 8, ..MouseLook::default() }.normalized().inset, 8);
        let wide = CapLook { outline_width: 255, corners: 255, ..KeysLook::default().idle };
        let keys = KeysLook {
            gap: 255,
            idle: wide,
            glow_radius: 255,
            plate_padding: 255,
            plate_corners: 255,
            ..KeysLook::default()
        }
        .normalized();
        assert_eq!((keys.gap, keys.glow_radius, keys.plate_padding), (160, 240, 240));
        assert_eq!(
            (keys.idle.outline_width, keys.idle.corners, keys.plate_corners),
            (40, 220, 220)
        );
        for preset in MousePreset::ALL {
            assert_eq!(preset.look().normalized(), preset.look(), "{preset:?} is in range");
        }
        for preset in KeysPreset::ALL {
            assert_eq!(preset.look().normalized(), preset.look(), "{preset:?} is in range");
        }
    }

    /// A missing value reads as the default's, and the defaults are the user's picks:
    /// Plate for the pad and Fill for the keys.
    #[test]
    fn a_look_file_with_some_values_keeps_the_default_of_the_rest() {
        assert_eq!(MouseLook::default(), MousePreset::Plate.look());
        assert_eq!(KeysLook::default(), KeysPreset::Fill.look());
        let look: MouseLook = serde_json::from_str(r#"{"mode":"spring","trail_ms":1200}"#).unwrap();
        let expected =
            MouseLook { mode: TrailMode::Spring, trail_ms: 1200, ..MousePreset::Plate.look() };
        assert_eq!(look, expected);
        let json = serde_json::to_string(&KeysPreset::Rail.look()).unwrap();
        assert_eq!(serde_json::from_str::<KeysLook>(&json).unwrap(), KeysPreset::Rail.look());
        let some: KeysLook = serde_json::from_str(r#"{"depth":"edge","percent":true}"#).unwrap();
        assert_eq!(
            some,
            KeysLook { depth: DepthShows::Edge, percent: true, ..KeysLook::default() }
        );
    }

    /// The first version's look had other fields: it is no look of this version.
    #[test]
    fn the_first_versions_keys_look_and_the_presets_that_went_do_not_read() {
        let old = r#"{"gap":8,"radius":14,"idle_fill":[0,0,0,115],"effect":"sink","animation":100,
            "weight":"medium","hide_idle":false,"opacity":100}"#;
        assert!(serde_json::from_str::<KeysLook>(old).is_err());
        for gone in ["movement", "shooter", "pressed_only", "outline"] {
            let name = format!("\"{gone}\"");
            assert!(serde_json::from_str::<KeysPreset>(&name).is_err(), "{gone}");
        }
        assert!(serde_json::from_str::<MousePreset>("\"drift\"").is_err());
        assert_eq!(serde_json::from_str::<MousePreset>("\"ink\"").unwrap(), MousePreset::Ink);
    }
}
