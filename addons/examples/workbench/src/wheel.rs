use backspin::prelude::*;

use crate::Workbench;

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |u: f64| ((u + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    [to_u8(r), to_u8(g), to_u8(b)]
}

pub fn rgb_to_hsv([r, g, b]: [u8; 3]) -> (f64, f64, f64) {
    let (r, g, b) = (f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    (h, s, max)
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

impl Workbench {
    pub fn wheel_page(&self) -> View {
        let hue_deg = self.wheel_hue.get();
        let [sat, val_inv] = self.wheel_sv.get();
        let val = 1.0 - val_inv;
        let pure_rgb = hsv_to_rgb(hue_deg, 1.0, 1.0);
        let pure_color = Color::Rgba(pure_rgb[0], pure_rgb[1], pure_rgb[2], 255);
        let picked_rgb = hsv_to_rgb(hue_deg, sat, val);
        let picked_color = Color::Rgba(picked_rgb[0], picked_rgb[1], picked_rgb[2], 255);
        let hex_invalid = parse_hex(&self.wheel_hex.get()).is_none();

        let hue_live = value("wheel-hue", hue_deg, 0.0..=360.0).on_change(Self::wheel_set_hue);
        let ring_control = range("Hue ring", &hue_live, 0.0..=360.0)
            .step(5.0)
            .unit("°")
            .by(Turn::Drag(240.0))
            .face(|at| {
                let mut wheel = drawing(Drawing::new(280.0, 280.0));
                for step in 0..36 {
                    let a0 = (step as f32) * 10.0;
                    let a1 = a0 + 11.0;
                    let [r, g, b] = hsv_to_rgb(f64::from(a0), 1.0, 1.0);
                    wheel = wheel.area(format!("hue-{step}"), |own| {
                        own.ring([140.0, 140.0], (112.0, 134.0), (a0, a1))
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
            });

        let sv_square = point("Saturation and lightness", &self.wheel_sv, [0.0..=1.0, 0.0..=1.0])
            .step([0.05, 0.05])
            .face(|sx, sy| {
                let field_box = stack((
                    column(()).width(share(1.0)).height(share(1.0)).fill([
                        Fill::from(pure_color),
                        Fill::along(
                            0.0,
                            [
                                (0.0, Color::Rgba(255, 255, 255, 255)),
                                (1.0, Color::Rgba(255, 255, 255, 0)),
                            ],
                        ),
                        Fill::along(
                            90.0,
                            [
                                (0.0, Color::Rgba(0, 0, 0, 0)),
                                (1.0, Color::Rgba(0, 0, 0, 255)),
                            ],
                        ),
                    ]),
                    column(())
                        .size(16.0)
                        .corners(Corners::Round)
                        .edge(2.5, Color::ON_PICTURE)
                        .fill(picked_color)
                        .raised()
                        .at(sx.over(0.0, 1.0), sy.over(0.0, 1.0)),
                ))
                .size(124.0)
                .corners(Corners::Control)
                .edge(1.0, Color::EDGE)
                .cuts();

                // Sample embedded inside `point`'s face so saturation & value layers follow
                // immediately without waiting for the add-on roundtrip.
                let live_sample = stack((
                    column(()).width(share(1.0)).height(share(1.0)).fill(pure_color),
                    column(())
                        .width(share(1.0))
                        .height(share(1.0))
                        .fill(Color::Rgba(255, 255, 255, 255))
                        .opacity(sx.over(1.0, 0.0)),
                    column(())
                        .width(share(1.0))
                        .height(share(1.0))
                        .fill(Color::Rgba(0, 0, 0, 255))
                        .opacity(sy.over(0.0, 1.0)),
                ))
                .width(124.0)
                .height(20.0)
                .corners(Corners::Control)
                .edge(1.0, Color::EDGE)
                .cuts();

                column((field_box, live_sample)).gap(6.0).align(Align::Center)
            })
            .on_change(Self::wheel_set_sv);

        let wheel_cluster = column((
            stack((ring_control, sv_square.at(0.5, 0.5))).width(280.0).height(280.0),
            small(hue_live.says("Hue {}° · drag or use arrow keys")).muted().number(),
        ))
        .gap(Space::Small)
        .align(Align::Center);

        let hex_field = field(&self.wheel_hex)
            .named("Hex colour")
            .placeholder("#3B82F6")
            .on_change(Self::wheel_type_hex)
            .on_submit(Self::wheel_type_hex);
        let hex_field = if hex_invalid {
            hex_field.invalid("Enter a 6-digit hex colour such as #3B82F6")
        } else {
            hex_field
        };

        let controls = card((
            heading("Selected colour"),
            row((
                column(())
                    .size(56.0)
                    .corners(Corners::Card)
                    .fill(picked_color)
                    .edge(1.0, Color::EDGE),
                column((
                    label(format_hex(picked_rgb)).number(),
                    small(format!(
                        "RGB {}, {}, {} · H {:.0}° S {:.0}% V {:.0}%",
                        picked_rgb[0],
                        picked_rgb[1],
                        picked_rgb[2],
                        hue_deg,
                        sat * 100.0,
                        val * 100.0
                    ))
                    .muted()
                    .number(),
                ))
                .gap(4.0)
                .grow(),
            ))
            .gap(Space::Medium)
            .align(Align::Center),
            column((small("Hex value").muted(), hex_field)).gap(4.0),
            column((
                small("Quick presets").muted(),
                walk(
                    Walk::Across,
                    [
                        ("Sky", "#3B82F6", Color::Rgba(59, 130, 246, 255)),
                        ("Mint", "#22C55E", Color::Rgba(34, 197, 94, 255)),
                        ("Amber", "#F59E0B", Color::Rgba(245, 158, 11, 255)),
                        ("Coral", "#EF4444", Color::Rgba(239, 68, 68, 255)),
                        ("Violet", "#A855F7", Color::Rgba(168, 85, 247, 255)),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, hex, color))| {
                        let dot = column(()).size(22.0).corners(Corners::Round).fill(color);
                        let face = column(dot).pad(4.0).corners(Corners::Round);
                        pickable(name, self.wheel_preset.get() == i, face)
                            .when(Hover, |own| own.edge(2.0, Color::EDGE))
                            .when(Checked, |own| own.edge(2.0, Tone::Accent))
                            .eases(120)
                            .hint(name)
                            .key(i)
                            .on_click(Self::wheel_pick_preset.with((i, hex)))
                    })
                    .collect::<Vec<_>>(),
                )
                .gap(Space::Tiny),
            ))
            .gap(6.0),
        ))
        .gap(Space::Medium)
        .grow();

        scroll(
            column((
                column((
                    title("Accent Colour Wheel"),
                    small("Drag the hue ring or square, nudge with arrow keys, or type a hex code.")
                        .muted(),
                ))
                .gap(2.0),
                column((wheel_cluster, controls))
                    .gap(Space::Large)
                    .when(wide(660.0), Roomed::across),
            ))
            .gap(Space::Large)
            .pad(Space::Large),
        )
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
    use backspin::contract::view::{On, Value};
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
        page.does("Saturation and lightness", On::Change, Value::Point([0.8, 0.2]));
        assert!(page.sees("H 120°"));

        page.does("Hex colour", On::Change, Value::Text("#EF4444".into()));
        assert!(page.sees("#EF4444"));
    }
}
