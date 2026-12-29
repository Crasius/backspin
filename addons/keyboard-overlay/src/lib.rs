//! Shows the keys that were pressed over the clip, and how far, where the keyboard measured it.
//!
//! - [`board`]: where the keys stand, and the sets one can pick.
//! - [`look`]: what the user chooses, and what it means.
//! - [`keys`]: how far each key is down at a time.
//! - here: the shapes of it, and the page to pick keys.
//!
//! A key never moves: its place comes from the board alone. A press shows as fill, outline and
//! light, and only the light reaches beyond the key.

mod board;
mod keys;
mod look;

use backspin::input::{Buttons, Key};
use backspin::prelude::*;

use board::{Cap, Cell, SPACE};
use keys::State as Down;
use look::{Font, Keys, Look, Prefs, Rgba, Shows};

/// A key's side and the picture's height the looks are made for.
const KEY: f32 = 44.0;
const HEIGHT: f32 = 1080.0;
/// The letters' size and the room beside them, as shares of a key.
const TEXT: f32 = 0.36;
const BESIDE: f32 = 0.08;
/// The wheel's arrow: half its width and its height, as shares of a key.
const ARROW: (f32, f32) = (0.16, 0.14);
/// From this depth on a key whose outline lights up turns solid.
const SOLID: f32 = 0.9;
/// The bar below a letter: where the letter and the bar stand, how wide it is, how high.
const BAR_LETTER: f32 = 0.42;
const BAR: (f32, f32) = (0.78, 0.56);
const SPACE_BAR: (f32, f32) = (0.5, 0.8);
const BAR_HIGH: f32 = 2.4;
const BAR_REST: Rgba = [0xf1, 0xf1, 0xf3, 51];
/// The sign on the space bar: its width, where it stands, its height.
const SIGN: (f32, f32, f32) = (0.3, 0.6, 1.6);
/// The page, in points: from one key to the next, the gap in it, and the width of a mouse button.
const ON_PAGE: f32 = 36.0;
const GAP: f32 = 4.0;
const BUTTON: f32 = 88.0;
/// The mouse on the page.
const MOUSE: [(Cap, Text); 7] = [
    (Cap::Button(Buttons::LEFT.0), text!("mouse.left")),
    (Cap::Button(Buttons::MIDDLE.0), text!("mouse.middle")),
    (Cap::Button(Buttons::RIGHT.0), text!("mouse.right")),
    (Cap::Button(Buttons::BACK.0), text!("mouse.back")),
    (Cap::Button(Buttons::FORWARD.0), text!("mouse.forward")),
    (Cap::WheelUp, text!("mouse.wheel_up")),
    (Cap::WheelDown, text!("mouse.wheel_down")),
];

#[derive(Default)]
struct KeyboardOverlay {
    own: Saved<Chosen>,
}

/// The keys the user picked.
#[data]
#[derive(Default)]
struct Chosen(Vec<Cap>);

impl Addon for KeyboardOverlay {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page(t!("addon.name"), Self::page);
        app.overlay("keys", t!("overlay"), Self::paint)
            .icon(Icon::KEYBOARD)
            .stands(0.0, 0.93)
            .needs_input();
        app.may(Permission::Input, t!("may.input"));
    }
}

impl KeyboardOverlay {
    fn paint(&self, clip: &Clip, frame: Frame) -> Drawing {
        let Some(about) = input::about(clip) else { return Drawing::default() };
        let prefs = settings_for::<Prefs>(&clip.game);
        let shown = self.shown(prefs.keys);
        let is_recorded = |(cap, _): &(Cap, Cell)| match cap {
            Cap::Key(_) => about.has_keys,
            Cap::Button(_) | Cap::WheelUp | Cap::WheelDown => about.has_mouse,
        };
        if !shown.iter().any(is_recorded) {
            return Drawing::default();
        }
        let past = frame.at - keys::SETTLED;
        let Some(input) = input::between(clip, past, frame.at) else { return Drawing::default() };
        let caps: Vec<Cap> = shown.iter().map(|(cap, _)| *cap).collect();
        let states = keys::states(&input, &caps, frame.at);
        let sheet = Sheet::new(prefs.look(), &shown, frame.height / HEIGHT);
        sheet.draw(&shown, &states, |key| about.name(key).unwrap_or("?").to_owned())
    }

