//! What the contract's names stand for in the app's theme: spaces, tones, text styles, icons.

use backspin_contract::view::{Icon, Kind, Look, Node, Space, TextStyle, Tone};
use egui::{Color32, FontId};
use ui_theme::theme::Palette;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::chips;

use crate::controls;
use crate::nodes::card;

pub(crate) const fn space(space: Space) -> f32 {
    match space {
        Space::None => 0.0,
        Space::Tiny => tokens::SPACE_XS,
        Space::Small => tokens::SPACE_S,
        Space::Medium => tokens::SPACE_M,
        Space::Large => tokens::HEAD_PAD,
    }
}

/// Between the children of `node`; a column without one of its own sets some parts closer and some
/// wider apart (`crate::layout`).
pub(crate) fn gap(node: &Node) -> f32 {
    node.look.gap.map_or_else(|| rest_gap(&node.kind), space)
}

const fn rest_gap(kind: &Kind) -> f32 {
    match kind {
        Kind::Row => tokens::GAP_10,
        Kind::Wrap => tokens::SPACE_S,
        Kind::Table => tokens::SPACE_XS,
        _ => tokens::SPACE_M,
    }
}

/// Around the children of `node`.
pub(crate) fn pad(node: &Node) -> f32 {
    let is_plate = matches!(node.kind, Kind::Row | Kind::Column) && controls::takes_click(node);
    let own = match node.kind {
        Kind::Card if is_settings_card(node) => 0.0,
        Kind::Card => tokens::SPACE_L,
        // The plate under a row that can be clicked reaches past its words.
        _ if is_plate => tokens::SPACE_S,
        _ => 0.0,
    };
    node.look.pad.map_or(own, space)
}

/// Whether a card holds settings alone, and what may stand between them: they bring the card of
/// the settings pages with them.
pub(crate) fn is_settings_card(node: &Node) -> bool {
    let is_own = |child: &Node| {
        card::is_row(&child.kind) || matches!(child.kind, Kind::Message { .. } | Kind::Nothing)
    };
    matches!(node.kind, Kind::Card)
        && node.children.iter().any(is_own)
        && node.children.iter().all(|child| card::joins(&child.kind))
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
        TextStyle::Lead => TypeRole::Lead,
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
    let rest = match (is_quiet, look.is_strong) {
        (true, _) => palette.text_secondary,
        (false, true) => palette.text_strong,
        (false, false) => palette.text_primary,
    };
    (font, tone(look.tone, palette).unwrap_or(rest))
}

/// Whether a text stands on one line and is cut there. The name of something always does; what is
/// said about it goes on in the next line.
pub(crate) const fn is_one_line(style: TextStyle, look: &Look) -> bool {
    look.is_one_line || !matches!(style, TextStyle::Body | TextStyle::Small)
}
