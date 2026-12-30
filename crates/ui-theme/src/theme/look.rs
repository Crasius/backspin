//! A look from data: the colours and corners a theme brings, for the whole app ([`wear`]) or for
//! what one `Ui` draws ([`scoped`]).
//!
//! A theme names the roles of [`Palette`] it changes, dark and light apart:
//!
//! ```json
//! {"dark": {"frame": "#1a1210", "text_primary": "#f6ece4", "accent": "#ff8a4c"}, "light": {}}
//! ```
//!
//! - **Three colours make a theme.** The neutral roles (surfaces, words, lines) lie between
//!   `frame` and `text_primary` in our own palettes; a role the theme does not name keeps its place
//!   between the two it does name. `accent` brings its hover, the ink on it and the selection. Any
//!   role can be named to say otherwise.
//! - **Nothing becomes unreadable.** What fails the contrast our palettes promise (`palette`, Text
//!   and where it may sit) is moved by the smallest step that passes ([`readable`]), so a theme can
//!   be wrong about taste, never about reading.
//! - **What does not read is left out**, with a line for whoever wrote the theme.
//! - The veils, the shadow and the marker colours of the events stay ours: words over the clips
//!   and the colour of a kill mean the same in every look. The markers are moved for contrast only.
//!
//! **The corners.** A theme says how round a card is, and every other corner follows in proportion.
//! They are set where a pass ends, on the painted shapes themselves, so no widget knows of it and
//! an add-on's page follows too; what is round by its height (a switch, a pill) stays round. Shapes
//! that are made after the pass go through [`rounding`].

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::layers::ShapeIdx;
use egui::{Color32, Context, CornerRadius, Id, LayerId, Shape, Theme, Ui};

use super::palette::{contrast, mix, over, to_byte};
use super::tokens::RADIUS_LARGE;
use super::{DARK, LIGHT, Palette, style};

/// The largest corner a theme can give a card.
pub const MOST_RADIUS: u8 = 28;

/// The dark and the light palette of a theme, with its corners.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub dark: Palette,
    pub light: Palette,
    /// The corner of a card in points; `None` is ours ([`RADIUS_LARGE`]).
    pub radius: Option<u8>,
}

macro_rules! roles {
    ($($role:ident)*) => {
        /// The roles a theme can name.
        pub const ROLES: &[&str] = &[$(stringify!($role)),*];

        fn role<'a>(palette: &'a mut Palette, name: &str) -> Option<&'a mut Color32> {
            match name {
                $(stringify!($role) => Some(&mut palette.$role),)*
                _ => None,
            }
        }
    };
}

roles! {
    frame deep panel panel_head control field raise
    text_primary text_control text_strong text_tint text_secondary text_faint
    line line_soft line_strong edge edge_strong outline
    accent accent_hover on_accent knob
    inverse on_inverse on_inverse_faint inverse_edge
    success warning error danger danger_hover on_danger
}

/// The roles that lie between `frame` and `text_primary`.
const NEUTRAL: [&str; 21] = [
    "deep",
    "panel",
    "panel_head",
    "control",
    "field",
    "raise",
    "text_control",
    "text_strong",
    "text_tint",
    "text_secondary",
    "text_faint",
    "line",
    "line_soft",
    "line_strong",
    "edge",
    "edge_strong",
    "outline",
    "inverse",
    "on_inverse",
    "on_inverse_faint",
    "inverse_edge",
];

/// Colours by role, as a theme writes them.
pub type Named = BTreeMap<String, String>;

impl Look {
    /// Reads a theme's colours (`#rrggbb` by role), and what of it does not read, a line each.
    pub fn read(dark: &Named, light: &Named, radius: Option<u8>) -> (Self, Vec<String>) {
        let mut wrong = Vec::new();
        let look = Self {
            dark: read(DARK, dark, "dark", &mut wrong),
            light: read(LIGHT, light, "light", &mut wrong),
            radius: radius.map(|radius| radius.min(MOST_RADIUS)),
        };
        (look, wrong)
    }