    /// The caps of a set with their places.
    fn shown(&self, keys: Keys) -> Vec<(Cap, Cell)> {
        let mut all = board::all();
        match board::set(keys) {
            Some(set) => {
                all.retain(|(cap, _)| matches!(cap, Cap::Key(key) if set.contains(&key.0)));
            }
            None => self.own.read(|own| all.retain(|(cap, _)| own.0.contains(cap))),
        }
        all
    }

    // The page.

    fn page(&self) -> View {
        let keys = settings::<Prefs>().keys;
        let shown = self.shown(keys);
        let is_shown = |cap: Cap| shown.iter().any(|(own, _)| *own == cap);
        let all = board::all();
        let rows = (0..6).map(|line_of| {
            let own = all
                .iter()
                .filter(|(cap, cell)| cell.y == line_of * 4 && matches!(cap, Cap::Key(_)));
            let mut end = 0;
            let mut line = Vec::new();
            for (cap, cell) in own {
                if cell.x > end {
                    line.push(column(()).width(wide(cell.x - end)));
                }
                if let Cap::Key(key) = cap {
                    let own = Self::key(*cap, &page_name(*key), is_shown(*cap));
                    line.push(own.width(wide(cell.wide)));
                }
                end = cell.x + cell.wide;
            }
            row(line).gap(Space::Tiny)
        });
        let mouse =
            MOUSE.map(|(cap, name)| Self::key(cap, name.get(), is_shown(cap)).width(BUTTON));
        column((
            small(t!("page.how")).muted(),
            column(rows.collect::<Vec<_>>()).gap(Space::Tiny),
            small(t!("page.mouse")).muted(),
            row(Vec::from(mouse)).gap(Space::Tiny),
        ))
    }

    fn key(cap: Cap, name: &str, is_shown: bool) -> View {
        card((spacer(), small(name).one_line(), spacer()))
            .align(Align::Center)
            .gap(Space::None)
            .pad(Space::None)
            .height(ON_PAGE - GAP)
            .selected(is_shown)
            .hint(name)
            .on_click(Self::toggle.with(cap))
    }

    /// The first click on a set makes it the user's own.
    fn toggle(&self, cap: Cap) {
        let keys = settings::<Prefs>().keys;
        let mut own: Vec<Cap> = self.shown(keys).into_iter().map(|(cap, _)| cap).collect();
        if own.contains(&cap) {
            own.retain(|other| *other != cap);
        } else {
            own.push(cap);
        }
        self.own.set(Chosen(own));
        if keys != Keys::Own {
            change_settings(|prefs: &mut Prefs| prefs.keys = Keys::Own);
        }
    }
}

/// So many quarters of a key on the page, without the gap after them.
fn wide(quarters: u8) -> f32 {
    f32::from(quarters) * ON_PAGE / 4.0 - GAP
}

