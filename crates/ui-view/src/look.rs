//! What the core's names stand for in the app's theme: colours, text styles, icons.

use backspin_contract::view::{Icon, TextStyle, Tone};
use bsp_view::{Color, Letters, Words};
use egui::{Color32, FontId};
use ui_theme::theme::Palette;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::icons;
use ui_theme::theme::tokens::TypeRole;
use ui_widgets::controls::chips;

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
const fn role(style: TextStyle) -> TypeRole {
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

/// The font of words.
pub(crate) fn font(words: &Words<'_>) -> FontId {
    let role = match words.letters {
        Letters::Style(style) => role(style),
        Letters::Figure => TypeRole::Title,
    };
    let is_figure = matches!(words.letters, Letters::Figure);
    if is_figure || words.is_strong && !matches!(role.weight(), TextWeight::Bold) {
        FontId::new(role.size(), fonts::family(TextWeight::Semibold))
    } else {
        role.font()
    }
}

/// A colour of the core in the theme.
pub(crate) const fn color(own: Color, palette: &Palette) -> Color32 {
    match own {
        Color::Clear => Color32::TRANSPARENT,
        Color::Tone(Tone::Accent) => palette.accent,
        Color::Tone(Tone::Good) => palette.success,
        Color::Tone(Tone::Warning) => palette.warning,
        Color::Tone(Tone::Bad) => palette.error,
        Color::Text | Color::Tone(Tone::Neutral) => palette.text_primary,
        Color::Strong => palette.text_strong,
        Color::Muted => palette.text_secondary,
        Color::Control => palette.text_control,
        Color::Panel => palette.panel,
        Color::Raise => palette.raise,
        Color::Line => palette.line,
        Color::Inverse => palette.inverse,
    }
}
