//! The theme: palettes, tokens, fonts, icons and motion. [`install`] runs once at start and sets
//! egui's dark and light styles from [`DARK`] and [`LIGHT`]; [`activate`] switches between them
//! when the user changes the theme setting. Views read colours through [`palette`](fn@palette).

pub mod fonts;
pub mod icons;
pub mod motion;
pub mod palette;
pub mod style;
pub mod tokens;

use bsp_model::settings::Theme as ThemeSetting;
use egui::{Context, Theme, ThemePreference};

pub use palette::{DARK, LIGHT, Markers, Palette, contrast};

/// The palette of the theme egui shows now.
pub fn palette(ctx: &Context) -> Palette {
    match ctx.theme() {
        Theme::Dark => DARK,
        Theme::Light => LIGHT,
    }
}

/// Fonts, both styles, the wheel's pace, the user's theme and the system's reduced-motion setting:
/// once at start.
pub fn install(ctx: &Context, setting: ThemeSetting, reduced_motion: bool) {
    fonts::install(ctx);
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
