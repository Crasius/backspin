//! Words of which each piece is set its own way, on lines of writing they share.
//!
//! - **A line** is as high as the highest of its pieces, and all of them stand on one line of
//!   writing. It breaks as a text of one piece does ([`crate::text`]): at the spaces, wherever the
//!   pieces end, and a word that is wider than the room anywhere.
//! - **What a piece has beside its letters** takes room in the line: its icon and the pad of its
//!   ground before them and after them, and the room of the widest it comes to.

use std::ops::Range;

use bsp_view::Piece;
use bsp_view::look::{PIECE_GAP, PIECE_ICON, PIECE_PAD};
use resvg::tiny_skia::{Path, PathBuilder};

use crate::text::{Glyph, Set, Words};

/// A piece, how it is set, and the file of its face where it is not the app's.
pub(crate) type Own<'a> = (&'a Piece<'a>, Set, Option<&'static str>);

/// A letter on its line.
#[derive(Clone, Copy)]
struct Letter {
    piece: usize,
    /// Nothing for a piece without letters, which still has its place.
    glyph: Option<Glyph>,
    /// The room before it, and its own.
    lead: f32,
    wide: f32,
    is: Is,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    Letter,
    Space,
    /// Where the add-on breaks the line.
    Break,
    /// The ellipsis of a line that was cut. It belongs to no piece.
    Dots,
}

struct Row {
    letters: Vec<Letter>,
    wide: f32,
    top: f32,
    high: f32,
    /// How far below its top it is written.
    base: f32,
}

/// Words laid out in lines, told from the left top corner of their room.
pub(crate) struct Laid {
    rows: Vec<Row>,
    pub size: [f32; 2],
}

/// The letters of one piece on one line.
pub(crate) struct Part {
    pub piece: usize,
    /// It is the first of its piece, before which its icon stands.
    pub is_first: bool,
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// How far below the top of the words it is written.
    pub base: f32,
    pub path: Option<Path>,
}

/// The side of the icon of a piece.
pub(crate) fn side(set: Set) -> f32 {
    set.size * PIECE_ICON
}

/// The room before the letters of a piece, and the least after them.
fn beside((piece, set, _): &Own<'_>) -> (f32, f32) {
    let pad = if piece.fill.is_some() { PIECE_PAD } else { 0.0 };
    let icon = piece.icon.map_or(0.0, |_| side(*set) + PIECE_GAP);
    (pad + icon, pad)
}

fn wide(letters: &[Letter]) -> f32 {
    letters.iter().map(|own| own.lead + own.wide).sum()
}

/// All letters in their order, and what stands after the last of them: its ground, and the room it
/// keeps for longer words.
fn letters(words: &mut Words, pieces: &[Own<'_>]) -> (Vec<Letter>, [f32; 2]) {
    let (mut all, mut lead, mut last) = (Vec::new(), 0.0, [0.0; 2]);
    for (at, own) in pieces.iter().enumerate() {
        let (piece, set, file) = own;
        words.begin_with(*file);
        let (before, after) = beside(own);
        lead += before;
        let first = all.len();
        for (line, text) in piece.text.split('\n').enumerate() {
            let letter = |glyph, wide, is| Letter { piece: at, glyph, lead: 0.0, wide, is };
            if line > 0 {
                all.push(letter(None, 0.0, Is::Break));
            }
            all.extend(words.spaced(text, *set).iter().map(|glyph| {
                let next = text.get(glyph.byte..).and_then(|rest| rest.chars().next());
                let is_space = next.is_some_and(char::is_whitespace);
                let is = if is_space { Is::Space } else { Is::Letter };
                letter(Some(*glyph), glyph.advance * set.size, is)
            }));
        }
        if all.len() == first {
            all.push(Letter { piece: at, glyph: None, lead: 0.0, wide: 0.0, is: Is::Letter });
        }
        let own = all.get(first..).map_or(0.0, wide);
        if let Some(first) = all.get_mut(first) {
            first.lead = lead;
        }
        let most: f32 = words.spaced(&piece.widest, *set).iter().map(|own| own.advance).sum();
        last = [after, (most * set.size - own).max(0.0)];
        lead = last[0] + last[1];
    }
    words.begin_with(None);
    (all, last)
}

/// Where the lines of `all` begin and end in a room, those of a word that is too wide anywhere.
fn broken(all: &[Letter], room: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut long, mut after_space) = (0, 0.0, None);
    for (at, own) in all.iter().enumerate() {
        let need = own.lead + own.wide;
        match own.is {
            Is::Break => {
                lines.push(start..at);
                (start, long, after_space) = (at + 1, 0.0, None);
                continue;
            }
            Is::Space => after_space = Some(at + 1),
            Is::Letter | Is::Dots => {
                if long + need > room && at > start {
                    let next = after_space.filter(|next| *next > start).unwrap_or(at);
                    lines.push(start..next);
                    (start, after_space) = (next, None);
                    long = all.get(start..at).map_or(0.0, wide);
                }
            }
        }
        long += need;
    }
    lines.push(start..all.len());
    lines
}