    /// The same for what stands on a picture, where everything is dark in both themes.
    #[must_use]
    pub fn on_picture(&self) -> Self {
        Self { light: self.dark, ..self.clone() }
    }

    /// The palette it has for egui's `theme`.
    pub fn of(&self, theme: Theme) -> Palette {
        match theme {
            Theme::Dark => self.dark,
            Theme::Light => self.light,
        }
    }
}

fn read(own: Palette, named: &Named, half: &str, wrong: &mut Vec<String>) -> Palette {
    let mut palette = own;
    let mut has = Vec::new();
    for (name, words) in named {
        let Some(place) = role(&mut palette, name) else {
            wrong.push(format!("{half}: there is no colour named {name}"));
            continue;
        };
        match Color32::from_hex(words) {
            Ok(color) => {
                *place = color.to_opaque();
                has.push(name.as_str());
            }
            Err(_) => wrong.push(format!("{half}: {name} is {words}, which is no #rrggbb")),
        }
    }
    if has.is_empty() {
        return own;
    }
    let is_new = |name: &str| has.contains(&name);
    if is_new("frame") || is_new("text_primary") {
        let mut before = own;
        let ends = (palette.frame, palette.text_primary);
        for name in NEUTRAL.into_iter().filter(|name| !is_new(name)) {
            let Some(was) = role(&mut before, name).map(|color| *color) else { continue };
            if let Some(place) = role(&mut palette, name) {
                *place = between(ends, share((own.frame, own.text_primary), was));
            }
        }
    }
    if is_new("accent") {
        if !is_new("accent_hover") {
            palette.accent_hover = mix(palette.accent, far(&palette), 0.15);
        }
        // Our white knob is lost on a light accent; the darkest of ours stands on it then.
        if !is_new("on_accent") && contrast(palette.on_accent, palette.accent) < NON_TEXT {
            palette.on_accent = DARK.frame;
        }
        palette.selection = palette.accent.gamma_multiply(0.25);
    }
    readable(palette)
}

/// Where `color` stands on the way from the first to the second, by its mean: below zero before it.
fn share((from, to): (Color32, Color32), color: Color32) -> f32 {
    let mean = |c: Color32| f32::from(c.r()) + f32::from(c.g()) + f32::from(c.b());
    (mean(color) - mean(from)) / (mean(to) - mean(from))
}

fn between((from, to): (Color32, Color32), share: f32) -> Color32 {
    let at = |a: u8, b: u8| to_byte(f32::from(a) + (f32::from(b) - f32::from(a)) * share);
    Color32::from_rgb(at(from.r(), to.r()), at(from.g(), to.g()), at(from.b(), to.b()))
}

/// The end words move to when they need more contrast.
fn far(palette: &Palette) -> Color32 {
    if palette.is_dark { Color32::WHITE } else { Color32::BLACK }
}

/// Text, and what is no text, on its ground (WCAG 2.2, 1.4.3 and 1.4.11).
const TEXT: f32 = 4.5;
const NON_TEXT: f32 = 3.0;
/// What the strongest words read at least on every surface, so the quieter ones have room below.
const GROUND: f32 = 9.0;
/// The steps of a colour on its way to an end.
const STEPS: u8 = 50;

/// `color` moved towards `end` by the smallest step at which it `passes`; `end` when none does.
fn moved(color: Color32, end: Color32, passes: impl Fn(Color32) -> bool) -> Color32 {
    let step = |step: u8| mix(color, end, f32::from(step) / f32::from(STEPS));
    (0..=STEPS).map(step).find(|color| passes(*color)).unwrap_or(end)
}

/// Whether a colour reads on all of `grounds` at `floor`.
fn reads_on(grounds: &[Color32], floor: f32) -> impl Fn(Color32) -> bool {
    move |color| grounds.iter().all(|ground| contrast(color, *ground) >= floor)
}

/// Black or white, whichever reads better on `fill`.
fn end_on(fill: Color32) -> Color32 {
    let is_light = contrast(Color32::BLACK, fill) > contrast(Color32::WHITE, fill);
    if is_light { Color32::BLACK } else { Color32::WHITE }
}

