//! What every scene draws with: shapes on a frame ([`Brush`]), a game's colours ([`Look`]), and
//! the time and chance of a clip ([`Scene`]).

use resvg::tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

pub const WIDE: u32 = 1_280;
pub const HIGH: u32 = 720;

/// Red, green and blue from 0 to 1.
pub type Rgb = [f32; 3];

const fn hex(rgb: u32) -> Rgb {
    let [_, red, green, blue] = rgb.to_be_bytes();
    [red as f32 / 255.0, green as f32 / 255.0, blue as f32 / 255.0]
}

pub fn mix(a: Rgb, b: Rgb, part: f32) -> Rgb {
    let part = part.clamp(0.0, 1.0);
    std::array::from_fn(|at| a[at] + (b[at] - a[at]) * part)
}

/// From 0 at `from` to 1 at `to`, slow at both ends.
pub fn ease(value: f32, from: f32, to: f32) -> f32 {
    let part = ((value - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// What a game is played like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Through the eyes of one who runs.
    Shooter,
    /// From above.
    Arena,
    /// Balls on a wall.
    Range,
}

/// How a game looks here.
pub struct Look {
    pub kind: Kind,
    pub sky: [Rgb; 2],
    pub ground: Rgb,
    pub block: Rgb,
    /// The player's own colour and that of the others.
    pub own: Rgb,
    pub foe: Rgb,
}

impl Look {
    pub fn of(game: &str) -> Self {
        let look = |kind, [top, low, ground, block, own, foe]: [u32; 6]| Self {
            kind,
            sky: [hex(top), hex(low)],
            ground: hex(ground),
            block: hex(block),
            own: hex(own),
            foe: hex(foe),
        };
        use Kind::{Arena, Range, Shooter};
        match game {
            "cs2" => look(
                Shooter,
                [0x7F_A8_C9, 0xE8_D9_B5, 0xB9_9A_6B, 0xC8_A9_7A, 0xF2_B0_3D, 0xD9_4F_30],
            ),
            "valorant" => look(
                Shooter,
                [0x1D_2B_4A, 0x5E_7F_A3, 0x3B_4C_5E, 0x8F_A5_B2, 0x4F_E0_C8, 0xFF_46_55],
            ),
            "apex-legends" => look(
                Shooter,
                [0x4C_2A_4F, 0xF0_8A_5D, 0x6E_3F_35, 0xA8_5B_42, 0x5F_D0_FF, 0xFF_D1_4A],
            ),
            "battlefield-6" => look(
                Shooter,
                [0x3A_4A_52, 0x9F_B2_B0, 0x55_5B_4E, 0x74_7C_70, 0x66_C2_FF, 0xFF_7A_33],
            ),
            "overwatch" => look(
                Shooter,
                [0x3C_8D_E0, 0xCF_EC_FF, 0x8F_B7_C9, 0xF1_F4_F6, 0xFF_9C_1A, 0xE0_3A_5C],
            ),
            "the-finals" => look(
                Shooter,
                [0xF5_D5_47, 0xFF_F3_C2, 0xD8_D2_C4, 0xF4_F1_EA, 0xE0_2B_4B, 0x2B_6C_F0],
            ),
            "deadlock" => look(
                Shooter,
                [0x15_1A_2B, 0x6B_4A_3A, 0x3A_2F_2C, 0x5D_4A_3E, 0xF0_B3_5A, 0x53_C7_8E],
            ),
            "league-of-legends" => look(
                Arena,
                [0x14_2A_24, 0x1C_3D_33, 0x2F_5B_3C, 0x1D_40_30, 0x58_B7_FF, 0xF0_4E_58],
            ),
            "dota-2" => look(
                Arena,
                [0x1E_1A_22, 0x34_28_2A, 0x4E_4A_2C, 0x30_36_22, 0x7E_E0_5A, 0xE8_4A_2F],
            ),
            "kovaaks" => look(
                Range,
                [0x20_24_2C, 0x39_41_4F, 0x2A_2F_39, 0x4A_54_66, 0xF4_F6_FA, 0xFF_6A_3D],
            ),
            "aimlab" => look(
                Range,
                [0x0E_2A_38, 0x17_4B_60, 0x10_34_44, 0x2B_6B_82, 0xEA_FB_FF, 0x35_E0_D0],
            ),
            _ => {
                let turn =
                    chance(0, game.bytes().fold(7, |all, own| all * 31 % 65_521 + u32::from(own)));
                let hue = |by: f32, light: f32| hue(turn + by, light);
                Self {
                    kind: Shooter,
                    sky: [hue(0.0, 0.25), hue(0.08, 0.7)],
                    ground: hue(0.1, 0.35),
                    block: hue(0.05, 0.55),
                    own: hue(0.5, 0.9),
                    foe: hue(0.35, 0.8),
                }
            }
        }
    }
}

/// A colour of the wheel, `turn` of the way around.
fn hue(turn: f32, light: f32) -> Rgb {
    let wave = |by: f32| 0.5 + 0.5 * (std::f32::consts::TAU * (turn + by)).cos();
    [0.0, 0.67, 0.33].map(|by| light * (0.45 + 0.55 * wave(by)))
}

/// A number from 0 to 1 that `seed` and `at` alone decide.
pub fn chance(seed: u32, at: u32) -> f32 {
    let mut z = (u64::from(seed) << 32 | u64::from(at)).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1_u32 << 24) as f32
}

/// One time of a clip.
pub struct Scene<'a> {
    pub seed: u32,
    pub time: f32,
    pub moments: &'a [f32],
}

