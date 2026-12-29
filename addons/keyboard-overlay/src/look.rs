//! What the user chooses of the look, and what it means in the drawing.

use backspin::prelude::*;

#[derive(Settings)]
#[expect(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub struct Prefs {
    /// Keys
    /// Pick your own on the page Which keys, and move them on the page Arrange keys.
    #[setting(default = Keys::LeftHand, per_game)]
    pub keys: Keys,
    /// Your own keys
    #[setting(hidden, per_game)]
    pub arranged: String,
    /// Look
    #[setting(default = Preset::Fill, per_game)]
    pub look: Preset,
    /// Percent in place of the letter
    /// While a key is part of the way down, on a keyboard that measures it.
    #[setting(default = false, per_game)]
    pub percent: bool,
    /// Your own look
    /// Uses everything below in place of the look above.
    #[setting(default = false, per_game)]
    pub is_own: bool,

    /// A pressed key
    #[setting(default = Shows::Fill, group = "Keys", needs = "is_own", per_game)]
    pub shows: Shows,
    /// Gap between keys
    #[setting(default = 4, range = 0..=16, unit = "px", group = "Keys", needs = "is_own", per_game)]
    pub gap: u32,
    /// Corners
    #[setting(default = 8, range = 0..=22, unit = "px", group = "Keys", needs = "is_own", per_game)]
    pub corners: u32,
    /// Font
    #[setting(default = Font::Inter, group = "Keys", needs = "is_own", per_game)]
    pub font: Font,
    /// Bold
    #[setting(default = false, group = "Keys", needs = "is_own", per_game)]
    pub bold: bool,

    /// Colour
    #[setting(default = Plate::Graphite, group = "Key at rest", needs = "is_own", per_game)]
    pub key: Plate,
    /// Strength
    #[setting(default = 80, range = 0..=100, step = 5, unit = "%", group = "Key at rest", needs = "is_own", per_game)]
    pub key_strength: u32,
    /// Outline
    #[setting(default = 1.0, range = 0..=4, step = 0.5, unit = "px", group = "Key at rest", needs = "is_own", per_game)]
    pub outline: f32,

    /// Colour
    #[setting(default = Ink::White, group = "Pressed key", needs = "is_own", per_game)]
    pub pressed: Ink,
    /// Outline
    #[setting(default = 2.0, range = 0..=4, step = 0.5, unit = "px", group = "Pressed key", needs = "is_own", per_game)]
    pub pressed_outline: f32,
    /// Glow
    #[setting(default = 0, range = 0..=24, unit = "px", group = "Pressed key", needs = "is_own", per_game)]
    pub glow: u32,
    /// Glow colour
    #[setting(default = Ink::Blue, group = "Pressed key", needs = "is_own", per_game)]
    pub glow_color: Ink,

    /// Plate behind the keys
    #[setting(default = false, group = "Plate", needs = "is_own", per_game)]
    pub has_plate: bool,
    /// Colour
    #[setting(default = Plate::Black, group = "Plate", needs = "is_own", per_game)]
    pub plate: Plate,
    /// Strength
    #[setting(default = 55, range = 0..=100, step = 5, unit = "%", group = "Plate", needs = "is_own", per_game)]
    pub plate_strength: u32,
}