/// `palette` with every colour that fails its contrast moved by the smallest step that passes.
pub fn readable(mut palette: Palette) -> Palette {
    let far = far(&palette);
    let near = if palette.is_dark { Color32::BLACK } else { Color32::WHITE };
    for surface in [
        &mut palette.frame,
        &mut palette.deep,
        &mut palette.panel,
        &mut palette.panel_head,
        &mut palette.control,
        &mut palette.field,
        &mut palette.raise,
    ] {
        *surface = moved(*surface, near, |color| contrast(far, color) >= GROUND);
    }
    let surfaces = palette.surfaces();
    let [frame, deep, panel, panel_head, control, ..] = surfaces;
    let quiet = [frame, deep, panel, panel_head, control];
    let [on_frame, on_deep, on_panel] = [frame, deep, panel].map(|it| over(it, palette.hover));
    let everywhere = [&surfaces[..], &[on_frame, on_deep, on_panel]].concat();
    for text in [
        &mut palette.text_primary,
        &mut palette.text_control,
        &mut palette.text_strong,
        &mut palette.text_tint,
        &mut palette.text_secondary,
        &mut palette.success,
        &mut palette.warning,
        &mut palette.error,
    ] {
        *text = moved(*text, far, reads_on(&everywhere, TEXT));
    }
    palette.text_faint = moved(palette.text_faint, far, reads_on(&quiet, TEXT));
    for accent in [&mut palette.accent, &mut palette.accent_hover] {
        *accent = moved(*accent, far, reads_on(&surfaces, NON_TEXT));
    }
    let under_controls = [frame, deep, panel, panel_head];
    for edge in [&mut palette.outline, &mut palette.inverse] {
        *edge = moved(*edge, far, reads_on(&under_controls, NON_TEXT));
    }
    let on_fill = |ink: Color32, fill: Color32, floor: f32| {
        moved(ink, end_on(fill), reads_on(&[fill], floor))
    };
    palette.on_accent = on_fill(palette.on_accent, palette.accent, NON_TEXT);
    palette.on_inverse = on_fill(palette.on_inverse, palette.inverse, TEXT);
    palette.on_inverse_faint = on_fill(palette.on_inverse_faint, palette.inverse, TEXT);
    // The words on a destructive fill stay, and the fill makes room.
    let words = palette.on_danger;
    for fill in [&mut palette.danger, &mut palette.danger_hover] {
        *fill = moved(*fill, end_on(words), reads_on(&[words], TEXT));
    }
    for mark in palette.markers.each_mut() {
        *mark = moved(*mark, far, |color| {
            reads_on(&quiet, TEXT)(color) && reads_on(&surfaces, NON_TEXT)(color)
        });
    }
    palette
}

fn slot() -> Id {
    Id::unique("ui-theme look")
}

/// The look the app wears now, or the one [`scoped`] draws in.
pub fn worn(ctx: &Context) -> Option<Arc<Look>> {
    ctx.data(|data| data.get_temp(slot()))
}

/// [`worn`], or ours without one.
pub fn now(ctx: &Context) -> Arc<Look> {
    worn(ctx).unwrap_or_else(|| Arc::new(Look { dark: DARK, light: LIGHT, radius: None }))
}

/// The palette of the look worn now; ours without one.
pub(super) fn palette(ctx: &Context, theme: Theme) -> Palette {
    let own = || if theme == Theme::Dark { DARK } else { LIGHT };
    ctx.data(|data| data.get_temp::<Arc<Look>>(slot())).map_or_else(own, |look| look.of(theme))
}

fn swap(ctx: &Context, look: Option<Arc<Look>>) -> Option<Arc<Look>> {
    ctx.data_mut(|data| {
        let before = data.get_temp(slot());
        match look {
            Some(look) => {
                data.insert_temp(slot(), look);
            }
            None => data.remove::<Arc<Look>>(slot()),
        }
        before
    })
}

