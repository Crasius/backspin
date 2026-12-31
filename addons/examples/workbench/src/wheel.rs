//! A colour to pick on a ring and a square, to type as hex or to take from a few.
//! Shows `range` and `point` with faces of their own, `value`, `place` and a `field`.

use backspin::prelude::*;

use crate::page_intro;

struct Preset {
    name: &'static str,
    hex: &'static str,
    color: Color,
}

const PRESETS: [Preset; 5] = [
    Preset { name: "Sky", hex: "#3B82F6", color: Color::Rgba(59, 130, 246, 255) },
    Preset { name: "Mint", hex: "#22C55E", color: Color::Rgba(34, 197, 94, 255) },
    Preset { name: "Amber", hex: "#F59E0B", color: Color::Rgba(245, 158, 11, 255) },
    Preset { name: "Coral", hex: "#EF4444", color: Color::Rgba(239, 68, 68, 255) },
    Preset { name: "Violet", hex: "#A855F7", color: Color::Rgba(168, 85, 247, 255) },
];

const WHITE: Color = Color::Rgba(255, 255, 255, 255);
const BLACK: Color = Color::Rgba(0, 0, 0, 255);

const WHEEL_SIZE: f32 = 280.0;
const WHEEL_CENTER: [f32; 2] = [140.0, 140.0];

/// A color, picked on the wheel, typed or taken from the presets.
#[component]
pub struct ColorWheel {
    #[default(217.0)]
    hue: State<f64>,
    /// Saturation across and darkness down, as the square inside the ring shows them.
    #[default([0.76, 0.035])]
    tone: State<[f64; 2]>,
    #[default("#3B82F6".to_owned())]
    hex: State<String>,
    preset: State<usize>,
}

impl Component for ColorWheel {
    fn view(&self) -> View {
        let intro = page_intro(
            "Accent Colour Wheel",
            "Drag the hue ring or square, nudge with arrow keys, or type a hex code.",
        );
        // Both live in the app, so all that shows the colour follows the hand at once.
        let hue = value("wheel-hue", self.hue.get(), 0.0..=360.0).on_change(Self::set_hue);
        let tone =
            place("wheel-tone", self.tone.get(), [0.0..=1.0, 0.0..=1.0]).on_change(Self::set_tone);
        let hue_fill = hue.colors((0..=6_u8).map(|sixth| {
            let degrees = f32::from(sixth) * 60.0;
            (degrees, pure_color(degrees))
        }));

        let wheel = stack((hue_ring(&hue), tone_square(&hue_fill, &tone).at(0.5, 0.5)))
            .width(WHEEL_SIZE)
            .height(WHEEL_SIZE);
        let caption = small(hue.says("Hue {}° · drag or use arrow keys")).muted().number();
        let wheel_and_caption = column((wheel, caption)).gap(Space::Small).align(Align::Center);
        let color_card = self.color_card(live_sample(&hue_fill, &tone, 56.0));
        let content = column((wheel_and_caption, color_card))
            .gap(Space::Large)
            .when(wide(660.0), Roomed::across);
        scroll(column((intro, content)).gap(Space::Large).pad(Space::Large))
    }
}

impl ColorWheel {
    /// The colour in numbers, a field to type it in and a few to pick.
    fn color_card(&self, sample: View) -> View {
        let color = self.picked_color();
        let rgb = color.rgb();
        let [red, green, blue] = rgb;
        let numbers = format!(
            "RGB {red}, {green}, {blue} · H {:.0}° S {:.0}% V {:.0}%",
            color.hue,
            color.saturation * 100.0,
            color.brightness * 100.0
        );
        let readout =
            column((label(hex_code(rgb)).number(), small(numbers).muted().number())).gap(4.0);
        card((
            heading("Selected colour"),
            row((sample.corners(Corners::Card), readout.grow()))
                .gap(Space::Medium)
                .align(Align::Center),
            column((small("Hex value").muted(), self.hex_field())).gap(4.0),
            column((small("Quick presets").muted(), self.preset_dots())).gap(6.0),
        ))
        .gap(Space::Medium)
        .grow()
    }

