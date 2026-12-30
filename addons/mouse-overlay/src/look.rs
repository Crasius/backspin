//! The look values of the mouse pad, their presets, and what the app's editor shows of them
//! ([`layer`]).
//!
//! - **Whole numbers.** Every value is an integer in a stated unit (tenths of a pixel, percent,
//!   milliseconds), so a look compares exactly and a hand-edited one clamps into a range
//!   ([`Look::normalized`]) instead of failing. Pixels are those of a 1080p picture.
//! - **Padding.** [`Look::inset`] is the margin, in percent of the pad's side, the trail keeps
//!   from the pad's edge; the plate still fills the whole pad.
//! - **Content colours.** The colours are the overlay's own and the same in the app's light and
//!   dark palette, like the clip's pixels: white `#f1f1f3`, the accent blue `#4f8cff`, the warm end
//!   of the speed ramp `#ffb347`.
//! - **Presets.** A preset is a name with its values: Plate, Ink and Heat. A changed value makes a
//!   look the user's own.
//! - **Sensitivity.** Counts per pad width: the user's value, or one per clip that lets a quick
//!   move fill two fifths of the pad ([`backspin::input::About::reach`]).

use backspin::layer::{
    self, Control, Fits, Layer, LayerChoice, LayerWords, Row, Section, Slider, Spot, Swatch,
};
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
    /// The warm end of the speed ramp.
    pub const AMBER: Self = Self(0xff, 0xb3, 0x47);
    /// An idle cap of the keyboard, graphite among the plates.
    pub const CAP: Self = Self(0x1a, 0x1a, 0x1a);
    pub const BLACK: Self = Self(0, 0, 0);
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

/// How the pad shows movement that leaves it.
#[data]
#[derive(Copy, Default, Eq)]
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

/// What the line shows of the mouse's speed.
#[data]
#[derive(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeedShows {
    #[default]
    Off,
    /// Fast is thin, like ink.
    Width,
    /// A ramp from the line's colour to [`Look::fast`].
    Colour,
}

/// What lies behind the line.
#[data]
#[derive(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    None,
    /// A rounded square in [`Look::plate`].
    #[default]
    Plate,
    /// That plate with a dot grid on it, which moves with the path in pan mode.
    Grid,
}

/// The look of the mouse pad (module doc). The default is the preset Plate.
#[data]
#[derive(Copy, Eq)]
#[serde(default)]
pub struct Look {
    pub mode: TrailMode,
    /// How long a point of the trail stays, in milliseconds.
    pub trail_ms: u16,
    /// How many mouse counts cross the pad once; 0 is one value per clip, from its movement.
    pub counts: u32,
    /// The time constant of [`TrailMode::Spring`] in milliseconds.
    pub spring_ms: u16,
    /// The margin the trail keeps from each edge of the pad, in percent of the pad's side: the
    /// line wraps at it, Pan clips at it and Spring stays inside it. The sensitivity's counts
    /// cross the square inside it.
    pub inset: u8,
    /// The line's width in tenths of a pixel; it scales with the picture.
    pub width: u8,
    /// How much thinner the line is at its tail, in percent: 100 ends in a hair.
    pub taper: u8,
    pub speed: SpeedShows,
    /// The held left button turns the line to [`Look::highlight`], and a press leaves a ring.
    pub clicks: bool,
    /// The dot at the cursor.
    pub head: bool,
    pub backdrop: Backdrop,
    /// The plate's colour, and its opacity of 255.
    pub plate: Rgb,
    pub plate_alpha: u8,
    /// The plate's corner radius in tenths of a pixel.
    pub plate_corners: u16,
    pub colour: Rgb,
    pub highlight: Rgb,
    /// The line's colour at full speed ([`SpeedShows::Colour`]).
    pub fast: Rgb,
    /// The whole part's opacity in percent.
    pub opacity: u8,
}

impl Look {
    /// The trail lengths the user can set, in milliseconds.
    pub const TRAIL_MS: (u16, u16) = (100, 5000);
    /// The spring's time constants, in milliseconds.
    pub const SPRING_MS: (u16, u16) = (100, 1000);
    /// The insets, in percent of the pad's side: at the most a quarter on each side leaves half
    /// the pad to the line.
    pub const INSET: (u8, u8) = (0, 25);
    /// The line widths, in tenths of a pixel: 1 to 6 px.
    pub const WIDTH: (u8, u8) = (10, 60);
    /// The counts that cross the pad once, for the user's own sensitivity.
    pub const COUNTS_PER_PAD: (u32, u32) = (50, 200_000);
    /// The opacities, in percent.
    pub const OPACITY: (u8, u8) = (10, 100);
    /// The plate's most corner radius, in tenths of a pixel: 40 px.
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
        if self.counts > 0 {
            self.counts = self.counts.clamp(Self::COUNTS_PER_PAD.0, Self::COUNTS_PER_PAD.1);
        }
        self
    }
}

impl Default for Look {
    fn default() -> Self {
        MousePreset::Plate.look()
    }
}

