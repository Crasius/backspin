//! The user's own keys as the one text their setting holds, a line per key: `k17 8,4,4,4 Up` is the
//! key's code, its place on the board in quarters of a key (from the left, from the top, how wide,
//! how high) and the user's words. `-` in the place is where the key stands on a keyboard. The app
//! writes such a text too, from the overlay it drew itself before.

use backspin::input::{Buttons, Key};

use crate::board::{self, Cap, Cell};

/// The board the keys are arranged on, in quarters of a key.
pub const ROOM: [u8; 2] = [96, 40];
/// The least a side of a key can have, and the longest words on one.
pub const LEAST: u8 = 2;
pub const LONGEST: usize = 12;

const MOUSE: [(Cap, &str); 7] = [
    (Cap::Button(Buttons::LEFT.0), "left"),
    (Cap::Button(Buttons::MIDDLE.0), "middle"),
    (Cap::Button(Buttons::RIGHT.0), "right"),
    (Cap::Button(Buttons::BACK.0), "back"),
    (Cap::Button(Buttons::FORWARD.0), "forward"),
    (Cap::WheelUp, "up"),
    (Cap::WheelDown, "down"),
];

/// A key of the user's with its place and their words for it; without words it reads what stands on
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub cap: Cap,
    pub cell: Cell,
    pub words: String,
}

impl Own {
    /// The key where it stands on a keyboard.
    pub fn at_home(cap: Cap) -> Option<Self> {
        Some(Self { cap, cell: board::home(cap)?, words: String::new() })
    }
}

/// The key's code in the text.
pub fn code(cap: Cap) -> String {
    match cap {
        Cap::Key(key) => format!("k{}", key.0),
        _ => MOUSE.iter().find(|own| own.0 == cap).map_or("", |own| own.1).to_owned(),
    }
}

pub fn cap_of(code: &str) -> Option<Cap> {
    if let Some(cap) = MOUSE.iter().find(|own| own.1 == code) {
        return Some(cap.0);
    }
    code.strip_prefix('k')?.parse().ok().map(|own| Cap::Key(Key(own)))
}

/// The words as they fit on a key.
pub fn words(own: &str) -> String {
    let own: String = own.replace('\n', " ").trim().chars().take(LONGEST).collect();
    own.trim_end().to_owned()
}

/// The keys of the text, each once; a line that says no key is passed over.
pub fn read(text: &str) -> Vec<Own> {
    let mut all: Vec<Own> = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, ' ');
        let Some(cap) = parts.next().and_then(cap_of) else { continue };
        let place = parts.next().unwrap_or("-");
        let Some(cell) = cell(place).or_else(|| board::home(cap)) else { continue };
        if all.iter().all(|own| own.cap != cap) {
            all.push(Own { cap, cell, words: words(parts.next().unwrap_or_default()) });
        }
    }
    all
}

/// `8,4,4,4` as a place on the board.
fn cell(own: &str) -> Option<Cell> {
    let mut sides = own.split(',').map(|side| side.parse::<u8>().ok());
    let mut next = || sides.next().flatten();
    let (x, y, wide, high) = (next()?, next()?, next()?, next()?);
    let (wide, high) = (wide.clamp(LEAST, ROOM[0]), high.clamp(LEAST, ROOM[1]));
    Some(Cell { x: x.min(ROOM[0] - wide), y: y.min(ROOM[1] - high), wide, high })
}

pub fn written(all: &[Own]) -> String {
    let line = |own: &Own| {
        let Cell { x, y, wide, high } = own.cell;
        let is_home = board::home(own.cap) == Some(own.cell);
        let place = if is_home { "-".to_owned() } else { format!("{x},{y},{wide},{high}") };
        format!("{} {place} {}", code(own.cap), own.words).trim_end().to_owned()
    };
    all.iter().map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_read_and_written_as_it_was_and_what_it_cannot_say_is_passed_over() {
        // As the app writes it from the old overlay.
        let text = "k17 8,4,6,4 Go on\nup -";
        let own = read(text);
        assert_eq!(own[0].cell, Cell { x: 8, y: 4, wide: 6, high: 4 });
        assert_eq!((own[0].cap, own[0].words.as_str()), (Cap::Key(Key(17)), "Go on"));
        assert_eq!(Some(own[1].cell), board::home(Cap::WheelUp));
        assert_eq!(written(&own), text);
        let odd = read("k17 200,200,0,99\nk17 -\nnothing\n\nk9999 -\nleft x");
        assert_eq!(odd.len(), 2, "each key once, and none nobody knows: {odd:?}");
        assert_eq!(odd[0].cell, Cell { x: 94, y: 0, wide: 2, high: 40 }, "on the board");
    }
}
