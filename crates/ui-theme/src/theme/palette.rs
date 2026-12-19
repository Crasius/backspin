//! The semantic colour tokens of both palettes. Features name a role ("secondary text", "a
//! panel"), never a colour; a missing role joins here first, in both palettes.
//!
//! The dark values: neutral graphite surfaces, so the clips' own pictures carry the colour, one
//! blue accent for what is switched on or focused (a switch, a slider's fill, a field's focus
//! ring), and the light [`Palette::inverse`] fill with dark text for the chosen segment and the one
//! primary button. Green says the recorder is ready; red stays for errors and destructive actions.
//! The light palette holds twins of the same roles.
//!
//! # Surfaces, from the window up
//!
//! | Role | Dark | Where |
//! |---|---|---|
//! | [`frame`](Palette::frame) | `#121214` | the window, the caption strip, every page's ground and head |
//! | [`deep`](Palette::deep) | `#0e0e10` | the Settings sidebar |
//! | [`panel`](Palette::panel) | `#18181b` | panels (`.pn`), cards, the clip details, the preview popup |
//! | [`panel_head`](Palette::panel_head) | `#151518` | the head row of a card (`.ch`) |
//! | [`control`](Palette::control) | `#1f1f23` | the library head's controls, menus, the chosen Settings section |
//! | [`field`](Palette::field) | `#232327` | controls on panels: fields, toolbar buttons, segmented grounds, steppers, tag chips |
//! | [`raise`](Palette::raise) | `#2c2c32` | a hovered menu item, a tag chip on a field, a pressed toggle |
//!
//! # Text and where it may sit
//!
//! Every text role reads at least 4.5:1 on the surfaces it may sit on (WCAG 2.2, 1.4.3), in both
//! palettes, as the tests below check with the WCAG relative luminance: the text roles,
//! [`success`](Palette::success), [`warning`](Palette::warning) and [`error`](Palette::error)
//! on all seven surfaces; [`text_faint`](Palette::text_faint) only on frame, deep, panel,
//! panel head and control (a hovered menu item shows its shortcut in
//! [`text_secondary`](Palette::text_secondary)). The focus ring (the accent),
//! [`outline`](Palette::outline) and [`inverse`](Palette::inverse) read 3:1 on the surfaces
//! controls sit on (1.4.11). The lines are decorative on purpose: hairlines and the edges of
//! controls that a fill or their words already identify.
//!
//! # Lifted for contrast
//!
//! One pair read below 4.5:1 as first drawn and is lifted by the smallest step that passes: the dim
//! text `#7d7d85` reads 4.02:1 on the menu's `#1f1f23` and 4.34:1 on a panel, so
//! [`text_faint`](Palette::text_faint) is `#8b8b93` (4.8:1 on control). The destructive fill is
//! `#c9353b` with white text (5.2:1; `#e5484d` carried white at 3.9:1)
//! ([`danger`](Palette::danger)); red text is the menu's `#ff6b70` ([`error`](Palette::error)).
//! Hover and press shades, the outline, warning, selection and every light value are ours.

use egui::Color32;

