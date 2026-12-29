//! A colour to pick on a ring and a square, to type as hex or to take from a few.
//! Shows `range` and `point` with faces of their own, `value`, `place` and a `field`.

use backspin::prelude::*;

use crate::Workbench;

pub fn hsv_to_rgb(hue: f64, saturation: f64, brightness: f64) -> [u8; 3] {
    let hue = hue.rem_euclid(360.0);
    let chroma = brightness * saturation;
    let second = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let floor = brightness - chroma;
    let parts = match hue {
        h if h < 60.0 => [chroma, second, 0.0],
        h if h < 120.0 => [second, chroma, 0.0],
        h if h < 180.0 => [0.0, chroma, second],
        h if h < 240.0 => [0.0, second, chroma],
        h if h < 300.0 => [second, 0.0, chroma],
        _ => [chroma, 0.0, second],
    };
    parts.map(|part| byte(part + floor))
}

/// A share of the way as a colour's byte.
fn byte(share: f64) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held to a byte")]
    let byte = (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

/// The hue, the saturation and the brightness of a colour.
pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f64, f64, f64) {
    let [red, green, blue] = rgb.map(|part| f64::from(part) / 255.0);
    let most = red.max(green).max(blue);
    let span = most - red.min(green).min(blue);
    let hue = if span < 1e-6 {
        0.0
    } else if (most - red).abs() < 1e-6 {
        60.0 * (((green - blue) / span).rem_euclid(6.0))
    } else if (most - green).abs() < 1e-6 {
        60.0 * (((blue - red) / span) + 2.0)
    } else {
        60.0 * (((red - green) / span) + 4.0)
    };
    let saturation = if most < 1e-6 { 0.0 } else { span / most };
    (hue, saturation, most)
}