/// Dresses the whole app in `look`; `None` puts ours back. Nothing happens when it is worn already.
pub fn wear(ctx: &Context, look: Option<&Arc<Look>>) {
    if worn(ctx).as_ref() == look {
        return;
    }
    swap(ctx, look.cloned());
    for theme in [Theme::Dark, Theme::Light] {
        let current = (*ctx.style_of(theme)).clone();
        ctx.set_style_of(theme, style::styled(current, &palette(ctx, theme)));
    }
    ctx.request_repaint();
}

/// Draws `add` in the colours of `look`, and what comes after it in the app's own again. The
/// corners stay the app's.
pub fn scoped<R>(ui: &mut Ui, look: &Arc<Look>, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let before = swap(&ctx, Some(Arc::clone(look)));
    let own = (**ui.style()).clone();
    ui.set_style(style::styled(own.clone(), &look.of(ctx.theme())));
    let answer = add(ui);
    ui.set_style(own);
    swap(&ctx, before);
    answer
}

/// [`scoped`] for what draws its own ground on the context: a dialog, a popup.
pub fn scoped_over<R>(ctx: &Context, look: &Arc<Look>, add: impl FnOnce() -> R) -> R {
    let before = swap(ctx, Some(Arc::clone(look)));
    let theme = ctx.theme();
    let own = ctx.style_of(theme);
    ctx.set_style_of(theme, style::styled((*own).clone(), &look.of(theme)));
    let answer = add();
    ctx.set_style_of(theme, own);
    swap(ctx, before);
    answer
}

/// Sets the corners of the look worn at the end of every pass.
pub(super) fn install(ctx: &Context) {
    ctx.on_end_pass("ui-theme corners", Arc::new(|ui: &mut Ui| corners(ui.ctx())));
}

/// How round the look worn now has the corners, against ours; `None` leaves them.
fn factor(ctx: &Context) -> Option<f32> {
    let radius = worn(ctx).and_then(|look| look.radius)?;
    Some(f32::from(radius) / f32::from(RADIUS_LARGE))
}

/// What gives shapes the corners of the look worn now, for those that are made after the pass.
pub fn rounding(ctx: &Context) -> impl Fn(&mut [Shape]) + Send + Sync + use<> {
    let factor = factor(ctx);
    move |shapes| {
        let Some(factor) = factor else { return };
        for shape in shapes {
            turn(shape, factor);
        }
    }
}

fn corners(ctx: &Context) {
    let Some(factor) = factor(ctx) else { return };
    let mut layers: Vec<LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    if !layers.contains(&LayerId::background()) {
        layers.push(LayerId::background());
    }
    ctx.graphics_mut(|graphics| {
        for layer in layers {
            let Some(list) = graphics.get_mut(layer) else { continue };
            for at in 0..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(at), |clipped| turn(&mut clipped.shape, factor));
            }
        }
    });
}