impl Scene<'_> {
    pub fn chance(&self, at: u32) -> f32 {
        chance(self.seed, at)
    }

    /// The moments with their numbers and how long ago each was; below zero it is still to come.
    pub fn ago(&self) -> impl Iterator<Item = (u32, f32)> {
        (0..).zip(self.moments).map(|(number, at)| (number, self.time - at))
    }

    /// How far the picture is thrown off by what just happened.
    pub fn shake(&self) -> [f32; 2] {
        let near = self.ago().map(|(_, ago)| ago).filter(|ago| (0.0..0.35).contains(ago));
        let force = near.map(|ago| 1.0 - ago / 0.35).fold(0.0, f32::max);
        [(self.time * 91.0).sin() * 9.0 * force, (self.time * 77.0).cos() * 7.0 * force]
    }
}

/// A frame while it is drawn.
pub struct Brush {
    pixels: Pixmap,
    /// Moves everything drawn from here on.
    pub shift: [f32; 2],
}

fn color(rgb: Rgb, alpha: f32) -> Color {
    let [red, green, blue] = rgb.map(|value| value.clamp(0.0, 1.0));
    Color::from_rgba(red, green, blue, alpha.clamp(0.0, 1.0)).unwrap_or(Color::BLACK)
}

fn plain(rgb: Rgb, alpha: f32) -> Paint<'static> {
    let shader = Shader::SolidColor(color(rgb, alpha));
    Paint { shader, anti_alias: true, ..Paint::default() }
}

impl Brush {
    pub fn new() -> Self {
        #[expect(clippy::expect_used, reason = "the size is a constant")]
        let pixels = Pixmap::new(WIDE, HIGH).expect("a frame has a size");
        Self { pixels, shift: [0.0; 2] }
    }

    /// Red, green, blue and alpha of every pixel.
    pub fn finish(self) -> Vec<u8> {
        self.pixels.take()
    }

    fn place(&self) -> Transform {
        Transform::from_translate(self.shift[0], self.shift[1])
    }