/// What a key is called on the page, where no clip says what stands on it: as on a US board.
fn page_name(key: Key) -> String {
    const LETTERS: [(u16, &str); 4] = [
        (0x02, "1234567890-="),
        (0x10, "QWERTYUIOP[]"),
        (0x1E, "ASDFGHJKL;'"),
        (0x2C, "ZXCVBNM,./"),
    ];
    let code = key.0;
    for (first, letters) in LETTERS {
        let at = code.checked_sub(first).map(usize::from);
        if let Some(letter) = at.and_then(|at| letters.chars().nth(at)) {
            return letter.to_string();
        }
    }
    let name = match code {
        0x01 => "Esc",
        0x29 => "`",
        0x2B => "\\",
        0x0E => "Back",
        0x0F => "Tab",
        0x3A => t!("key.caps"),
        0x1C => "Enter",
        0x2A | 0x36 => t!("key.shift"),
        0x1D | 0x801D => t!("key.ctrl"),
        0x38 | 0x8038 => "Alt",
        0x805B | 0x805C => "Win",
        0x805D => t!("key.menu"),
        0x39 => t!("key.space"),
        0x8048 => "↑",
        0x8050 => "↓",
        0x804B => "←",
        0x804D => "→",
        0x3B..=0x44 => return format!("F{}", code - 0x3A),
        0x57 | 0x58 => return format!("F{}", code - 0x57 + 11),
        _ => "?",
    };
    name.to_owned()
}

const fn color([red, green, blue, alpha]: Rgba) -> Color {
    Color::Rgba(red, green, blue, alpha)
}

/// `from` on its way to `to`.
fn mixed(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let mut own = [0; 4];
    for (own, (from, to)) in own.iter_mut().zip(from.into_iter().zip(to)) {
        *own = byte(f32::from(from) + (f32::from(to) - f32::from(from)) * part);
    }
    own
}

fn byte(own: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let byte = own.clamp(0.0, 255.0).round() as u8;
    byte
}

fn fainter([red, green, blue, alpha]: Rgba, part: f32) -> Rgba {
    [red, green, blue, byte(f32::from(alpha) * part)]
}

/// The keys as one drawing.
struct Sheet {
    look: Look,
    /// Pixels per pixel of the look, and a quarter of a key.
    scale: f32,
    quarter: f32,
    /// The board's place that stands at the drawing's corner.
    corner: [f32; 2],
    size: [f32; 2],
}

/// One cap on its way into the drawing.
struct Pen<'a> {
    look: &'a Look,
    scale: f32,
    at: [f32; 2],
    size: [f32; 2],
    cap: Cap,
    name: String,
    down: Down,
}

impl Sheet {
    fn new(look: Look, shown: &[(Cap, Cell)], scale: f32) -> Self {
        let quarter = KEY * scale / 4.0;
        let side = |own: fn(&Cell) -> [u8; 2]| shown.iter().map(move |(_, cell)| own(cell));
        let least = |axis: usize| side(|cell| [cell.x, cell.y]).map(|own| own[axis]).min();
        let most = |axis: usize| {
            side(|cell| [cell.x + cell.wide, cell.y + cell.high]).map(|own| own[axis]).max()
        };
        // What reaches beyond the keys needs room in the drawing.
        let beyond = look.beyond.max(look.reach) * scale;
        let corner = [0, 1].map(|axis| f32::from(least(axis).unwrap_or(0)) * quarter - beyond);
        let end = [0, 1].map(|axis| f32::from(most(axis).unwrap_or(0)) * quarter + beyond);
        Self { look, scale, quarter, corner, size: [end[0] - corner[0], end[1] - corner[1]] }
    }

    fn draw(
        &self,
        shown: &[(Cap, Cell)],
        states: &[Down],
        name: impl Fn(input::Key) -> String,
    ) -> Drawing {
        let (look, scale) = (&self.look, self.scale);
        let mut drawing = Drawing::new(self.size[0], self.size[1]);
        if look.plate[3] > 0 {
            let edge = (look.reach - look.beyond).max(0.0) * scale;
            let size = self.size.map(|own| own - 2.0 * edge);
            drawing = drawing.rect([edge; 2], size, 10.0 * scale, color(look.plate));
        }
        let inset = look.gap * scale / 2.0;
        for (&(cap, cell), &down) in shown.iter().zip(states) {
            let place =
                |own: u8, axis: usize| f32::from(own) * self.quarter - self.corner[axis] + inset;
            let side = |own: u8| f32::from(own) * self.quarter - 2.0 * inset;
            let pen = Pen {
                look,
                scale,
                at: [place(cell.x, 0), place(cell.y, 1)],
                size: [side(cell.wide), side(cell.high)],
                cap,
                name: match cap {
                    Cap::Key(key) => name(key),
                    Cap::Button(button) => board::button_name(button).to_owned(),
                    Cap::WheelUp | Cap::WheelDown => String::new(),
                },
                down,
            };
            match look.shows {
                Shows::Fill => pen.fill(&mut drawing.shapes),
                Shows::Edge => pen.edge(&mut drawing.shapes),
                Shows::Bar => pen.bar(&mut drawing.shapes),
            }
        }
        drawing
    }
}

