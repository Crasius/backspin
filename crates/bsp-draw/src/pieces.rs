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

/// All letters in their order, and the room after the last of them.
fn letters(words: &mut Words, pieces: &[Own<'_>]) -> (Vec<Letter>, f32) {
    let (mut all, mut lead) = (Vec::new(), 0.0);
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
        lead = after + (most * set.size - own).max(0.0);
    }
    words.begin_with(None);
    (all, lead)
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
    let (all, after) = letters(words, pieces);
    let room = room - after;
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
        let row = Row { wide: wide(&letters), letters, top: size[1], high: base + below, base };
        size = [size[0].max(row.wide), size[1] + row.high];
        rows.push(row);
    }
    size[0] += after;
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