/// The colours of one palette, by role (module doc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    /// The window, the caption strip, every page's ground and head.
    pub frame: Color32,
    /// The Settings sidebar.
    pub deep: Color32,
    /// Panels, cards, the clip details, the preview popup.
    pub panel: Color32,
    /// The head row of a card.
    pub panel_head: Color32,
    /// The library head's controls, menus, the chosen Settings section.
    pub control: Color32,
    /// Controls on panels: fields, toolbar buttons, segmented grounds, steppers, tag chips.
    pub field: Color32,
    /// A hovered menu item, a tag chip on a field, a pressed toggle. Never under
    /// [`Self::text_faint`].
    pub raise: Color32,
    /// Hover and press shades laid over any surface, for rows and buttons whose resting fill
    /// varies.
    pub hover: Color32,
    pub pressed: Color32,
    /// Titles, names, values (`#f1f1f3`).
    pub text_primary: Color32,
    /// Labels on controls (`#e4e4e7`).
    pub text_control: Color32,
    /// Times, status values, the hero's second line (`#d4d4d8`).
    pub text_strong: Color32,
    /// Settings sections, unchosen segments, suggestion chips (`#c4c4ca`).
    pub text_tint: Color32,
    /// Meta, hints, section labels, detail keys (`#a1a1a8`).
    pub text_secondary: Color32,
    /// Shortcuts in menus, a placeholder on a panel; never on [`Self::field`] or [`Self::raise`].
    pub text_faint: Color32,
    /// Panel borders, the head's bottom line, separators (`#2a2a2f`).
    pub line: Color32,
    /// Row dividers inside cards (`#26262a`).
    pub line_soft: Color32,
    /// The inset edge of controls on panels, slider and volume tracks (`#34343a`).
    pub line_strong: Color32,
    /// Menu and popup borders, key hint borders, a switch that is off (`#3a3a40`).
    pub edge: Color32,
    /// The ring of a pressed toggle (Loop, `#4a4a52`).
    pub edge_strong: Color32,
    /// The 3:1 edge of a control that reads as a control by its edge alone: a checkbox's box,
    /// the splitter's grip.
    pub outline: Color32,
    /// What is on or focused: a switch, a slider's fill, the focus ring (`#4f8cff`). Never under
    /// text.
    pub accent: Color32,
    pub accent_hover: Color32,
    /// A switch's knob (`#ffffff`).
    pub knob: Color32,
    /// The chosen segment, the primary button, a selected tile's ring, the playhead, moment
    /// ticks, the volume fill (`#f1f1f3`).
    pub inverse: Color32,
    /// Text on [`Self::inverse`] (`#121214`).
    pub on_inverse: Color32,
    /// A key hint on [`Self::inverse`] (`#55555c`), with [`Self::inverse_edge`] as its border.
    pub on_inverse_faint: Color32,
    pub inverse_edge: Color32,
    /// The recorder is ready, a setting that holds (`#3fb950`).
    pub success: Color32,
    pub warning: Color32,
    /// Errors and destructive words as text and icons on every surface (`#ff6b70`).
    pub error: Color32,
    /// The fill of a destructive button (`#c9353b`) and its hover.
    pub danger: Color32,
    pub danger_hover: Color32,
    /// Text on [`Self::danger`].
    pub on_danger: Color32,
    /// Event markers on cards and in the library's pictures (the filmstrip's ticks are
    /// [`Self::inverse`]).
    pub markers: Markers,
    /// Text selection behind the selected glyphs.
    pub selection: Color32,
    /// The one soft shadow, under floating layers only.
    pub shadow: Color32,
    /// The veil behind a modal dialog and over a picture's overlays.
    pub scrim: Color32,
    /// The veil the Viewer lays over the library: dark enough that [`Self::on_scrim`] reads at
    /// 4.5:1 over anything under it, a white thumbnail included.
    pub viewer_scrim: Color32,
    /// Words and chevrons on [`Self::viewer_scrim`]: near white in both palettes.
    pub on_scrim: Color32,
}

/// The marker colour of each kind of marker. Shapes and the kinds they stand for are
/// `ui_widgets::markers`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Markers {
    pub kill: Color32,
    pub headshot: Color32,
    /// A one-tap: orange, between the kill's yellow and the error's red.
    pub one_tap: Color32,
    pub assist: Color32,
    pub revive: Color32,
    /// The user's own marks: near the text colour.
    pub bookmark: Color32,
    /// A won round, a won match, a clutch.
    pub round_won: Color32,
    /// The user's deaths: a quiet neutral, no highlight.
    pub death: Color32,
    /// A run that beat the user's best: lime, the free hue between the kill's yellow and the
    /// revive's green.
    pub highscore: Color32,
}