/// As many letters as fit into `room` before an ellipsis, which is set as the last of them is.
fn cut(words: &mut Words, pieces: &[Own<'_>], line: &mut Vec<Letter>, room: f32) {
    let mut last = line.first().map_or(0, |own| own.piece);
    loop {
        if let Some(own) = line.last() {
            last = own.piece;
        }
        let Some((_, set, file)) = pieces.get(last) else { return };
        words.begin_with(*file);
        let dots = words.spaced("…", *set);
        words.begin_with(None);
        let more: f32 = dots.iter().map(|own| own.advance * set.size).sum();
        if line.is_empty() || wide(line) + more <= room {
            line.extend(dots.iter().map(|glyph| Letter {
                piece: last,
                glyph: Some(*glyph),
                lead: 0.0,
                wide: glyph.advance * set.size,
                is: Is::Dots,
            }));
            return;
        }
        line.pop();
    }
}

/// Lays `pieces` out in a room `room` wide: in one line, cut where it is too long, or in as many as
/// they need and no more than `most`.
pub(crate) fn lay(
    words: &mut Words,
    pieces: &[Own<'_>],
    room: f32,
    (is_one_line, most): (bool, usize),
) -> Laid {
    let (all, [after, kept]) = letters(words, pieces);
    let room = room - after - kept;
    let mut heights = Vec::with_capacity(pieces.len());
    for (_, set, file) in pieces {
        words.begin_with(*file);
        let base = words.baseline(*set);
        heights.push((base, set.line - base));
    }
    words.begin_with(None);
    let mut lines = if is_one_line {
        vec![all.into_iter().filter(|own| own.is != Is::Break).collect::<Vec<_>>()]
    } else {
        let lines = broken(&all, room).into_iter();
        lines.map(|line| all.get(line).unwrap_or_default().to_vec()).collect()
    };
    let most = most.max(1);
    let has_more = lines.len() > most;
    lines.truncate(most);
    let count = lines.len();
    let (mut rows, mut size) = (Vec::with_capacity(count), [0.0_f32; 2]);
    for (number, mut letters) in lines.into_iter().enumerate() {
        if (is_one_line && wide(&letters) > room) || (has_more && number + 1 == count) {
            cut(words, pieces, &mut letters, room);
        }
        // Spaces a line ends with take no room; the ones all of it ends with do.
        while number + 1 < count && letters.last().is_some_and(|own| own.is == Is::Space) {
            letters.pop();
        }
        let of = |own: usize| heights.get(own).copied().unwrap_or_default();
        let (base, below) = letters
            .iter()
            .map(|own| of(own.piece))
            .fold(letters.first().map_or_else(|| of(0), |own| of(own.piece)), |own, next| {
                (own.0.max(next.0), own.1.max(next.1))
            });
        // In the middle and at the end stands what is read, not the room it keeps.
        let ground = if number + 1 == count { after } else { 0.0 };
        let row =
            Row { wide: wide(&letters) + ground, letters, top: size[1], high: base + below, base };
        size = [size[0].max(row.wide), size[1] + row.high];
        rows.push(row);
    }
    size[0] += kept;
    Laid { rows, size }
}

impl Laid {
    pub fn lines(&self) -> usize {
        self.rows.len()
    }

    /// How far below the top of the first line it is written.
    pub fn baseline(&self) -> f32 {
        self.rows.first().map_or(0.0, |own| own.base)
    }

    /// The pieces, once for every line they are on, each line moved right by `beside` of the room of
    /// `width` it leaves.
    pub fn parts(
        &self,
        words: &Words,
        pieces: &[Own<'_>],
        (at, width, beside): ([f32; 2], f32, f32),
    ) -> Vec<Part> {
        let (mut parts, mut before) = (Vec::new(), None);
        for row in &self.rows {
            let mut left = at[0] + (width - row.wide) * beside;
            let groups = row.letters.chunk_by(|one, two| {
                one.piece == two.piece && (one.is == Is::Dots) == (two.is == Is::Dots)
            });
            for own in groups {
                let Some(first) = own.first() else { continue };
                let (top, long) = (at[1] + row.top, wide(own));
                let from = left + first.lead;
                left += long;
                let set = pieces.get(first.piece).map_or(Set::PLAIN, |own| own.1);
                let mut path = PathBuilder::new();
                let glyphs = own.iter().filter_map(|own| own.glyph.as_ref());
                words.write(glyphs, set, [from, top + row.base], &mut path);
                let is_dots = first.is == Is::Dots;
                parts.push(Part {
                    piece: if is_dots { usize::MAX } else { first.piece },
                    is_first: !is_dots && before != Some(first.piece),
                    at: [from, top],
                    size: [long - first.lead, row.high],
                    base: top + row.base,
                    path: path.finish(),
                });
                before = Some(first.piece);
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use backspin_contract::view::{Icon, Letters};
    use bsp_view::{Color, Rgba};

    use super::*;

    const SET: Set = Set { size: 20.0, line: 26.0, ..Set::PLAIN };
    const LARGE: Set = Set { size: 40.0, line: 52.0, ..Set::PLAIN };

    fn piece(text: &str) -> Piece<'_> {
        Piece {
            text: Cow::Borrowed(text),
            icon: None,
            color: Color::Text,
            fill: None,
            set: Letters::default(),
            line: None,
            widest: String::new(),
        }
    }

    fn laid(pieces: &[(&Piece<'_>, Set)], room: f32, how: (bool, usize)) -> (Laid, Vec<Part>) {
        let mut words = Words::new();
        let own: Vec<Own<'_>> = pieces.iter().map(|(piece, set)| (*piece, *set, None)).collect();
        let laid = lay(&mut words, &own, room, how);
        let parts = laid.parts(&words, &own, ([0.0; 2], laid.size[0], 0.0));
        (laid, parts)
    }

    #[test]
    fn a_line_breaks_at_a_space_wherever_the_pieces_end() {
        let (one, two, three) = (piece("half a wo"), piece("rd and "), piece("the rest"));
        let all = [(&one, SET), (&two, SET), (&three, SET)];
        let (whole, _) = laid(&all, f32::INFINITY, (false, usize::MAX));
        assert_eq!(whole.lines(), 1);
        let (own, parts) = laid(&all, 110.0, (false, usize::MAX));
        assert!(own.size[0] <= 110.0 && own.lines() >= 2, "{:?}", own.size);
        // The word made of two pieces stays whole: the second one stands right after the first.
        let joint = |own: &Part| own.at[0] + own.size[0];
        let before = parts.iter().rposition(|own| own.piece == 0).unwrap();
        assert_eq!((parts[before].at[1], parts[before + 1].piece), (parts[before + 1].at[1], 1));
        assert!((joint(&parts[before]) - parts[before + 1].at[0]).abs() < 0.01);
        assert_eq!(parts.iter().filter(|own| own.is_first).count(), 3);
    }

    #[test]
    fn pieces_of_every_size_stand_on_one_line_of_writing_as_high_as_the_highest() {
        let (small, large) = (piece("small "), piece("large"));
        let (own, parts) = laid(&[(&small, SET), (&large, LARGE)], 500.0, (true, 1));
        assert!((parts[0].base - parts[1].base).abs() < 0.01, "one line of writing");
        assert!(own.size[1] >= 52.0 && own.size[1] < 60.0, "{:?}", own.size);
        assert!((own.baseline() - parts[1].base).abs() < 0.01);
    }

    #[test]
    fn what_stands_beside_a_piece_takes_room_and_a_running_number_keeps_the_widest() {
        let icon = Icon::STAR;
        let bare = piece("9 s");
        let marked = Piece { icon: Some(&icon), fill: Some(Rgba([1; 4])), ..piece("9 s") };
        let wide = |own: &Piece<'_>| laid(&[(own, SET)], 500.0, (true, 1)).0.size[0];
        let more = side(SET) + PIECE_GAP + 2.0 * PIECE_PAD;
        assert!((wide(&marked) - wide(&bare) - more).abs() < 0.01);
        let runs = Piece { widest: "10 s".to_owned(), ..piece("9 s") };
        assert!((wide(&runs) - wide(&piece("10 s"))).abs() < 0.01);
        let after = piece("left");
        let (_, parts) = laid(&[(&runs, SET), (&after, SET)], 500.0, (true, 1));
        assert!((parts[1].at[0] - wide(&runs)).abs() < 0.01, "what follows does not move");
        // In the middle stands what is read with its ground, not the room it keeps.
        let on_a_ground = Piece { fill: Some(Rgba([1; 4])), ..runs };
        let mut words = Words::new();
        let own = [(&on_a_ground, SET, None)];
        let laid = lay(&mut words, &own, 500.0, (true, 1));
        let part = &laid.parts(&words, &own, ([0.0; 2], 200.0, 0.5))[0];
        assert!((part.at[0] + part.size[0] / 2.0 - 100.0).abs() < 0.01, "{:?}", part.at);
    }

    #[test]
    fn what_has_no_room_ends_in_dots_that_belong_to_no_piece() {
        let (one, two) = (piece("a few words "), piece("and some more of them"));
        for how in [(true, 1), (false, 2)] {
            let (own, parts) = laid(&[(&one, SET), (&two, SET)], 130.0, how);
            assert!(own.size[0] <= 130.0 && own.lines() == how.1, "{how:?}: {:?}", own.size);
            assert_eq!(parts.last().map(|own| own.piece), Some(usize::MAX), "{how:?}");
        }
        assert_eq!(laid(&[], 130.0, (true, 1)).0.size, [0.0, 0.0]);
        let broken = piece("one\ntwo");
        assert_eq!(laid(&[(&broken, SET)], 500.0, (false, usize::MAX)).0.lines(), 2);
    }
}