#[derive(Choices, Clone, Copy, Debug, PartialEq)]
pub enum Keys {
    /// Left hand
    LeftHand,
    /// Minimal
    /// W A S D
    Minimal,
    /// Movement
    /// W A S D, Shift, Ctrl and Space
    Movement,
    /// Shooter
    Shooter,
    /// MOBA
    Moba,
    /// MMO
    Mmo,
    /// Racing
    Racing,
    /// Your own
    Own,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Preset {
    /// Fill
    /// A key fills up as far as it is pressed.
    Fill,
    /// Edge
    /// Only its outline lights up.
    Edge,
    /// Rail
    /// Letters on one plate, each with a bar below it.
    Rail,
}

#[derive(Choices, Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    /// Fills up
    Fill,
    /// Lights its outline
    Edge,
    /// Fills a bar
    Bar,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Font {
    /// Inter
    Inter,
    /// Bahnschrift
    Bahnschrift,
    /// Segoe UI
    SegoeUi,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Plate {
    /// Black
    Black,
    /// Graphite
    Graphite,
    /// White
    White,
    /// Blue
    Blue,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Ink {
    /// White
    White,
    /// Dark
    Dark,
    /// Blue
    Blue,
    /// Amber
    Amber,
}

/// Red, green, blue and alpha.
pub type Rgba = [u8; 4];
const CLEAR: Rgba = [0; 4];
const WHITE: [u8; 3] = [0xf1, 0xf1, 0xf3];
const DARK: [u8; 3] = [0x12, 0x12, 0x14];
const BLUE: [u8; 3] = [0x4f, 0x8c, 0xff];
const AMBER: [u8; 3] = [0xff, 0xb3, 0x47];
const GRAPHITE: [u8; 3] = [0x1a, 0x1a, 0x1a];

const fn with([red, green, blue]: [u8; 3], alpha: u8) -> Rgba {
    [red, green, blue, alpha]
}

impl Plate {
    const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Black => [0; 3],
            Self::Graphite => GRAPHITE,
            Self::White => WHITE,
            Self::Blue => BLUE,
        }
    }

    const fn is_light(self) -> bool {
        matches!(self, Self::White)
    }
}

impl Ink {
    const fn rgb(self) -> [u8; 3] {
        match self {
            Self::White => WHITE,
            Self::Dark => DARK,
            Self::Blue => BLUE,
            Self::Amber => AMBER,
        }
    }
}

/// A cap in one of its two states. Lengths are pixels on a key 44 wide.
#[derive(Clone, Copy)]
pub struct Face {
    pub key: Rgba,
    pub outline: Rgba,
    pub width: f32,
    pub text: Rgba,
}

/// What the keys are drawn with.
#[derive(Clone, Copy)]
pub struct Look {
    pub shows: Shows,
    pub percent: bool,
    pub gap: f32,
    pub corners: f32,
    pub rest: Face,
    pub pressed: Face,
    pub glow: Rgba,
    pub reach: f32,
    pub font: Font,
    pub is_bold: bool,
    pub plate: Rgba,
    /// How far the plate reaches beyond the keys.
    pub beyond: f32,
}

impl Preset {
    fn look(self) -> Look {
        let rest = Face {
            key: with(GRAPHITE, 209),
            outline: with(WHITE, 46),
            width: 1.0,
            text: with(WHITE, 184),
        };
        let white = with(WHITE, 255);
        let pressed = Face { key: white, outline: white, width: 2.0, text: with(DARK, 255) };
        let fill = Look {
            shows: Shows::Fill,
            percent: false,
            gap: 4.0,
            corners: 8.0,
            rest,
            pressed,
            glow: CLEAR,
            reach: 0.0,
            font: Font::Inter,
            is_bold: false,
            plate: CLEAR,
            beyond: 0.0,
        };
        match self {
            Self::Fill => fill,
            Self::Edge => Look {
                shows: Shows::Edge,
                rest: Face { key: [0, 0, 0, 115], ..rest },
                pressed: Face { width: 2.5, ..pressed },
                ..fill
            },
            Self::Rail => Look {
                shows: Shows::Bar,
                gap: 2.0,
                rest: Face { key: CLEAR, outline: CLEAR, width: 0.0, text: with(WHITE, 140) },
                pressed: Face { key: white, outline: CLEAR, width: 0.0, text: white },
                plate: [0, 0, 0, 140],
                beyond: 8.0,
                ..fill
            },
        }
    }
}

fn strength(percent: u32) -> u8 {
    u8::try_from((percent.min(100) * 255 + 50) / 100).unwrap_or(u8::MAX)
}

/// A length the user set, whole pixels.
#[expect(clippy::cast_precision_loss, reason = "at most 24")]
fn length(own: u32, most: u32) -> f32 {
    own.min(most) as f32
}

impl Prefs {
    pub fn look(&self) -> Look {
        if !self.is_own {
            return Look { percent: self.percent, ..self.look.look() };
        }
        let rest_text = if self.key.is_light() { DARK } else { WHITE };
        let pressed_text = match (self.shows, self.pressed) {
            // The letter stands beside the bar, on the key at rest.
            (Shows::Bar, _) => rest_text,
            (_, Ink::Dark) => WHITE,
            _ => DARK,
        };
        let pressed = with(self.pressed.rgb(), 255);
        Look {
            shows: self.shows,
            percent: self.percent,
            gap: length(self.gap, 16),
            corners: length(self.corners, 22),
            rest: Face {
                key: with(self.key.rgb(), strength(self.key_strength)),
                outline: with(rest_text, 46),
                width: self.outline.clamp(0.0, 4.0),
                text: with(rest_text, 184),
            },
            pressed: Face {
                key: pressed,
                outline: pressed,
                width: self.pressed_outline.clamp(0.0, 4.0),
                text: with(pressed_text, 255),
            },
            glow: with(self.glow_color.rgb(), 230),
            reach: length(self.glow, 24),
            font: self.font,
            is_bold: self.bold,
            plate: with(
                self.plate.rgb(),
                if self.has_plate { strength(self.plate_strength) } else { 0 },
            ),
            beyond: if self.has_plate { 8.0 } else { 0.0 },
        }
    }
}
