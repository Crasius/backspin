//! What the user chooses of the look, and what it means in the drawing.

use backspin::prelude::*;

#[derive(Settings)]
pub struct Prefs {
    #[setting(default = Preset::Plate, per_game)]
    pub look: Preset,
    #[setting(default = false, per_game)]
    pub is_own: bool,

    #[setting(default = Mode::Wrap, group = "movement", needs = "is_own", per_game)]
    pub mode: Mode,
    #[setting(default = true, group = "movement", per_game)]
    pub fits: bool,
    #[setting(default = 2000, range = 50..=200_000, step = 50, group = "movement", per_game)]
    pub counts: u32,

    #[setting(default = 900, range = 100..=5000, step = 100, unit = "ms", group = "line", needs = "is_own", per_game)]
    pub trail: u32,
    #[setting(default = 2.0, range = 1..=6, step = 0.5, unit = "px", group = "line", needs = "is_own", per_game)]
    pub width: f32,
    #[setting(default = Line::White, group = "line", needs = "is_own", per_game)]
    pub color: Line,
    #[setting(default = Speed::Nothing, group = "line", needs = "is_own", per_game)]
    pub speed: Speed,
    #[setting(default = true, group = "line", needs = "is_own", per_game)]
    pub clicks: bool,

    #[setting(default = Behind::Plate, group = "pad", needs = "is_own", per_game)]
    pub behind: Behind,
    #[setting(default = Plate::Black, group = "pad", needs = "is_own", per_game)]
    pub plate: Plate,
    #[setting(default = 55, range = 0..=100, step = 5, unit = "%", group = "pad", needs = "is_own", per_game)]
    pub strength: u32,
    #[setting(default = 10, range = 0..=40, unit = "px", group = "pad", needs = "is_own", per_game)]
    pub corners: u32,
    #[setting(default = 0, range = 0..=25, unit = "%", group = "pad", needs = "is_own", per_game)]
    pub padding: u32,
    #[setting(default = 100, range = 10..=100, step = 5, unit = "%", group = "pad", needs = "is_own", per_game)]
    pub opacity: u32,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Preset {
    Plate,
    Ink,
    Heat,
}

#[derive(Choices, Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Wrap,
    Pan,
    Spring,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Speed {
    Nothing,
    Width,
    Color,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Behind {
    Nothing,
    Plate,
    Dots,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Line {
    White,
    Blue,
    Amber,
    Green,
    Red,
    Violet,
}

#[derive(Choices, Clone, Copy, PartialEq)]
pub enum Plate {
    Black,
    Graphite,
    White,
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