impl Pen<'_> {
    fn is_space(&self) -> bool {
        self.cap == Cap::Key(SPACE) && self.percent().is_none()
    }

    /// What it reads in place of its letter.
    fn percent(&self) -> Option<String> {
        let depth = self.down.depth;
        let is_partly = self.look.percent && self.down.is_measured && depth > 0.02 && depth < 0.995;
        is_partly.then(|| format!("{:.0}%", depth * 100.0))
    }

    fn plate(&self, own: Rgba) -> Option<Shape> {
        let (at, size, round) = (self.at, self.size, self.look.corners * self.scale);
        let shape = Shape::Rect { at, size, round, fill: Some(color(own)), line: None };
        (own[3] > 0).then_some(shape)
    }

    /// The line inside the key's edge.
    fn outline(&self, width: f32, own: Rgba) -> Option<Shape> {
        let line = (width * self.scale).max(1.0);
        let shape = Shape::Rect {
            at: self.at.map(|own| own + line / 2.0),
            size: self.size.map(|own| own - line),
            round: (self.look.corners * self.scale - line / 2.0).max(0.0),
            fill: None,
            line: Some((line, color(own))),
        };
        (width > 0.0 && own[3] > 0).then_some(shape)
    }

    /// The outline between rest and pressed.
    fn pressed_outline(&self) -> Option<Shape> {
        let (rest, pressed, press) = (&self.look.rest, &self.look.pressed, self.down.press);
        let width = rest.width + (pressed.width - rest.width) * press;
        self.outline(width, mixed(rest.outline, pressed.outline, press))
    }

    fn glow(&self) -> Option<Shape> {
        let own = fainter(self.look.glow, self.down.press);
        let (at, size) = (self.at, self.size);
        let (round, reach) = (self.look.corners * self.scale, self.look.reach * self.scale);
        let shape = Shape::Glow { at, size, round, reach, color: color(own) };
        (reach > 0.0 && own[3] > 0).then_some(shape)
    }

    /// `shapes` between two heights of the key.
    fn cut(&self, from: f32, to: f32, shapes: Vec<Shape>) -> Shape {
        let at = [self.at[0], self.at[1] + from * self.size[1]];
        Shape::Cut { at, size: [self.size[0], (to - from) * self.size[1]], shapes }
    }

    /// A level bar in the middle of the key: how wide, where, how high.
    fn level(&self, wide: f32, down: f32, high: f32) -> ([f32; 2], [f32; 2]) {
        let size = [wide * self.size[0], (high * self.scale).max(2.0)];
        let at = [
            self.at[0] + (self.size[0] - size[0]) / 2.0,
            self.at[1] + down * self.size[1] - size[1] / 2.0,
        ];
        (at, size)
    }

    /// What the key reads, with the middle of its letters `down` the key.
    fn letter(&self, down: f32, own: Rgba) -> Option<Shape> {
        if own[3] == 0 {
            return None;
        }
        let (key, color) = (KEY * self.scale, color(own));
        let center = [self.at[0] + self.size[0] / 2.0, self.at[1] + down * self.size[1]];
        if matches!(self.cap, Cap::WheelUp | Cap::WheelDown) {
            let (half, high) = (ARROW.0 * key, ARROW.1 * key / 2.0);
            let high = if self.cap == Cap::WheelUp { high } else { -high };
            let [x, y] = center;
            let points = vec![[x - half, y + high], [x + half, y + high], [x, y - high]];
            return Some(Shape::Polygon { points, fill: color });
        }
        if self.is_space() {
            let (at, size) = self.level(SIGN.0, SIGN.1, SIGN.2);
            return Some(Shape::Rect {
                at,
                size,
                round: size[1] / 2.0,
                fill: Some(color),
                line: None,
            });
        }
        Some(Shape::Word {
            center,
            text: self.percent().unwrap_or_else(|| self.name.clone()),
            size: TEXT * key,
            most: (self.size[0] - 2.0 * BESIDE * key).max(1.0),
            color,
            face: match self.look.font {
                Font::Inter => Face::App,
                Font::Bahnschrift => Face::Narrow,
                Font::SegoeUi => Face::Plain,
            },
            is_bold: self.look.is_bold,
        })
    }

    /// The key fills up from below, and its letter changes its colour where it is filled.
    fn fill(&self, out: &mut Vec<Shape>) {
        let (rest, pressed, depth) = (&self.look.rest, &self.look.pressed, self.down.depth);
        out.extend(self.plate(rest.key));
        if depth <= 0.0 {
            out.extend(self.pressed_outline());
            out.extend(self.glow());
            out.extend(self.letter(0.5, rest.text));
            return;
        }
        let full = self.plate(pressed.key).into_iter().chain(self.letter(0.5, pressed.text));
        if depth >= 1.0 {
            out.extend(full);
        } else {
            out.push(self.cut(0.0, 1.0 - depth, self.letter(0.5, rest.text).into_iter().collect()));
            out.push(self.cut(1.0 - depth, 1.0, full.collect()));
        }
        out.extend(self.pressed_outline());
        out.extend(self.glow());
    }

    /// The outline lights up from below; the key turns solid as it reaches the ground.
    fn edge(&self, out: &mut Vec<Shape>) {
        let (rest, pressed, depth) = (&self.look.rest, &self.look.pressed, self.down.depth);
        let solid = ((depth - SOLID) / (1.0 - SOLID)).clamp(0.0, 1.0);
        out.extend(self.plate(rest.key));
        out.extend(self.plate(fainter(pressed.key, solid)));
        out.extend(self.outline(rest.width, rest.outline));
        if let Some(lit) = self.outline(pressed.width, pressed.outline).filter(|_| depth > 0.0) {
            out.push(if depth < 1.0 { self.cut(1.0 - depth, 1.0, vec![lit]) } else { lit });
        }
        out.extend(self.glow());
        let mut text = mixed(rest.text, pressed.text, solid);
        let missing = 255.0 - f32::from(text[3]);
        text[3] = byte(f32::from(text[3]) + missing * self.down.press * (1.0 - solid));
        out.extend(self.letter(0.5, text));
    }

    /// A bar below the letter fills from the left.
    fn bar(&self, out: &mut Vec<Shape>) {
        let (rest, pressed, down) = (&self.look.rest, &self.look.pressed, self.down);
        out.extend(self.plate(rest.key));
        out.extend(self.pressed_outline());
        out.extend(self.glow());
        let is_space = self.is_space();
        let (place, wide) = if is_space { SPACE_BAR } else { BAR };
        let (at, size) = self.level(wide, place, BAR_HIGH);
        let bar = |size: [f32; 2], own: Rgba| Shape::Rect {
            at,
            size,
            round: 0.0,
            fill: Some(color(own)),
            line: None,
        };
        out.push(bar(size, BAR_REST));
        if down.depth > 0.0 {
            out.push(bar([size[0] * down.depth.min(1.0), size[1]], pressed.key));
        }
        if !is_space {
            out.extend(self.letter(BAR_LETTER, mixed(rest.text, pressed.text, down.press)));
        }
    }
}

backspin::export!(KeyboardOverlay);

#[cfg(test)]
mod tests;
