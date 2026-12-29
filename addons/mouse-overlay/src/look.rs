//! What the user chooses of the look, and what it means in the drawing.

use backspin::prelude::*;

#[derive(Settings)]
pub struct Prefs {
    /// Look
    #[setting(default = Preset::Plate, per_game)]
    pub look: Preset,
    /// Your own look
    /// Uses everything below in place of the look above.
    #[setting(default = false, per_game)]
    pub is_own: bool,

    /// When the mouse leaves the pad
    #[setting(default = Mode::Wrap, group = "Movement", needs = "is_own", per_game)]
    pub mode: Mode,
    /// Fit the pad to each clip
    /// A quick move fills two fifths of the pad.
    #[setting(default = true, group = "Movement", per_game)]
    pub fits: bool,
    /// Mouse counts across the pad
    /// Holds when the pad is not fitted to the clip.
    #[setting(default = 2000, range = 50..=200_000, step = 50, group = "Movement", per_game)]
    pub counts: u32,

    /// Trail length
    #[setting(default = 900, range = 100..=5000, step = 100, unit = "ms", group = "Line", needs = "is_own", per_game)]
    pub trail: u32,
    /// Line width
    #[setting(default = 2.0, range = 1..=6, step = 0.5, unit = "px", group = "Line", needs = "is_own", per_game)]
    pub width: f32,
    /// Colour
    #[setting(default = Line::White, group = "Line", needs = "is_own", per_game)]
    pub color: Line,
    /// Speed shows as
    #[setting(default = Speed::Nothing, group = "Line", needs = "is_own", per_game)]
    pub speed: Speed,
    /// Show clicks
    #[setting(default = true, group = "Line", needs = "is_own", per_game)]
    pub clicks: bool,

    /// Behind the line
    #[setting(default = Behind::Plate, group = "Pad", needs = "is_own", per_game)]
    pub behind: Behind,
    /// Plate colour
    #[setting(default = Plate::Black, group = "Pad", needs = "is_own", per_game)]
    pub plate: Plate,
    /// Plate strength
    #[setting(default = 55, range = 0..=100, step = 5, unit = "%", group = "Pad", needs = "is_own", per_game)]
    pub strength: u32,
    /// Corners
    #[setting(default = 10, range = 0..=40, unit = "px", group = "Pad", needs = "is_own", per_game)]
    pub corners: u32,
    /// Padding
    #[setting(default = 0, range = 0..=25, unit = "%", group = "Pad", needs = "is_own", per_game)]
    pub padding: u32,
    /// Opacity
    #[setting(default = 100, range = 10..=100, step = 5, unit = "%", group = "Pad", needs = "is_own", per_game)]
    pub opacity: u32,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Preset {
    /// Plate
    /// A white line on a dark plate, readable on any scene.
    Plate,
    /// Ink
    /// Only the line, thinner where the mouse is fast.
    Ink,
    /// Heat
    /// Springs back to the middle and glows with speed.
    Heat,
}

#[derive(Choices, Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// It comes back in on the other side
    Wrap,
    /// The pad moves along
    Pan,
    /// The line springs back to the middle
    Spring,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Speed {
    /// Nothing
    Nothing,
    /// Width
    Width,
    /// Colour
    Color,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Behind {
    /// Nothing
    Nothing,
    /// Plate
    Plate,
    /// Plate with dots
    Dots,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Line {
    /// White
    White,
    /// Blue
    Blue,
    /// Amber
    Amber,
    /// Green
    Green,
    /// Red
    Red,
    /// Violet
    Violet,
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

pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [0xf1, 0xf1, 0xf3];
const BLUE: Rgb = [0x4f, 0x8c, 0xff];
const AMBER: Rgb = [0xff, 0xb3, 0x47];

impl Line {
    const fn rgb(self) -> Rgb {
        match self {
            Self::White => WHITE,
            Self::Blue => BLUE,
            Self::Amber => AMBER,
            Self::Green => [0x62, 0xd6, 0x8a],
            Self::Red => [0xff, 0x6b, 0x6b],
            Self::Violet => [0xb2, 0x8c, 0xff],
        }
    }
}

impl Plate {
    const fn rgb(self) -> Rgb {
        match self {
            Self::Black => [0, 0, 0],
            Self::Graphite => [0x1a, 0x1a, 0x1a],
            Self::White => WHITE,
            Self::Blue => BLUE,
        }
    }
}

/// What a pad is drawn with. Lengths are pixels of a picture 1,080 high.
#[derive(Clone, Copy)]
pub struct Look {
    pub mode: Mode,
    /// How long a point of the line stays, in milliseconds.
    pub trail: i64,
    /// How long the spring takes home, in milliseconds.
    pub spring: f64,
    /// The mouse's steps across the pad; none fits it to the clip.
    pub counts: Option<u32>,
    pub width: f32,
    pub speed: Speed,
    pub clicks: bool,
    pub behind: Behind,
    pub plate: Rgb,
    /// The plate's own, 0 to 1.
    pub strength: f32,
    pub corners: f32,
    /// The margin the line keeps from each edge, as a share of the pad.
    pub padding: f64,
    pub color: Rgb,
    /// While the left button is held.
    pub held: Rgb,
    /// At full speed.
    pub fast: Rgb,
    pub opacity: f32,
}

impl Preset {
    fn look(self) -> Look {
        let plate = Look {
            mode: Mode::Wrap,
            trail: 900,
            spring: 350.0,
            counts: None,
            width: 2.0,
            speed: Speed::Nothing,
            clicks: true,
            behind: Behind::Plate,
            plate: [0, 0, 0],
            strength: 0.55,
            corners: 10.0,
            padding: 0.0,
            color: WHITE,
            held: BLUE,
            fast: AMBER,
            opacity: 1.0,
        };
        match self {
            Self::Plate => plate,
            Self::Ink => Look { speed: Speed::Width, behind: Behind::Nothing, ..plate },
            Self::Heat => Look {
                mode: Mode::Spring,
                trail: 1200,
                speed: Speed::Color,
                color: BLUE,
                held: WHITE,
                ..plate
            },
        }
    }
}

#[expect(clippy::cast_precision_loss, reason = "a percentage")]
fn share(percent: u32) -> f32 {
    percent.min(100) as f32 / 100.0
}

impl Prefs {
    pub fn look(&self) -> Look {
        let counts = (!self.fits).then_some(self.counts.clamp(50, 200_000));
        if !self.is_own {
            return Look { counts, ..self.look.look() };
        }
        Look {
            mode: self.mode,
            trail: i64::from(self.trail.clamp(100, 5000)),
            counts,
            width: self.width.clamp(1.0, 6.0),
            speed: self.speed,
            clicks: self.clicks,
            behind: self.behind,
            plate: self.plate.rgb(),
            strength: share(self.strength),
            #[expect(clippy::cast_precision_loss, reason = "at most 40")]
            corners: self.corners.min(40) as f32,
            padding: f64::from(share(self.padding.min(25))),
            color: self.color.rgb(),
            // The held button stays apart from the line.
            held: if self.color == Line::Blue { WHITE } else { BLUE },
            opacity: share(self.opacity.max(10)),
            ..Preset::Plate.look()
        }
    }
}