    fn hex_field(&self) -> View<String> {
        let hex_field = field(&self.hex)
            .named("Hex colour")
            .placeholder("#3B82F6")
            .on_change(Self::type_hex)
            .on_submit(Self::type_hex);
        if parse_hex(&self.hex.get()).is_some() {
            hex_field
        } else {
            hex_field.invalid("Enter a 6-digit hex colour such as #3B82F6")
        }
    }

    fn preset_dots(&self) -> View {
        let picked_index = self.preset.get();
        let dots = PRESETS.iter().enumerate().map(|(index, preset)| {
            let dot = column(()).size(22.0).corners(Corners::Round).fill(preset.color);
            let face = column(dot).pad(4.0).corners(Corners::Round);
            pickable(preset.name, index == picked_index, face)
                .when(Hover, |look| look.edge(2.0, Color::EDGE))
                .when(Checked, |look| look.edge(2.0, Tone::Accent))
                .eases(120)
                .hint(preset.name)
                .key(index)
                .on_click(Self::pick_preset.with(index))
        });
        walk(Walk::Across, dots).gap(Space::Tiny)
    }

    fn picked_color(&self) -> HueColor {
        let [saturation, darkness] = self.tone.get();
        HueColor { hue: self.hue.get(), saturation, brightness: 1.0 - darkness }
    }

    fn set_hue(&self, hue: f64) {
        self.hue.set(hue.rem_euclid(360.0));
        self.show_picked_hex();
    }

    fn set_tone(&self, tone: [f64; 2]) {
        self.tone.set(tone.map(|share| share.clamp(0.0, 1.0)));
        self.show_picked_hex();
    }

    fn show_picked_hex(&self) {
        self.hex.set(hex_code(self.picked_color().rgb()));
    }

    fn pick_preset(&self, index: usize) {
        self.preset.set(index);
        self.type_hex(PRESETS[index].hex.to_owned());
    }

    fn type_hex(&self, typed: String) {
        if let Some(rgb) = parse_hex(&typed) {
            let color = HueColor::from_rgb(rgb);
            self.hue.set(color.hue);
            self.tone.set([color.saturation, 1.0 - color.brightness]);
        }
        self.hex.set(typed);
    }
}

/// The ring of all hues with a needle on the one that is picked.
fn hue_ring(hue: &Number) -> View<f64> {
    let mut ring = drawing(Drawing::new(WHEEL_SIZE, WHEEL_SIZE));
    for step in 0..36_u8 {
        let start = f32::from(step) * 10.0;
        // A degree more than its share, so that no gap shows between two.
        let end = start + 11.0;
        ring = ring.area(format!("hue-{step}"), |area| {
            area.ring(WHEEL_CENTER, (112.0, 134.0), (start, end)).fill(pure_color(start))
        });
    }
    range("Hue ring", hue, 0.0..=360.0).step(5.0).unit("°").by(Turn::Around(0.0, 360.0)).face(
        |hue| {
            ring.area("hue-needle", |area| {
                area.circle([140.0, 17.0], 8.0)
                    .around(WHEEL_CENTER)
                    .turn(hue.over(0.0, 360.0))
                    .fill(Color::ON_PICTURE)
                    .edge(2.5, Color::Rgba(18, 18, 22, 230))
            })
            .size(WHEEL_SIZE)
        },
    )
}

/// The square inside the ring: saturation across, darkness down.
fn tone_square(hue_fill: &Fill, tone: &Position) -> View<[f64; 2]> {
    let white_from_left = Fill::along(0.0, [(0.0, WHITE), (1.0, WHITE.faded(0.0))]);
    let black_from_below = Fill::along(90.0, [(0.0, BLACK.faded(0.0)), (1.0, BLACK)]);
    let ground = column(()).width(share(1.0)).height(share(1.0)).fill([
        hue_fill.clone(),
        white_from_left,
        black_from_below,
    ]);
    let thumb = live_sample(hue_fill, tone, 16.0)
        .corners(Corners::Round)
        .edge(2.5, Color::ON_PICTURE)
        .raised();
    point("Saturation and lightness", tone, [0.0..=1.0, 0.0..=1.0]).step([0.05, 0.05]).face(
        |saturation, darkness| {
            let thumb = thumb.at(saturation.over(0.0, 1.0), darkness.over(0.0, 1.0));
            stack((ground, thumb))
                .size(124.0)
                .corners(Corners::Control)
                .edge(1.0, Color::EDGE)
                .cuts()
        },
    )
}

