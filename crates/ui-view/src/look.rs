//! What the contract's names stand for in the app's theme: spaces, tones, text styles, icons.

use backspin_contract::view::{Icon, Kind, Look, Node, Space, TextStyle, Tone};
use egui::{Color32, FontId};
use ui_theme::theme::Palette;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::chips;

/// Between lines of text that stand together: a name and what is said about it.
const LINES: f32 = tokens::SPACE_XS;

pub(crate) const fn space(space: Space) -> f32 {
    match space {
        Space::None => 0.0,
        Space::Tiny => tokens::SPACE_XS,
        Space::Small => tokens::SPACE_S,
        Space::Medium => tokens::SPACE_M,
        Space::Large => tokens::HEAD_PAD,
    }
}

/// Between the children of `node`. Lines of text alone stand close, as in the app's own rows.
pub(crate) fn gap(node: &Node) -> f32 {
    if let Some(gap) = node.look.gap {
        return space(gap);
    }
    let is_text = |child: &Node| matches!(child.kind, Kind::Text { .. } | Kind::Nothing);
    match node.kind {
        Kind::Column if node.children.iter().all(is_text) => LINES,
        Kind::Row => tokens::GAP_10,
        Kind::Wrap => tokens::SPACE_S,
        _ => tokens::SPACE_M,
    }
}

/// Around the children of `node`.
pub(crate) fn pad(node: &Node) -> f32 {
    let own = match node.kind {
        Kind::Card => tokens::SPACE_L,
        _ => 0.0,
    };
    node.look.pad.map_or(own, space)
}

pub(crate) const fn tone(tone: Tone, palette: &Palette) -> Option<Color32> {
    match tone {
        Tone::Neutral => None,
        Tone::Accent => Some(palette.accent),
        Tone::Good => Some(palette.success),
        Tone::Warning => Some(palette.warning),
        Tone::Bad => Some(palette.error),
    }
}

pub(crate) const fn chip_tone(tone: Tone) -> chips::Tone {
    match tone {
        Tone::Neutral => chips::Tone::Neutral,
        Tone::Accent => chips::Tone::Accent,
        Tone::Good => chips::Tone::Success,
        Tone::Warning => chips::Tone::Warning,
        Tone::Bad => chips::Tone::Error,
    }
}

/// The app's icon of this name; a plain ring for one it does not know.
pub(crate) fn icon(icon: &Icon) -> icons::Icon {
    icons::Icon::named(&icon.0).unwrap_or(icons::CIRCLE)
}

/// The type role of a style.
pub(crate) const fn role(style: TextStyle) -> TypeRole {
    match style {
        TextStyle::Body => TypeRole::Body,
        TextStyle::Small => TypeRole::Small,
        TextStyle::Label => TypeRole::Label,
        TextStyle::Heading => TypeRole::Heading,
        TextStyle::Title => TypeRole::Title,
        TextStyle::Display => TypeRole::Display,
    }
}

/// The font and the ink of a text. Figures have one width in every style, so
/// [`Look::is_number`] needs nothing more.
pub(crate) fn text(style: TextStyle, look: &Look, palette: &Palette) -> (FontId, Color32) {
    let role = role(style);
    let font = if look.is_strong && !matches!(role.weight(), TextWeight::Bold) {
        FontId::new(role.size(), fonts::family(TextWeight::Semibold))
    } else {
        role.font()
    };
    let is_quiet = look.is_muted || (matches!(style, TextStyle::Small) && !look.is_strong);
    let rest = if is_quiet { palette.text_secondary } else { palette.text_primary };
    (font, tone(look.tone, palette).unwrap_or(rest))
}

/// Whether a text stands on one line and is cut there. The name of something always does; what is
/// said about it goes on in the next line.
pub(crate) const fn is_one_line(style: TextStyle, look: &Look) -> bool {
    look.is_one_line || !matches!(style, TextStyle::Body | TextStyle::Small)
}