pub fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub fn parse_hex(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

const PRESETS: [(&str, &str, Color); 5] = [
    ("Sky", "#3B82F6", Color::Rgba(59, 130, 246, 255)),
    ("Mint", "#22C55E", Color::Rgba(34, 197, 94, 255)),
    ("Amber", "#F59E0B", Color::Rgba(245, 158, 11, 255)),
    ("Coral", "#EF4444", Color::Rgba(239, 68, 68, 255)),
    ("Violet", "#A855F7", Color::Rgba(168, 85, 247, 255)),
];

/// A patch of the colour that is picked: the hue, white over it and black over that. It
/// follows both hands at once.
fn sample(pure: &Fill, tone: &Position, across: f32, high: f32) -> View {
    let all = |own: View| own.width(share(1.0)).height(share(1.0));
    stack((
        all(column(())).fill(pure.clone()),
        all(column(())).fill(Color::Rgba(255, 255, 255, 255)).opacity(tone.x().over(1.0, 0.0)),
        all(column(())).fill(Color::Rgba(0, 0, 0, 255)).opacity(tone.y().over(0.0, 1.0)),
    ))
    .width(across)
    .height(high)
    .edge(1.0, Color::EDGE)
    .cuts()
}

/// The ring of all hues with a needle on the one that is picked.
fn hue_ring(hue: &Number) -> View<f64> {
    range("Hue ring", hue, 0.0..=360.0).step(5.0).unit("°").by(Turn::Around(0.0, 360.0)).face(
        |at| {
            let mut wheel = drawing(Drawing::new(280.0, 280.0));
            for step in 0..36_u8 {
                let from = f32::from(step) * 10.0;
                let [r, g, b] = hsv_to_rgb(f64::from(from), 1.0, 1.0);
                wheel = wheel.area(format!("hue-{step}"), |own| {
                    own.ring([140.0, 140.0], (112.0, 134.0), (from, from + 11.0))
                        .fill(Color::Rgba(r, g, b, 255))
                });
            }
            wheel = wheel.area("hue-needle", |own| {
                own.circle([140.0, 17.0], 8.0)
                    .around([140.0, 140.0])
                    .turn(at.over(0.0, 360.0))
                    .fill(Color::ON_PICTURE)
                    .edge(2.5, Color::Rgba(18, 18, 22, 230))
            });
            wheel.size(280.0)
        },
    )
}

/// The square inside the ring: saturation across, lightness down.
fn square(pure: &Fill, tone: &Position) -> View<[f64; 2]> {
    point("Saturation and lightness", tone, [0.0..=1.0, 0.0..=1.0]).step([0.05, 0.05]).face(
        |sx, sy| {
            let white = Fill::along(
                0.0,
                [(0.0, Color::Rgba(255, 255, 255, 255)), (1.0, Color::Rgba(255, 255, 255, 0))],
            );
            let black = Fill::along(
                90.0,
                [(0.0, Color::Rgba(0, 0, 0, 0)), (1.0, Color::Rgba(0, 0, 0, 255))],
            );
            stack((
                column(()).width(share(1.0)).height(share(1.0)).fill([pure.clone(), white, black]),
                sample(pure, tone, 16.0, 16.0)
                    .corners(Corners::Round)
                    .edge(2.5, Color::ON_PICTURE)
                    .raised()
                    .at(sx.over(0.0, 1.0), sy.over(0.0, 1.0)),
            ))
            .size(124.0)
            .corners(Corners::Control)
            .edge(1.0, Color::EDGE)
            .cuts()
        },
    )
}

impl Workbench {
    pub fn wheel_page(&self) -> View {
        let hue_deg = self.wheel_hue.get();
        let [sat, val_inv] = self.wheel_sv.get();

        let hue_live = value("wheel-hue", hue_deg, 0.0..=360.0).on_change(Self::wheel_set_hue);
        let tone = place("wheel-tone", [sat, val_inv], [0.0..=1.0, 0.0..=1.0])
            .on_change(Self::wheel_set_sv);
        let pure = hue_live.colors((0..=6_u16).map(|sixth| {
            let degrees = f32::from(sixth) * 60.0;
            let [r, g, b] = hsv_to_rgb(f64::from(degrees), 1.0, 1.0);
            (degrees, Color::Rgba(r, g, b, 255))
        }));

        let wheel_cluster = column((
            stack((hue_ring(&hue_live), square(&pure, &tone).at(0.5, 0.5)))
                .width(280.0)
                .height(280.0),
            small(hue_live.says("Hue {}° · drag or use arrow keys")).muted().number(),
        ))
        .gap(Space::Small)
        .align(Align::Center);

        let controls = self.wheel_controls(sample(&pure, &tone, 56.0, 56.0));
        let intro = column((
            title("Accent Colour Wheel"),
            small("Drag the hue ring or square, nudge with arrow keys, or type a hex code.")
                .muted(),
        ))
        .gap(2.0);
        scroll(
            column((
                intro,
                column((wheel_cluster, controls))
                    .gap(Space::Large)
                    .when(wide(660.0), Roomed::across),
            ))
            .gap(Space::Large)
            .pad(Space::Large),
        )
    }

    /// The colour in numbers, a field to type it in and a few to pick.
    fn wheel_controls(&self, patch: View) -> View {
        let hue = self.wheel_hue.get();
        let [sat, val_inv] = self.wheel_sv.get();
        let val = 1.0 - val_inv;
        let rgb = hsv_to_rgb(hue, sat, val);
        let numbers = format!(
            "RGB {}, {}, {} · H {hue:.0}° S {:.0}% V {:.0}%",
            rgb[0],
            rgb[1],
            rgb[2],
            sat * 100.0,
            val * 100.0
        );
        let readout = column((label(format_hex(rgb)).number(), small(numbers).muted().number()))
            .gap(4.0)
            .grow();
        card((
            heading("Selected colour"),
            row((patch.corners(Corners::Card), readout)).gap(Space::Medium).align(Align::Center),
            column((small("Hex value").muted(), self.hex_field())).gap(4.0),
            column((small("Quick presets").muted(), self.presets())).gap(6.0),
        ))
        .gap(Space::Medium)
        .grow()
    }

    fn hex_field(&self) -> View<String> {
        let own = field(&self.wheel_hex)
            .named("Hex colour")
            .placeholder("#3B82F6")
            .on_change(Self::wheel_type_hex)
            .on_submit(Self::wheel_type_hex);
        if parse_hex(&self.wheel_hex.get()).is_none() {
            own.invalid("Enter a 6-digit hex colour such as #3B82F6")
        } else {
            own
        }
    }

    fn presets(&self) -> View {
        let dots = PRESETS
            .into_iter()
            .enumerate()
            .map(|(at, (name, hex, color))| {
                let dot = column(()).size(22.0).corners(Corners::Round).fill(color);
                let face = column(dot).pad(4.0).corners(Corners::Round);
                pickable(name, self.wheel_preset.get() == at, face)
                    .when(Hover, |own| own.edge(2.0, Color::EDGE))
                    .when(Checked, |own| own.edge(2.0, Tone::Accent))
                    .eases(120)
                    .hint(name)
                    .key(at)
                    .on_click(Self::wheel_pick_preset.with((at, hex)))
            })
            .collect::<Vec<_>>();
        walk(Walk::Across, dots).gap(Space::Tiny)
    }

    fn wheel_set_hue(&self, h: f64) {
        self.wheel_hue.set(h.rem_euclid(360.0));
        self.wheel_sync_hex();
    }

    fn wheel_set_sv(&self, sv: [f64; 2]) {
        self.wheel_sv.set([sv[0].clamp(0.0, 1.0), sv[1].clamp(0.0, 1.0)]);
        self.wheel_sync_hex();
    }

    fn wheel_sync_hex(&self) {
        let [s, v_inv] = self.wheel_sv.get();
        let rgb = hsv_to_rgb(self.wheel_hue.get(), s, 1.0 - v_inv);
        self.wheel_hex.set(format_hex(rgb));
    }

    fn wheel_pick_preset(&self, (idx, hex): (usize, &'static str)) {
        self.wheel_preset.set(idx);
        self.wheel_type_hex(hex.to_owned());
    }

    fn wheel_type_hex(&self, text: String) {
        self.wheel_hex.set(text.clone());
        if let Some(rgb) = parse_hex(&text) {
            let (h, s, v) = rgb_to_hsv(rgb);
            self.wheel_hue.set(h);
            self.wheel_sv.set([s, 1.0 - v]);
        }
    }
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