impl Markers {
    /// Every marker colour with its name, for tests and the gallery.
    pub fn all(&self) -> [(&'static str, Color32); 9] {
        [
            ("kill", self.kill),
            ("headshot", self.headshot),
            ("one-tap", self.one_tap),
            ("assist", self.assist),
            ("revive", self.revive),
            ("bookmark", self.bookmark),
            ("round won", self.round_won),
            ("death", self.death),
            ("highscore", self.highscore),
        ]
    }
}

const fn hex(rgb: u32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub const DARK: Palette = Palette {
    is_dark: true,
    frame: hex(0x12_12_14),
    deep: hex(0x0E_0E_10),
    panel: hex(0x18_18_1B),
    panel_head: hex(0x15_15_18),
    control: hex(0x1F_1F_23),
    field: hex(0x23_23_27),
    raise: Color32::from_rgb(0x2C, 0x2C, 0x32),
    hover: Color32::from_rgba_premultiplied(10, 10, 10, 10),
    pressed: Color32::from_rgba_premultiplied(18, 18, 18, 18),
    text_primary: hex(0xF1_F1_F3),
    text_control: hex(0xE4_E4_E7),
    text_strong: hex(0xD4_D4_D8),
    text_tint: hex(0xC4_C4_CA),
    text_secondary: hex(0xA1_A1_A8),
    text_faint: hex(0x8B_8B_93),
    line: hex(0x2A_2A_2F),
    line_soft: hex(0x26_26_2A),
    line_strong: hex(0x34_34_3A),
    edge: hex(0x3A_3A_40),
    edge_strong: hex(0x4A_4A_52),
    outline: hex(0x74_74_7C),
    accent: hex(0x4F_8C_FF),
    accent_hover: hex(0x6A_9D_FF),
    knob: hex(0xFF_FF_FF),
    inverse: hex(0xF1_F1_F3),
    on_inverse: hex(0x12_12_14),
    on_inverse_faint: hex(0x55_55_5C),
    inverse_edge: hex(0xC4_C4_CA),
    success: hex(0x3F_B9_50),
    warning: hex(0xE0_A4_3A),
    error: hex(0xFF_6B_70),
    danger: hex(0xC9_35_3B),
    danger_hover: hex(0xB4_2E_34),
    on_danger: hex(0xFF_FF_FF),
    markers: Markers {
        kill: hex(0xFF_D1_5C),
        headshot: hex(0xFF_9B_DE),
        // 24 degrees of hue, 20 and more from the error's red, and 48 and more from each marker.
        one_tap: hex(0xFF_8A_3D),
        // Cyan, 20 degrees and more from the blue accent (the sky blue sat 17 from it).
        assist: hex(0x4F_D6_F0),
        revive: hex(0x5E_DC_A4),
        bookmark: hex(0xE9_ED_F2),
        round_won: hex(0xB6_A0_FF),
        death: hex(0xA9_B3_C0),
        // 78 degrees of hue; 65 apart from the kill's yellow, its nearest marker.
        highscore: hex(0xC4_E8_6B),
    },
    selection: Color32::from_rgba_premultiplied(0x14, 0x23, 0x40, 0x40),
    shadow: Color32::from_black_alpha(140),
    scrim: Color32::from_black_alpha(140),
    viewer_scrim: Color32::from_black_alpha(184),
    on_scrim: hex(0xF1_F1_F3),
};

pub const LIGHT: Palette = Palette {
    is_dark: false,
    frame: hex(0xF6_F6_F7),
    deep: hex(0xEC_EC_EE),
    panel: hex(0xFF_FF_FF),
    panel_head: hex(0xF8_F8_F9),
    control: hex(0xEB_EB_ED),
    field: hex(0xF3_F3_F5),
    raise: hex(0xE4_E4_E7),
    hover: Color32::from_black_alpha(10),
    pressed: Color32::from_black_alpha(18),
    text_primary: hex(0x12_12_14),
    text_control: hex(0x26_26_2A),
    text_strong: hex(0x3A_3A_40),
    text_tint: hex(0x4A_4A_52),
    text_secondary: Color32::from_rgb(0x5C, 0x5C, 0x64),
    text_faint: hex(0x66_66_6E),
    line: hex(0xE2_E2_E5),
    line_soft: hex(0xEC_EC_EE),
    line_strong: hex(0xD4_D4_D8),
    edge: hex(0xC4_C4_CA),
    edge_strong: hex(0xA1_A1_A8),
    outline: hex(0x80_80_8A),
    accent: hex(0x25_63_D9),
    accent_hover: hex(0x1F_55_BD),
    knob: hex(0xFF_FF_FF),
    inverse: hex(0x18_18_1B),
    on_inverse: hex(0xF6_F6_F7),
    on_inverse_faint: hex(0xA1_A1_A8),
    inverse_edge: hex(0x55_55_5C),
    success: hex(0x14_6C_2E),
    // 0x8A5D00 read 4.49:1 on a hovered deep row; one step darker passes.
    warning: hex(0x89_5C_00),
    error: hex(0xB3_23_2A),
    danger: hex(0xC4_2A_30),
    danger_hover: hex(0xAB_24_29),
    on_danger: hex(0xFF_FF_FF),
    markers: Markers {
        kill: hex(0x85_5F_00),
        headshot: hex(0xC3_00_83),
        one_tap: hex(0xB4_40_00),
        assist: hex(0x00_70_80),
        revive: hex(0x19_74_4C),
        bookmark: hex(0x26_30_40),
        round_won: hex(0x68_3B_FF),
        death: hex(0x56_62_72),
        // The dark lime of 77 degrees: 4.5:1 and more on the light surfaces it sits on.
        highscore: hex(0x4D_6B_00),
    },
    selection: Color32::from_rgba_premultiplied(0x09, 0x18, 0x36, 0x40),
    shadow: Color32::from_black_alpha(36),
    scrim: Color32::from_black_alpha(90),
    viewer_scrim: Color32::from_black_alpha(153),
    on_scrim: hex(0xF6_F6_F7),
};

impl Palette {
    /// The surfaces from the window up: frame, deep, panel, panel head, control, field, raise.
    pub fn surfaces(&self) -> [Color32; 7] {
        [self.frame, self.deep, self.panel, self.panel_head, self.control, self.field, self.raise]
    }
}

/// The WCAG 2.2 contrast ratio of two opaque colours, from 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(color: Color32) -> f32 {
    let channel = |value: u8| {
        let c = f32::from(value) / 255.0;
        if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

/// `overlay` (premultiplied, with alpha) laid over the opaque `base`.
pub fn over(base: Color32, overlay: Color32) -> Color32 {
    let alpha = f32::from(overlay.a()) / 255.0;
    let mix = |b: u8, o: u8| to_byte(f32::from(o) + f32::from(b) * (1.0 - alpha));
    Color32::from_rgb(
        mix(base.r(), overlay.r()),
        mix(base.g(), overlay.g()),
        mix(base.b(), overlay.b()),
    )
}

/// `from` blended towards `to` by `t` (0..1), channel by channel including alpha.
pub fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| to_byte(f32::from(a) + (f32::from(b) - f32::from(a)) * t);
    Color32::from_rgba_premultiplied(
        lerp(from.r(), to.r()),
        lerp(from.g(), to.g()),
        lerp(from.b(), to.b()),
        lerp(from.a(), to.a()),
    )
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped into the byte range first"
)]
fn to_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use egui::Color32;