/// Makes the corners of `shape` `factor` times as round.
fn turn(shape: &mut Shape, factor: f32) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| turn(shape, factor)),
        Shape::Rect(rect) => {
            let half = rect.rect.width().min(rect.rect.height()) / 2.0;
            let follow = |corner: u8| {
                let is_round_by_height = f32::from(corner) + 0.5 >= half;
                if is_round_by_height {
                    corner
                } else {
                    to_byte((f32::from(corner) * factor).min(half))
                }
            };
            let CornerRadius { nw, ne, sw, se } = rect.corner_radius;
            rect.corner_radius =
                CornerRadius { nw: follow(nw), ne: follow(ne), sw: follow(sw), se: follow(se) };
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::epaint::RectShape;
    use egui::{Color32, Context, CornerRadius, Rect, Shape, Theme, pos2, vec2};

    use super::super::palette::tests::findings;
    use super::super::{DARK, LIGHT, contrast, palette};
    use super::{Look, Named, ROLES, role, scoped, turn, wear};

    fn named<const N: usize>(colors: [(&str, &str); N]) -> Named {
        colors.map(|(role, hex)| (role.to_owned(), hex.to_owned())).into()
    }

    #[test]
    fn three_colours_make_a_whole_palette() {
        let seeds =
            named([("frame", "#1a1210"), ("text_primary", "#f6ece4"), ("accent", "#ffb27d")]);
        let (look, wrong) = Look::read(&seeds, &Named::new(), None);
        assert_eq!(wrong, Vec::<String>::new());
        assert_eq!(look.light, LIGHT, "the half it does not name is ours");
        let dark = look.dark;
        // The steps between the surfaces are ours, in the theme's own warmth.
        assert!(dark.panel.r() > dark.frame.r() && dark.raise.r() > dark.panel.r());
        assert!(dark.panel.r() > dark.panel.b(), "warm: {:?}", dark.panel);
        assert!(contrast(dark.on_accent, dark.accent) >= 3.0, "a dark knob on a light accent");
        assert_eq!(findings(&dark), Vec::<String>::new());
    }

    #[test]
    fn a_theme_that_cannot_be_read_is_lifted_until_it_can() {
        // Every role in the same middle grey, the worst a theme can say.
        let grey: Named = ROLES.iter().map(|role| ((*role).into(), "#777777".into())).collect();
        let (look, _) = Look::read(&grey, &grey, None);
        assert_eq!(findings(&look.dark), Vec::<String>::new());
        assert_eq!(findings(&look.light), Vec::<String>::new());
    }

    #[test]
    fn our_own_palettes_stay_as_they_are() {
        for own in [DARK, LIGHT] {
            assert_eq!(super::readable(own), own);
        }
    }

    #[test]
    fn what_does_not_read_is_named_and_left_out() {
        let odd = named([("frame", "blue"), ("glow", "#ffffff")]);
        let (look, wrong) = Look::read(&odd, &Named::new(), Some(200));
        assert_eq!(look.dark, DARK);
        assert_eq!(look.radius, Some(super::MOST_RADIUS));
        assert_eq!(wrong.len(), 2, "{wrong:?}");
    }

    #[test]
    fn a_look_dresses_the_app_or_one_page_and_comes_off_again() {
        let ctx = Context::default();
        super::super::install(&ctx, bsp_model::settings::Theme::Dark, true);
        let (look, _) = Look::read(&named([("frame", "#1a1210")]), &Named::new(), None);
        let look = Arc::new(look);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let inside = scoped(ui, &look, |ui| (palette(ui.ctx()), ui.visuals().panel_fill));
            assert_eq!(inside, (look.dark, look.dark.frame));
            assert_eq!((palette(ui.ctx()), ui.visuals().panel_fill), (DARK, DARK.frame));
        });
        output.textures_delta.clear();
        wear(&ctx, Some(&look));
        assert_eq!(palette(&ctx), look.dark);
        assert_eq!(ctx.style_of(Theme::Dark).visuals.panel_fill, look.dark.frame);
        wear(&ctx, None);
        assert_eq!(palette(&ctx), DARK);
        assert_eq!(ctx.style_of(Theme::Dark).visuals.panel_fill, DARK.frame);
    }

    #[test]
    fn corners_follow_the_theme_and_pills_stay_round() {
        let turned = |size, corner: u8| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
            let mut shape = Shape::Rect(RectShape::filled(rect, corner, Color32::WHITE));
            turn(&mut shape, 0.5);
            match shape {
                Shape::Rect(rect) => rect.corner_radius,
                _ => CornerRadius::ZERO,
            }
        };
        assert_eq!(turned(vec2(200.0, 100.0), 14), CornerRadius::same(7));
        assert_eq!(turned(vec2(40.0, 22.0), u8::MAX), CornerRadius::same(u8::MAX));
        assert_eq!(turned(vec2(16.0, 16.0), 8), CornerRadius::same(8));
    }

    #[test]
    fn every_role_has_its_place() {
        let mut own = DARK;
        for name in ROLES.iter().chain(&super::NEUTRAL) {
            assert!(role(&mut own, name).is_some(), "{name}");
        }
    }
}
