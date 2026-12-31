//! The theme: palettes, tokens, fonts, icons and motion. [`install`] runs once at start and sets
//! egui's dark and light styles from [`DARK`] and [`LIGHT`]; [`activate`] switches between them
//! when the user changes the theme setting. Views read colours through [`palette`](fn@palette). A
//! theme of an add-on lies over both ([`mod@look`]).

pub mod fonts;
pub mod icons;
pub mod look;
pub mod motion;
pub mod palette;
mod shadow;
pub mod style;
pub mod tokens;

use bsp_model::settings::Theme as ThemeSetting;
use egui::{Context, Theme, ThemePreference};

pub use palette::{DARK, LIGHT, Markers, Palette, contrast};

/// The palette of what stands on a clip's picture: dark in both themes, in the look worn now.
pub fn on_picture(ctx: &Context) -> Palette {
    look::palette(ctx, Theme::Dark)
}

/// The palette of the theme egui shows now, in the look the app or this page wears.
pub fn palette(ctx: &Context) -> Palette {
    look::palette(ctx, ctx.theme())
}

/// Fonts, both styles, the wheel's pace, the user's theme and the system's reduced-motion setting:
/// once at start.
pub fn install(ctx: &Context, setting: ThemeSetting, reduced_motion: bool) {
    fonts::install(ctx);
    look::install(ctx);
    shadow::install(ctx);
    for (theme, palette) in [(Theme::Dark, DARK), (Theme::Light, LIGHT)] {
        let current = (*ctx.style_of(theme)).clone();
        ctx.set_style_of(theme, style::styled(current, &palette));
    }
    ctx.options_mut(|options| options.input_options.line_scroll_speed = style::WHEEL_LINE);
    activate(ctx, setting);
    motion::set_reduced(ctx, reduced_motion);
}

/// Shows the theme of `setting`; System follows Windows' app mode.
pub fn activate(ctx: &Context, setting: ThemeSetting) {
    let preference = match setting {
        ThemeSetting::Dark => ThemePreference::Dark,
        ThemeSetting::Light => ThemePreference::Light,
        ThemeSetting::System => ThemePreference::System,
    };
    if ctx.options(|options| options.theme_preference) != preference {
        ctx.set_theme(preference);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::Theme;
    use egui::Context;

    use super::{DARK, LIGHT, activate, install, palette};

    #[test]
    fn the_theme_setting_picks_the_palette_and_styles_both() {
        let ctx = Context::default();
        install(&ctx, Theme::Dark, true);
        assert_eq!(palette(&ctx), DARK);
        assert_eq!(ctx.global_style().visuals.panel_fill, DARK.frame);
        assert_eq!(ctx.global_style().animation_time, 0.0, "reduced motion");
        activate(&ctx, Theme::Light);
        assert_eq!(palette(&ctx), LIGHT);
        assert_eq!(ctx.global_style().visuals.panel_fill, LIGHT.frame);
    }
}