    use super::{DARK, LIGHT, Palette, contrast, over};

    const TEXT: f32 = 4.5;
    const NON_TEXT: f32 = 3.0;
    const SURFACES: [&str; 7] =
        ["frame", "deep", "panel", "panel head", "control", "field", "raise"];

    /// The surfaces a role may sit on, by index into [`Palette::surfaces`] (module doc).
    const EVERYWHERE: &[usize] = &[0, 1, 2, 3, 4, 5, 6];
    const NOT_ON_FIELDS: &[usize] = &[0, 1, 2, 3, 4];
    /// Controls sit on the frame, the sidebar, panels and card heads.
    const UNDER_CONTROLS: &[usize] = &[0, 1, 2, 3];

    fn text_roles(palette: &Palette) -> [(&'static str, Color32, &'static [usize]); 9] {
        [
            ("text primary", palette.text_primary, EVERYWHERE),
            ("text control", palette.text_control, EVERYWHERE),
            ("text strong", palette.text_strong, EVERYWHERE),
            ("text tint", palette.text_tint, EVERYWHERE),
            ("text secondary", palette.text_secondary, EVERYWHERE),
            ("text faint", palette.text_faint, NOT_ON_FIELDS),
            ("success", palette.success, EVERYWHERE),
            ("warning", palette.warning, EVERYWHERE),
            ("error", palette.error, EVERYWHERE),
        ]
    }