/// A patch of the picked colour: the hue, white over it and black over that. It follows the hand
/// on the ring and on the square at once.
fn live_sample(hue_fill: &Fill, tone: &Position, size: f32) -> View {
    let layer = || column(()).width(share(1.0)).height(share(1.0));
    stack((
        layer().fill(hue_fill.clone()),
        layer().fill(WHITE).opacity(tone.x().over(1.0, 0.0)),
        layer().fill(BLACK).opacity(tone.y().over(0.0, 1.0)),
    ))
    .width(size)
    .height(size)
    .edge(1.0, Color::EDGE)
    .cuts()
}

/// A colour as the wheel shows it: the hue in degrees, the others from 0 to 1.
struct HueColor {
    hue: f64,
    saturation: f64,
    brightness: f64,
}

impl HueColor {
    fn rgb(&self) -> [u8; 3] {
        let hue = self.hue.rem_euclid(360.0);
        let strongest = self.brightness * self.saturation;
        let second = strongest * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
        let parts = if hue < 60.0 {
            [strongest, second, 0.0]
        } else if hue < 120.0 {
            [second, strongest, 0.0]
        } else if hue < 180.0 {
            [0.0, strongest, second]
        } else if hue < 240.0 {
            [0.0, second, strongest]
        } else if hue < 300.0 {
            [second, 0.0, strongest]
        } else {
            [strongest, 0.0, second]
        };
        let white_in_it = self.brightness - strongest;
        parts.map(|part| color_byte(part + white_in_it))
    }

    fn from_rgb(rgb: [u8; 3]) -> Self {
        const NOTHING: f64 = 1e-6;
        let [red, green, blue] = rgb.map(|part| f64::from(part) / 255.0);
        let brightness = red.max(green).max(blue);
        let spread = brightness - red.min(green).min(blue);
        let hue = if spread < NOTHING {
            0.0
        } else if (brightness - red).abs() < NOTHING {
            60.0 * ((green - blue) / spread).rem_euclid(6.0)
        } else if (brightness - green).abs() < NOTHING {
            60.0 * ((blue - red) / spread + 2.0)
        } else {
            60.0 * ((red - green) / spread + 4.0)
        };
        let saturation = if brightness < NOTHING { 0.0 } else { spread / brightness };
        Self { hue, saturation, brightness }
    }
}

/// A hue at its full strength.
fn pure_color(hue: f32) -> Color {
    let color = HueColor { hue: f64::from(hue), saturation: 1.0, brightness: 1.0 };
    let [red, green, blue] = color.rgb();
    Color::Rgba(red, green, blue, 255)
}

/// A share from 0 to 1 as one of a colour's bytes.
fn color_byte(share: f64) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held to a byte")]
    let byte = (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn hex_code([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}

/// The colour in `#3B82F6`, with or without the `#`; `None` for anything else.
fn parse_hex(typed: &str) -> Option<[u8; 3]> {
    let typed = typed.trim();
    let digits = typed.strip_prefix('#').unwrap_or(typed);
    if digits.len() != 6 {
        return None;
    }
    let byte_at = |start: usize| u8::from_str_radix(digits.get(start..start + 2)?, 16).ok();
    Some([byte_at(0)?, byte_at(2)?, byte_at(4)?])
}

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn wheel_hue_square_and_hex_sync() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("wheel");
        assert!(page.sees("Accent Colour Wheel"));
        page.shot("wheel");
        page.sized(380.0, 760.0).shot("wheel-narrow");

        page.sized(1100.0, 760.0);
        page.turns("Hue ring", 120.0);
        page.points("Saturation and lightness", [0.8, 0.2]);
        assert!(page.sees("H 120°"));

        page.types_in("Hex colour", "#EF4444");
        assert!(page.sees("#EF4444"));
    }
}
