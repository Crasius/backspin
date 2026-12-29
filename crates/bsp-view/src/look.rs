//! What the contract's names stand for in points, and how words read.
//!
//! These are the numbers of the app's theme. `ui-view` holds its tokens against them when it
//! compiles, so a picture without a window has the same.

use std::borrow::Cow;

use backspin_contract::view::{Align, Look, Node, Space, TextStyle};

use crate::geometry::{Pos, Rect, Size};
use crate::stage::{Color, Letters, Words};

pub const TINY: f32 = 4.0;
pub const SMALL: f32 = 8.0;
pub const MEDIUM: f32 = 12.0;
/// Around what stands in a card.
pub const CARD: f32 = 16.0;
/// Around a page.
pub const LARGE: f32 = 20.0;
/// Between the parts of a row.
pub const ROW: f32 = 10.0;
/// The side of an icon.
pub const ICON: f32 = 16.0;
/// The width of the ring around what is selected.
pub const RING: f32 = 2.0;
/// The height of a control in a row.
pub const CONTROL: f32 = 32.0;

/// The narrowest a field and tabs get.
pub const LEAST_FIELD: f32 = 120.0;
pub const LEAST_TABS: f32 = 170.0;
/// How wide the bar of a progress likes to be.
pub const BAR: f32 = 170.0;
/// An empty place: the room above its mark, the mark and the icon in it.
pub const EMPTY_TOP: f32 = 48.0;
pub const EMPTY_MARK: f32 = 56.0;
pub const EMPTY_ICON: f32 = 26.0;
/// How far a section's title stands in from the edge of the card below it.
pub const TITLE_INSET: f32 = 4.0;

/// Between the two halves of a page, and between them where they stand below each other.
pub const HALVES: f32 = 24.0;
pub const HALVES_BELOW: f32 = 20.0;

/// The width below which words are not cut further.
pub const LEAST_WORDS: f32 = 64.0;
/// The narrowest a block with parts of its own gets beside others, and a cell of a grid.
pub const LEAST_BLOCK: f32 = 140.0;
/// How wide a part of the app likes to be: a list, clips, the player.
pub const APP_PART: f32 = 480.0;

pub const fn space(space: Space) -> f32 {
    match space {
        Space::None => 0.0,
        Space::Tiny => TINY,
        Space::Small => SMALL,
        Space::Medium => MEDIUM,
        Space::Large => LARGE,
    }
}

/// How much of the room left beside or above a part lies before it.
pub const fn before(align: Align) -> f32 {
    match align {
        Align::Center => 0.5,
        Align::End => 1.0,
        Align::Auto | Align::Start | Align::Stretch | Align::Baseline => 0.0,
    }
}

/// Whether a text stands on one line and is cut there. The name of something always does; what is
/// said about it goes on in the next line.
pub const fn is_one_line(style: TextStyle, look: &Look) -> bool {
    look.is_one_line || !matches!(style, TextStyle::Body | TextStyle::Small)
}

/// A text as its style and its look have it. Figures have one width in every style, so
/// [`Look::is_number`] needs nothing more.
pub const fn words<'a>(text: &'a str, style: TextStyle, look: &Look) -> Words<'a> {
    let is_quiet = look.is_muted || (matches!(style, TextStyle::Small) && !look.is_strong);
    let rest = match (is_quiet, look.is_strong) {
        (true, _) => Color::Muted,
        (false, true) => Color::Strong,
        (false, false) => Color::Text,
    };
    Words {
        text,
        letters: Letters::Style(style),
        is_strong: look.is_strong,
        is_one_line: is_one_line(style, look),
        color: Color::toned(look.tone, rest),
    }
}

/// Where words of `size` stand in `rect`: from its left or in the middle, and in the middle of a
/// room that is higher than they are, a list's row.
pub fn words_at(rect: Rect, size: Size, is_centred: bool) -> Pos {
    let x = if is_centred { rect.center().x - size.x / 2.0 } else { rect.min.x };
    Pos::new(x, rect.min.y + ((rect.height() - size.y) / 2.0).max(0.0).floor())
}

/// What a node without words of its own is called: its name, or what the pointer reads there.
pub fn said(node: &Node) -> &str {
    let Look { name, hint, .. } = &node.look;
    if name.is_empty() { hint } else { name }
}

/// What a screen reader calls a node that can be clicked: its hint, else all its words.
pub fn name_of(node: &Node) -> Cow<'_, str> {
    let hint = &node.look.hint;
    if hint.is_empty() { Cow::Owned(node.words().join(", ")) } else { Cow::Borrowed(hint) }
}

/// The first letters of the first two words of `name`: what stands for a picture that is missing.
pub fn initials(name: &str) -> String {
    let letters = name.split_whitespace().filter_map(|word| word.chars().next());
    letters.filter(|letter| letter.is_alphanumeric()).take(2).flat_map(char::to_uppercase).collect()
}