    /// The fills that carry text, with the text colour they carry.
    fn filled_pairs(palette: &Palette) -> [(&'static str, Color32, Color32); 4] {
        [
            ("inverse", palette.inverse, palette.on_inverse),
            ("inverse key hint", palette.inverse, palette.on_inverse_faint),
            ("danger", palette.danger, palette.on_danger),
            ("danger hover", palette.danger_hover, palette.on_danger),
        ]
    }

    fn findings(palette: &Palette) -> Vec<String> {
        let mut found = Vec::new();
        let mut check = |what: String, ratio: f32, floor: f32| {
            if ratio < floor {
                found.push(format!("{what}: {ratio:.2} < {floor}"));
            }
        };
        let surfaces = palette.surfaces();
        for (role, color, places) in text_roles(palette) {
            for &index in places {
                let (name, surface) = (SURFACES[index], surfaces[index]);
                check(format!("{role} on {name}"), contrast(color, surface), TEXT);
            }
        }
        // Rows and icon buttons hover with the shade over the frame, the sidebar and panels; a
        // hovered row shows its faint words in the secondary colour, as on a field.
        for index in 0..3 {
            let hovered = over(surfaces[index], palette.hover);
            for (role, color, places) in text_roles(palette) {
                if places.len() < EVERYWHERE.len() {
                    continue;
                }
                let name = SURFACES[index];
                check(format!("{role} on hovered {name}"), contrast(color, hovered), TEXT);
            }
        }
        for &index in UNDER_CONTROLS {
            let (name, surface) = (SURFACES[index], surfaces[index]);
            check(format!("outline on {name}"), contrast(palette.outline, surface), NON_TEXT);
            check(format!("inverse on {name}"), contrast(palette.inverse, surface), NON_TEXT);
        }
        for (index, surface) in surfaces.into_iter().enumerate() {
            let name = SURFACES[index];
            check(format!("focus ring on {name}"), contrast(palette.accent, surface), NON_TEXT);
        }
        for (fill, background, text) in filled_pairs(palette) {
            check(format!("text on {fill}"), contrast(text, background), TEXT);
        }
        check("knob on accent".into(), contrast(palette.knob, palette.accent), NON_TEXT);
        found
    }

    #[test]
    fn the_words_on_the_viewers_scrim_read_over_the_brightest_library() {
        for (name, palette) in [("dark", DARK), ("light", LIGHT)] {
            let veiled = over(Color32::WHITE, palette.viewer_scrim);
            let ratio = contrast(palette.on_scrim, veiled);
            assert!(ratio >= TEXT, "{name}: {ratio:.2} over a white thumbnail");
        }
    }

    #[test]
    fn every_text_reads_at_4_5_to_1_where_it_sits_in_both_palettes() {
        for (name, palette) in [("dark", DARK), ("light", LIGHT)] {
            let found = findings(&palette);
            assert!(found.is_empty(), "{name} palette:\n{}", found.join("\n"));
        }
    }

    #[test]
    fn the_first_dim_text_and_destructive_fill_are_lifted_to_pass() {
        let first_dim = Color32::from_rgb(0x7D, 0x7D, 0x85);
        assert!(contrast(first_dim, DARK.control) < TEXT, "the first pair fails");
        assert_eq!(DARK.text_faint, Color32::from_rgb(0x8B, 0x8B, 0x93), "UI");
        assert!(contrast(DARK.text_faint, DARK.control) >= TEXT);
        let first_red = Color32::from_rgb(0xE5, 0x48, 0x4D);
        assert!(contrast(Color32::WHITE, first_red) < TEXT, "white on the first red fails");
        assert!(contrast(DARK.on_danger, DARK.danger) >= TEXT, "white on #c9353b passes");
    }

    #[test]
    fn the_markers_read_where_they_sit_in_both_palettes() {
        let mut found = Vec::new();
        for (name, palette) in [("dark", DARK), ("light", LIGHT)] {
            for (role, color) in palette.markers.all() {
                for (index, surface) in palette.surfaces().into_iter().enumerate() {
                    let floor = if index < 5 { TEXT } else { NON_TEXT };
                    let ratio = contrast(color, surface);
                    if ratio < floor {
                        found.push(format!("{name} {role} on {}: {ratio:.2}", SURFACES[index]));
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn every_dark_role_has_a_light_twin_that_differs() {
        let dark = DARK.surfaces();
        let light = LIGHT.surfaces();
        for (index, (d, l)) in dark.iter().zip(light).enumerate() {
            assert_ne!(*d, l, "{}", SURFACES[index]);
            assert!(contrast(LIGHT.text_primary, l) > 12.0, "light {} is light", SURFACES[index]);
        }
    }

    #[test]
    fn contrast_matches_the_wcag_reference_values() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 0.001);
        // #767676 on white is the classic 4.54:1 grey.
        let grey = Color32::from_rgb(0x76, 0x76, 0x76);
        assert!((contrast(grey, Color32::WHITE) - 4.54).abs() < 0.01);
    }
}