    pub fn shape(&mut self, points: &[[f32; 2]], rgb: Rgb, alpha: f32) {
        let mut path = PathBuilder::new();
        for (at, [x, y]) in points.iter().enumerate() {
            if at == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) }
        }
        path.close();
        if let Some(path) = path.finish() {
            let place = self.place();
            let paint = plain(rgb, alpha);
            self.pixels.fill_path(&path, &paint, FillRule::Winding, place, None);
        }
    }

    pub fn circle(&mut self, [x, y]: [f32; 2], radius: f32, rgb: Rgb, alpha: f32) {
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
            let place = self.place();
            let paint = plain(rgb, alpha);
            self.pixels.fill_path(&path, &paint, FillRule::Winding, place, None);
        }
    }

    pub fn ring(&mut self, [x, y]: [f32; 2], radius: f32, width: f32, (rgb, alpha): (Rgb, f32)) {
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
            let place = self.place();
            let stroke = Stroke { width, ..Stroke::default() };
            self.pixels.stroke_path(&path, &plain(rgb, alpha), &stroke, place, None);
        }
    }

    pub fn line(&mut self, [a, b]: [[f32; 2]; 2], width: f32, (rgb, alpha): (Rgb, f32)) {
        let mut path = PathBuilder::new();
        path.move_to(a[0], a[1]);
        path.line_to(b[0], b[1]);
        if let Some(path) = path.finish() {
            let place = self.place();
            let stroke = Stroke { width, ..Stroke::default() };
            self.pixels.stroke_path(&path, &plain(rgb, alpha), &stroke, place, None);
        }
    }

    pub fn bar(&mut self, [x, y, wide, high]: [f32; 4], rgb: Rgb, alpha: f32) {
        self.shape(&[[x, y], [x + wide, y], [x + wide, y + high], [x, y + high]], rgb, alpha);
    }

    /// The rows from `top` to `low` from one colour to another, whatever the shift.
    pub fn fade(&mut self, [top, low]: [f32; 2], [from, to]: [Rgb; 2]) {
        let stops =
            vec![GradientStop::new(0.0, color(from, 1.0)), GradientStop::new(1.0, color(to, 1.0))];
        let ends = [Point::from_xy(0.0, top), Point::from_xy(0.0, low)];
        let whole = Transform::identity();
        let shader = LinearGradient::new(ends[0], ends[1], stops, SpreadMode::Pad, whole);
        let rect = Rect::from_ltrb(0.0, top, WIDE as f32, low);
        if let (Some(shader), Some(rect)) = (shader, rect) {
            let paint = Paint { shader, ..Paint::default() };
            self.pixels.fill_rect(rect, &paint, whole, None);
        }
    }

    /// Light that fades from its middle.
    pub fn glow(&mut self, [x, y]: [f32; 2], radius: f32, rgb: Rgb, alpha: f32) {
        let stops = vec![
            GradientStop::new(0.0, color(rgb, alpha)),
            GradientStop::new(1.0, color(rgb, 0.0)),
        ];
        let middle = Point::from_xy(x, y);
        let whole = Transform::identity();
        let shader =
            RadialGradient::new(middle, 0.0, middle, radius, stops, SpreadMode::Pad, whole);
        let path = PathBuilder::from_circle(x, y, radius);
        if let (Some(shader), Some(path)) = (shader, path) {
            let paint = Paint { shader, anti_alias: true, ..Paint::default() };
            let place = self.place();
            self.pixels.fill_path(&path, &paint, FillRule::Winding, place, None);
        }
    }

    /// Splinters of something that broke `ago` seconds ago at `at`, as large as `size`.
    pub fn splinters(&mut self, at: [f32; 2], (ago, size): (f32, f32), rgb: Rgb, seed: u32) {
        let left = 1.0 - ago / 0.8;
        if !(0.0..=1.0).contains(&left) {
            return;
        }
        for number in 0..18 {
            let own = |what: u32| chance(seed, number * 8 + what);
            let angle = own(0) * std::f32::consts::TAU;
            let far = size * (0.3 + 1.7 * own(1)) * (1.0 - (1.0 - ago / 0.8).powi(3));
            let fall = size * 1.6 * ago * ago;
            let middle = [at[0] + angle.cos() * far, at[1] + angle.sin() * far + fall];
            let turn = angle + ago * 9.0 * (own(2) - 0.5);
            let side = size * (0.08 + 0.16 * own(3)) * left;
            let corner = |by: f32| {
                [middle[0] + (turn + by).cos() * side, middle[1] + (turn + by).sin() * side]
            };
            let bright = mix(rgb, [1.0; 3], own(4) * 0.5);
            self.shape(&[corner(0.0), corner(2.2), corner(3.9)], bright, left);
        }
    }

    /// The crosshair, and the mark of a hit `hit` seconds ago.
    pub fn cross(&mut self, [x, y]: [f32; 2], look: &Look, hit: Option<f32>) {
        for [dx, dy] in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let ends = [[x + dx * 6.0, y + dy * 6.0], [x + dx * 15.0, y + dy * 15.0]];
            self.line(ends, 4.0, ([0.0; 3], 0.45));
            self.line(ends, 2.0, (mix(look.own, [1.0; 3], 0.4), 1.0));
        }
        let Some(left) = hit.map(|ago| 1.0 - ago / 0.4).filter(|left| *left > 0.0) else { return };
        for [dx, dy] in [[1.0, 1.0], [-1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]] {
            let (near, far) = (12.0, 24.0 + 6.0 * (1.0 - left));
            let ends = [[x + dx * near, y + dy * near], [x + dx * far, y + dy * far]];
            self.line(ends, 3.5, (mix(look.foe, [1.0; 3], 0.35), left));
        }
    }

    /// The bars and tiles a game lays over its picture.
    pub fn overlay(&mut self, look: &Look, scene: &Scene<'_>) {
        self.shift = [0.0; 2];
        let life = 0.35 + 0.6 * (scene.time * 0.35 + scene.chance(900) * 6.0).sin().abs();
        self.bar([48.0, 656.0, 260.0, 18.0], [0.0; 3], 0.45);
        self.bar([50.0, 658.0, 256.0 * life, 14.0], mix(look.own, [1.0; 3], 0.25), 0.95);
        for tile in 0..4 {
            let left = 1_022.0 + tile as f32 * 54.0;
            self.bar([left, 636.0, 44.0, 44.0], [0.0; 3], 0.45);
            let full = (scene.time * 0.22 + scene.chance(910 + tile)).fract();
            let high = 40.0 * full;
            self.bar([left + 2.0, 678.0 - high, 40.0, high], look.own, 0.3 + 0.4 * full);
        }
        // One line at the upper right for each thing that happened.
        let told = scene.ago().filter(|(_, ago)| (0.0..4.0).contains(ago));
        for (row, (_, ago)) in told.collect::<Vec<_>>().into_iter().rev().enumerate() {
            let shown = ease(ago, 0.0, 0.2) * (1.0 - ease(ago, 3.5, 4.0));
            let (left, top) = (1_010.0 + 60.0 * (1.0 - shown), 44.0 + row as f32 * 38.0);
            self.bar([left, top, 222.0, 30.0], [0.0; 3], 0.5 * shown);
            self.bar([left + 10.0, top + 11.0, 78.0, 8.0], look.own, shown);
            self.circle([left + 111.0, top + 15.0], 6.0, [1.0; 3], 0.9 * shown);
            self.bar([left + 134.0, top + 11.0, 74.0, 8.0], look.foe, shown);
        }
    }
}
