//! What the core's names stand for in the app's theme: colours, text styles, icons.

use backspin_contract::drawing::{Color as Drawn, Face, Hue};
use backspin_contract::view::{Icon, Letters as Set, TextStyle, Tone};
use bsp_view::{Color, Letters, Rgba, Words};
use egui::{Color32, Context, FontFamily, FontId};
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

/// The largest letters on the screen: larger ones would fill the store of the drawn letters.
pub(crate) const LETTERS: f32 = 256.0;

/// The font of `words` with `set` said of them.
pub(crate) fn font_as(ctx: &Context, words: &Words<'_>, set: &Set) -> FontId {
    let own = font(words);
    let size =
        set.size.filter(|size| size.is_finite()).map_or(own.size, |own| own.clamp(1.0, LETTERS));
    let family = match (set.face, set.weight) {
        (None | Some(Face::App), None) => own.family,
        (face, weight) => {
            let usual = if words.is_strong { 600 } else { 400 };
            letters(ctx, face.unwrap_or_default(), weight.unwrap_or(usual))
        }
    };
    FontId::new(size, family)
}

/// The letters of a face at a weight; the app's where this PC has not the ones asked for.
pub(crate) fn letters(ctx: &Context, face: Face, weight: u16) -> FontFamily {
    let own = match weight {
        ..450 => TextWeight::Regular,
        450..550 => TextWeight::Medium,
        550..650 => TextWeight::Semibold,
        650.. => TextWeight::Bold,
    };
    // Segoe UI has no weight between its two files.
    let file = match face {
        Face::App => None,
        Face::Narrow => Some("bahnschrift.ttf"),
        Face::Plain if weight >= 600 => Some("segoeuib.ttf"),
        Face::Plain => Some("segoeui.ttf"),
    };
    let axis = (weight.clamp(300, 700) + 50) / 100 * 100;
    let file = file.and_then(|file| fonts::system_face(ctx, file, axis));
    file.unwrap_or_else(|| fonts::family(own))
}

pub(crate) fn rgba(own: Rgba) -> Color32 {
    let Rgba([red, green, blue, alpha]) = own;
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// As the core has it.
pub(crate) fn seen(own: Color32) -> Rgba {
    Rgba(own.to_srgba_unmultiplied())
}

/// A colour an add-on names, in the theme; `ink` is that of the words around it.
pub(crate) fn drawn(own: Drawn, palette: &Palette, ink: Color32) -> Color32 {
    let of = |hue: Hue| match hue {
        Hue::Tone(own) => tone(own, palette).unwrap_or(palette.text_primary),
        Hue::Ink => ink,
        Hue::Text => palette.text_primary,
        Hue::Muted => palette.text_secondary,
        Hue::Faint => palette.text_faint,
        Hue::Line => palette.line_strong,
        Hue::Edge => palette.edge,
        Hue::Ground => palette.frame,
        Hue::Surface => palette.panel,
        Hue::Control => palette.control,
        Hue::Field => palette.field,
        Hue::Hover => palette.hover,
        Hue::Pressed => palette.pressed,
        Hue::OnAccent => palette.on_accent,
        Hue::Scrim => palette.scrim,
        Hue::OnPicture => palette.on_scrim,
    };
    match own {
        Drawn::Tone(own) => of(Hue::Tone(own)),
        Drawn::Text => of(Hue::Text),
        Drawn::Muted => of(Hue::Muted),
        Drawn::Faint => of(Hue::Faint),
        Drawn::Line => of(Hue::Line),
        Drawn::Surface => of(Hue::Surface),
        Drawn::Rgba(red, green, blue, alpha) => rgba(Rgba([red, green, blue, alpha])),
        Drawn::Pair(dark, light) => rgba(Rgba(if palette.is_dark { dark } else { light })),
        Drawn::Of(hue, 255) => of(hue),
        Drawn::Of(hue, strength) => of(hue).gamma_multiply_u8(strength),
    }
}

/// A colour of the core in the theme.
pub(crate) fn color(own: Color, palette: &Palette) -> Color32 {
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
        Color::Ground => palette.frame,
        Color::Own(own) => rgba(own),
    }
}