/// The mouse presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MousePreset {
    /// The white line on a dark plate, blue and one step wider while the left button is held.
    /// Reads on any scene.
    Plate,
    /// A bare white line that wraps, thinner where the mouse is fast: the least on the picture.
    Ink,
    /// Spring mode coloured by speed: flick size and speed at a glance.
    Heat,
}

impl MousePreset {
    pub const ALL: [Self; 3] = [Self::Plate, Self::Ink, Self::Heat];

    const fn id(self) -> &'static str {
        match self {
            Self::Plate => "plate",
            Self::Ink => "ink",
            Self::Heat => "heat",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Plate => t!("overlay.pad.plate"),
            Self::Ink => t!("overlay.pad.ink"),
            Self::Heat => t!("overlay.pad.heat"),
        }
    }

    /// The preset's values.
    pub const fn look(self) -> Look {
        let plate = Look {
            mode: TrailMode::Wrap,
            trail_ms: 900,
            counts: 0,
            spring_ms: 350,
            inset: 0,
            width: 20,
            taper: 100,
            speed: SpeedShows::Off,
            clicks: true,
            head: true,
            backdrop: Backdrop::Plate,
            plate: Rgb::BLACK,
            plate_alpha: 140,
            plate_corners: 100,
            colour: Rgb::WHITE,
            highlight: Rgb::BLUE,
            fast: Rgb::AMBER,
            opacity: 100,
        };
        match self {
            Self::Plate => plate,
            Self::Ink => Look { speed: SpeedShows::Width, backdrop: Backdrop::None, ..plate },
            Self::Heat => Look {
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

/// The counts that cross the pad once under `look`, given the clip's automatic sensitivity.
pub fn counts_per_pad(look: &Look, auto_counts: u32) -> f64 {
    let counts = if look.counts == 0 { auto_counts } else { look.counts };
    f64::from(counts.clamp(Look::COUNTS_PER_PAD.0, Look::COUNTS_PER_PAD.1))
}

/// What the app's editor knows of the pad: its place, its presets and the rows of its inspector.
pub fn layer() -> Layer {
    let look = |preset: MousePreset| layer::Look::of(preset.id(), preset.label(), &preset.look());
    let section =
        |label: &str, rows| Section { label: label.to_owned(), rows, ..Section::default() };
    Layer {
        spot: Spot { x: 9_000, y: 8_100, height: 2_204 },
        words: LayerWords {
            look: t!("look").to_owned(),
            customize: t!("customize").to_owned(),
            on_picture: t!("part.pad").to_owned(),
            corner: t!("part.size_pad").to_owned(),
            sums_up: message!("tray.trail").to_owned(),
            no_keys: String::new(),
            search: t!("search").to_owned(),
        },
        looks: MousePreset::ALL.map(look).to_vec(),
        sections: vec![
            section(t!("mouse.place"), vec![Row::new(t!("mouse.size"), Control::Size)]),
            section(t!("mouse.movement"), movement()),
            section(t!("mouse.trail"), trail()),
            section(t!("mouse.backdrop"), plate()),
        ],
        ..Layer::default()
    }
}

/// A row of a few words side by side.
fn choice(key: &str, choices: &[(&str, &str)]) -> Control {
    let choice = |(value, label): &(&str, &str)| LayerChoice {
        value: (*value).to_owned(),
        label: (*label).to_owned(),
    };
    let choices = choices.iter().map(choice).collect();
    Control::Choice { key: key.to_owned(), choices, is_list: false }
}

/// Mode, Sensitivity and Padding.
fn movement() -> Vec<Row> {
    let modes = [
        ("wrap", t!("overlay.trail.wrap")),
        ("pan", t!("overlay.trail.pan")),
        ("spring", t!("overlay.trail.spring")),
    ];
    // A hundredth of a decade a step.
    let counts = Slider {
        is_log: true,
        fits: Some(Fits {
            name: t!("mouse.sensitivity_name").to_owned(),
            word: t!("mouse.auto").to_owned(),
        }),
        ..Slider::new("counts", range(Look::COUNTS_PER_PAD), 0.01)
    };
    let inset = Slider::new("inset", range(Look::INSET), 1.0).shows(1.0, "%");
    vec![
        Row::new(t!("mouse.mode"), choice("mode", &modes)),
        Row::new(t!("mouse.sensitivity"), counts).named(t!("mouse.counts")),
        Row::new(t!("mouse.padding"), inset),
    ]
}

/// Length, Line, Speed, Clicks, Colour and Opacity.
fn trail() -> Vec<Row> {
    let speeds = [
        ("off", t!("overlay.speed.off")),
        ("width", t!("overlay.speed.width")),
        ("colour", t!("overlay.speed.colour")),
    ];
    let steps = |slider: Slider| Slider { snaps: true, ..slider };
    let length = steps(Slider::new("trail_ms", range(Look::TRAIL_MS), 100.0).shows(1000.0, "s"));
    let width = steps(Slider::new("width", range(Look::WIDTH), 5.0).shows(10.0, "px"));
    let opacity = Slider::new("opacity", range(Look::OPACITY), 5.0).shows(1.0, "%");
    let colour = |colour: Rgb, label: &str| Swatch {
        value: colour.into(),
        label: label.to_owned(),
        // The held button's colour stays apart from the line's.
        also: vec![(
            "highlight".to_owned(),
            layer::Value::Text((if colour == Rgb::BLUE { Rgb::WHITE } else { Rgb::BLUE }).into()),
        )],
    };
    let colours = vec![
        colour(Rgb::WHITE, t!("colour.white")),
        colour(Rgb::BLUE, t!("colour.blue")),
        colour(Rgb::AMBER, t!("colour.amber")),
        colour(Rgb(0x62, 0xd6, 0x8a), t!("colour.green")),
        colour(Rgb(0xff, 0x6b, 0x6b), t!("colour.red")),
        colour(Rgb(0xb2, 0x8c, 0xff), t!("colour.violet")),
    ];
    let colours = Control::Colors { key: "colour".to_owned(), colors: colours, strength: None };
    vec![
        Row::new(t!("mouse.length"), length).named(t!("mouse.length_name")),
        Row::new(t!("mouse.line"), width).named(t!("mouse.line_name")),
        Row::new(t!("mouse.speed"), choice("speed", &speeds)),
        Row::new(t!("mouse.clicks"), Control::Switch { key: "clicks".to_owned() })
            .named(t!("mouse.clicks_name")),
        Row::new(t!("mouse.colour"), colours).named(t!("mouse.line_colour_name")),
        Row::new(t!("mouse.opacity"), opacity),
    ]
}

/// Kind, and the plate's Colour, Strength and Corners while it has one.
fn plate() -> Vec<Row> {
    let kinds = [
        ("none", t!("overlay.behind.none")),
        ("plate", t!("overlay.behind.plate")),
        ("grid", t!("overlay.behind.grid")),
    ];
    let colour = |colour: Rgb, label: &str| Swatch {
        value: colour.into(),
        label: label.to_owned(),
        also: Vec::new(),
    };
    let colours = vec![
        colour(Rgb::BLACK, t!("colour.black")),
        colour(Rgb::CAP, t!("colour.graphite")),
        colour(Rgb::WHITE, t!("colour.white")),
        colour(Rgb::BLUE, t!("colour.blue")),
    ];
    let colours = Control::Colors { key: "plate".to_owned(), colors: colours, strength: None };
    let strength = Slider::new("plate_alpha", (0.0, 100.0), 5.0).keeps(2.55).shows(1.0, "%");
    let most = f64::from(Look::MAX_PLATE_CORNERS / 10);
    let corners = Slider::new("plate_corners", (0.0, most), 1.0).keeps(10.0).shows(1.0, "px");
    vec![
        Row::new(t!("mouse.kind"), choice("backdrop", &kinds)),
        Row::new(t!("mouse.colour"), colours)
            .named(t!("mouse.plate_colour_name"))
            .needs("backdrop"),
        Row::new(t!("mouse.strength"), strength).named(t!("mouse.strength_name")).needs("backdrop"),
        Row::new(t!("mouse.corners"), corners).named(t!("mouse.corners_name")).needs("backdrop"),
    ]
}

/// The two ends of a value.
fn range<T: Into<f64>>((least, most): (T, T)) -> (f64, f64) {
    (least.into(), most.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_edited_look_clamps_into_its_ranges() {
        let wild = Look {
            trail_ms: 9,
            spring_ms: 60_000,
            inset: 90,
            width: 255,
            taper: 200,
            opacity: 0,
            plate_corners: 9999,
            counts: 1,
            ..Look::default()
        };
        let look = wild.normalized();
        assert_eq!((look.trail_ms, look.spring_ms, look.width), (100, 1000, 60));
        assert_eq!((look.taper, look.opacity, look.plate_corners), (100, 10, 400));
        assert_eq!(look.counts, 50);
        assert_eq!(look.inset, Look::INSET.1, "a quarter of the pad at the most");
        assert_eq!(Look { inset: 8, ..Look::default() }.normalized().inset, 8);
        for preset in MousePreset::ALL {
            assert_eq!(preset.look().normalized(), preset.look(), "{preset:?} is in range");
        }
    }

    /// A missing value reads as the default's; the pad's default is the user's pick, Plate.
    #[test]
    fn a_look_file_with_some_values_keeps_the_default_of_the_rest() {
        let values: layer::Values = [
            ("mode".to_owned(), layer::Value::Text("spring".to_owned())),
            ("trail_ms".to_owned(), layer::Value::Number(1200.0)),
        ]
        .into();
        let look: Look = layer::Look { values, ..layer::Look::default() }.values_as().unwrap();
        let expected =
            Look { mode: TrailMode::Spring, trail_ms: 1200, ..MousePreset::Plate.look() };
        assert_eq!(look, expected);
        // What the editor keeps of a preset is the preset.
        for (preset, look) in MousePreset::ALL.iter().zip(layer().looks) {
            assert_eq!(look.values_as::<Look>().unwrap(), preset.look());
        }
    }
}
