//! Buttons: 8 px corners, 13/500 words, a 15 px icon 7 px before them.
//!
//! - **Primary** ([`Button::primary`]): the light inverse fill with dark words in 600's room
//!   (drawn a weight lighter, [`TextWeight::lighter`]), the one main action of a view (Trim's
//!   Save).
//! - **Secondary** ([`Button::secondary`]): the field fill (`.tb`), the toolbar's and the
//!   footer's buttons; [`Button::outlined`] adds the 1 px inset edge of Settings' and the clip
//!   details' buttons (`.bt`).
//! - **Subtle** ([`Button::subtle`]): no fill at rest, the hover shade (Trim's Cancel, rows).
//! - **Danger** ([`Button::danger`]): the red fill with dark words, confirming a destructive step.
//! - **Icon** ([`Button::icon`], [`action`]): 36 by 36, no fill at rest (`.ib`), the 18 px icon;
//!   [`Button::icon_small`] 32 by 32 with the 16 px icon in the secondary ink (the clip details'
//!   close button: its cross is 8 by 8, as a 16 px SVG icon draws it).
//!
//! Heights follow the control-height ladder: 32 by default (a row, a card, a dialog's foot),
//! [`Button::head`] 34 (a page or panel head, the selection bar), [`Button::bar`] 36 (the
//! transport, Trim's control row, a panel's foot); an icon button is a bar's unless told otherwise.
//! [`Button::small`] 28 is an inline action ([`inline_action`]). [`Button::key_hint`] puts a key
//! cap after the words ("Set start I", "Save Enter"), its key in the words' weight.
//!
//! **One control per job**:
//! - A destructive confirmation is [`Button::danger`] without an icon: its words say what goes
//!   ("Delete clip", "Remove after upload").
//! - A clip's favourite is [`favourite`], the star toggle, wherever a clip's favourite shows.
//! - A word that acts beside a line or a row (Reset, Export) is [`inline_action`]: a subtle
//!   button, never a bare or underlined word.
//!
//! **Toggles.** A secondary or icon button can be an on/off toggle ([`Button::pressed`],
//! [`toggle`]): while on it takes the raised fill with the strong inset ring (Trim's Loop); screen
//! readers hear a toggled button.
//!
//! Hover eases in, a press tints at once, a disabled button stays in place and fades (UL-08). The
//! icon is its own drawing, never part of the label string, so the accessible name is the words. A
//! button that can be busy keeps its icon slot and swaps the icon for a spinner, so its width
//! never changes while the work runs; the spinner is a bounded loop (UR-03) that stands still
//! under reduced motion and behind other windows.

use std::sync::Arc;

use egui::accesskit::Role;
use egui::{
    Color32, Galley, Id, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::icons::{self, Action, Icon};
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, motion};

use crate::controls::chips;

/// Gap between the icon and the words (`.tb`: 7), and between the words and a key hint (`.kc` after
/// the words: 7).
const ICON_GAP: f32 = 7.0;
const HINT_GAP: f32 = 7.0;
/// The small icon button's icon: a 16 px close icon whose cross spans 12 of its 24 units (8 px),
/// the app's own cross ([`icons::X`]).
const SMALL_ICON: f32 = 16.0;
/// The spinner's cycle and how long it turns before it stands still (our own bound: a job past
/// it shows its own progress).
const SPINNER: motion::Loop = motion::Loop { period: 0.9, bound: 30.0 };
/// Points along the spinner's arc.
const SPINNER_POINTS: u16 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Secondary,
    Danger,
    Subtle,
    /// [`Kind::Subtle`] in the secondary ink: the small icon button's.
    Quiet,
}

/// A button's height: its rung of the ladder (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Height {
    Small,
    Row,
    Head,
    Bar,
}

impl Height {
    const fn points(self) -> f32 {
        match self {
            Self::Small => tokens::CONTROL_HEIGHT_SMALL,
            Self::Row => tokens::ROW_CONTROL,
            Self::Head => tokens::HEAD_CONTROL,
            Self::Bar => tokens::BAR_CONTROL,
        }
    }

    /// The room on either side of the content (`.tb` 12, Trim's `.tb` 14, an inline action's 8).
    const fn padding(self) -> f32 {
        match self {
            Self::Small => tokens::SPACE_S,
            Self::Row | Self::Head => tokens::SPACE_M,
            Self::Bar => tokens::GAP_14,
        }
    }
}

/// A button to [`Button::show`]: its kind, an optional icon and label, its tooltip and state.
#[must_use]
pub struct Button<'a> {
    kind: Kind,
    icon: Option<Icon>,
    icon_size: f32,
    label: Option<&'a str>,
    /// The accessible name of an icon-only button.
    name: Option<&'a str>,
    tooltip: Option<&'a str>,
    key_hint: Option<&'a str>,
    /// Between the words and the key hint.
    hint_gap: f32,
    /// `Some` for a button that can be busy: it keeps an icon slot in both states.
    busy: Option<bool>,
    /// `Some` for an on/off toggle, on while `true` (module doc, Toggles).
    toggled: Option<bool>,
    height: Height,
    is_outlined: bool,
    min_width: f32,
}

impl<'a> Button<'a> {
    /// The one main action of a view: the light fill.
    pub fn primary(label: &'a str) -> Self {
        Self::new(Kind::Primary, Some(label))
    }

    /// A neutral action on the field fill.
    pub fn secondary(label: &'a str) -> Self {
        Self::new(Kind::Secondary, Some(label))
    }

    /// Filled red: confirms a destructive step ("Delete clip").
    pub fn danger(label: &'a str) -> Self {
        Self::new(Kind::Danger, Some(label))
    }

    /// No fill at rest: rows, toasts, Cancel.
    pub fn subtle(label: &'a str) -> Self {
        Self::new(Kind::Subtle, Some(label))
    }

    /// A 36 px square icon-only button; `tooltip` names the action (and its key) and is its name.
    pub fn icon(icon: Icon, tooltip: &'a str) -> Self {
        Self {
            icon: Some(icon),
            icon_size: tokens::ICON_LARGE,
            name: Some(tooltip),
            tooltip: Some(tooltip),
            height: Height::Bar,
            ..Self::new(Kind::Subtle, None)
        }
    }

    /// A 32 px square icon-only button with the 13 px icon in the secondary ink (module doc);
    /// `tooltip` names the action and is its name.
    pub fn icon_small(icon: Icon, tooltip: &'a str) -> Self {
        Self {
            kind: Kind::Quiet,
            icon_size: SMALL_ICON,
            height: Height::Row,
            ..Self::icon(icon, tooltip)
        }
    }

    fn new(kind: Kind, label: Option<&'a str>) -> Self {
        Self {
            kind,
            icon: None,
            icon_size: tokens::ICON_INLINE,
            label,
            name: None,
            tooltip: None,
            key_hint: None,
            hint_gap: HINT_GAP,
            busy: None,
            toggled: None,
            height: Height::Row,
            is_outlined: false,
            min_width: 0.0,
        }
    }

    /// A leading icon.
    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The icon at another size (the pager's 16, the transport's 17).
    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// A key cap after the words (`.kc`): "Set start I", "Save Enter".
    pub fn key_hint(mut self, key: &'a str) -> Self {
        self.key_hint = Some(key);
        self
    }

    /// The key hint `gap` after the words instead of 7: the clip details' footer (`.bt`:
    /// `gap: 8px`).
    pub fn hint_gap(mut self, gap: f32) -> Self {
        self.hint_gap = gap;
        self
    }

    /// The button can be busy, and is while `is_busy`: the spinner takes the icon slot, the
    /// button takes no clicks and keeps its width.
    pub fn busy(mut self, is_busy: bool) -> Self {
        self.busy = Some(is_busy);
        self
    }

    /// The button is an on/off toggle, on while `is_on` (module doc, Toggles); the caller flips
    /// its value on a click.
    pub fn pressed(mut self, is_on: bool) -> Self {
        self.toggled = Some(is_on);
        self
    }

    /// A head's 34 px height (module doc).
    pub fn head(mut self) -> Self {
        self.height = Height::Head;
        self
    }

    /// A bar's 36 px height (module doc).
    pub fn bar(mut self) -> Self {
        self.height = Height::Bar;
        self
    }

    /// An inline action's 28 px height, 8 beside the words (module doc).
    pub fn small(mut self) -> Self {
        self.height = Height::Small;
        self
    }

    /// The accessible name in place of the words: an action that says what it acts on ("Reset
    /// Frame rate", "Delete the 3 clips selected").
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// The 1 px inset edge of Settings' and the details' buttons (`.bt`).
    pub fn outlined(mut self) -> Self {
        self.is_outlined = true;
        self
    }

    /// At least `width` wide, its content centred (the details' footer halves).
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    /// The width this button takes, for rows that plan their room.
    pub fn width(&self, ui: &Ui) -> f32 {
        let content = self.content_width(ui, self.label.map(|label| label_galley(ui, self, label)));
        self.outer_width(content)
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        paint(ui, &self)
    }

    fn has_icon_slot(&self) -> bool {
        self.icon.is_some() || self.busy.is_some()
    }

    /// 500 words (`.tb`); the primary's 600. The words and the key cap after them take this
    /// weight's room.
    fn weight(&self) -> TextWeight {
        if self.kind == Kind::Primary { TextWeight::Semibold } else { TextWeight::Medium }
    }

    /// 13 px words in `weight`.
    fn font_of(weight: TextWeight) -> egui::FontId {
        egui::FontId::new(TypeRole::Control.size(), fonts::family(weight))
    }

    /// The weight the words are drawn in: the primary's dark words on its light fill a step
    /// lighter ([`TextWeight::lighter`]), in the room of [`Self::weight`].
    fn drawn_weight(&self) -> TextWeight {
        if self.kind == Kind::Primary { self.weight().lighter() } else { self.weight() }
    }

    fn content_width(&self, ui: &Ui, label: Option<Arc<Galley>>) -> f32 {
        let icon = if self.has_icon_slot() { self.icon_size } else { 0.0 };
        let words = label.map_or(0.0, |galley| galley.size().x);
        let gap = if icon > 0.0 && words > 0.0 { ICON_GAP } else { 0.0 };
        let hint = self
            .key_hint
            .map_or(0.0, |key| self.hint_gap + chips::key_hint_width(ui, key, self.weight()));
        icon + gap + words + hint
    }

    fn outer_width(&self, content: f32) -> f32 {
        let height = self.height.points();
        if self.label.is_none() {
            return height.max(self.min_width);
        }
        (content + 2.0 * self.height.padding()).max(height).max(self.min_width)
    }
}

/// The square icon button of `action`, with "Label (Key)" as its tooltip.
pub fn action(ui: &mut Ui, action: Action) -> Response {
    let button = Button { tooltip: None, ..Button::icon(action.icon(), action.label()) };
    let response = paint(ui, &button);
    response.on_hover_ui(|ui| {
        ui.label(action.tooltip());
    })
}

/// An icon-only on/off button: on, the raised fill and `on_icon`; off, `off_icon`. One size in
/// both states; reported as a toggled button.
pub fn toggle(
    ui: &mut Ui,
    (off_icon, on_icon): (Icon, Icon),
    is_on: bool,
    tooltip: &str,
) -> Response {
    let icon = if is_on { on_icon } else { off_icon };
    Button::icon(icon, tooltip).pressed(is_on).show(ui)
}

/// A clip's favourite (module doc): the star toggle, lit and pressed while `is_on`, named
/// "Favourite" with what a click does and its key as the tooltip. A bar's 36 px icon button;
/// [`Button::head`] in a head.
pub fn favourite(is_on: bool) -> Button<'static> {
    let tooltip = if is_on { FAVOURITE_OFF } else { FAVOURITE_ON };
    Button { name: Some(FAVOURITE), ..Button::icon(icons::STAR, tooltip).pressed(is_on) }
}

/// The favourite toggle's name and its tooltips.
pub const FAVOURITE: &str = "Favourite";
const FAVOURITE_ON: &str = "Add to favourites (F)";
const FAVOURITE_OFF: &str = "Remove from favourites (F)";

/// An inline action (module doc): `words` as a subtle 28 px button whose right edge stands at
/// `right_middle`'s x and whose middle at its y, named `name`; greyed and deaf to clicks
/// unless `is_enabled`. Its response, to which the caller gives its tooltip; it takes no room in
/// `ui`'s layout.
pub fn inline_action(
    ui: &mut Ui,
    right_middle: egui::Pos2,
    (words, name): (&str, &str),
    is_enabled: bool,
) -> Response {
    let button = Button::subtle(words).small().named(name);
    let size = vec2(button.width(ui), tokens::CONTROL_HEIGHT_SMALL);
    let rect =
        Rect::from_min_size(pos2(right_middle.x - size.x, right_middle.y - size.y / 2.0), size);
    crate::within(ui, rect, |ui| {
        if !is_enabled {
            ui.disable();
        }
        button.show(ui)
    })
}

/// The width an [`inline_action`] saying `words` takes.
pub fn inline_action_width(ui: &Ui, words: &str) -> f32 {
    Button::subtle(words).small().width(ui)
}

/// The width a labelled 32 px button takes, with or without an icon slot (an icon or `busy`),
/// for rows that plan their room.
pub fn width_of(ui: &Ui, label: &str, has_icon: bool) -> f32 {
    let mut button = Button::secondary(label);
    if has_icon {
        button = button.with_icon(icons::CIRCLE);
    }
    button.width(ui)
}

/// The label in the placeholder colour: the ink is chosen as it is painted, since a toggle's
/// follows its fill.
fn label_galley(ui: &Ui, button: &Button<'_>, label: &str) -> Arc<Galley> {
    let font = Button::font_of(button.weight());
    text::line(ui, label, font, Color32::PLACEHOLDER, f32::INFINITY)
}

/// How a button stands this frame.
#[derive(Clone, Copy)]
struct Look {
    is_pressed: bool,
    hover: f32,
    /// 0 off to 1 on, easing with a toggle's state.
    active: f32,
}

fn paint(ui: &mut Ui, button: &Button<'_>) -> Response {
    let palette = theme::palette(ui.ctx());
    let label = button.label.map(|label| label_galley(ui, button, label));
    let content = button.content_width(ui, label.clone());
    let size = vec2(button.outer_width(content), button.height.points());
    let is_busy = button.busy == Some(true);
    let sense = if is_busy { Sense::hover() } else { Sense::click() };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);
    let name = button.name.or(button.label).unwrap_or_default();
    let is_actionable = response.enabled() && !is_busy;
    let is_on = button.toggled == Some(true);
    response.widget_info(|| match button.toggled {
        Some(is_on) => WidgetInfo::selected(Role::Button, is_actionable, is_on, name),
        None => WidgetInfo::labeled(Role::Button, is_actionable, name),
    });
    if is_busy {
        let busy = ui.interact(rect, response.id.with("busy"), Sense::hover());
        busy.widget_info(|| {
            WidgetInfo::labeled(Role::ProgressIndicator, true, format!("{name} in progress"))
        });
    } else {
        motion::Loop::reset(ui.ctx(), spinner_id(response.id));
    }
    if ui.is_rect_visible(rect) {
        let look = Look {
            is_pressed: is_actionable && response.is_pointer_button_down_on(),
            hover: if is_actionable {
                crate::layout::row::hover_amount(ui, &response)
            } else {
                0.0
            },
            active: motion::fade(ui.ctx(), response.id.with("active"), is_on, motion::FAST),
        };
        let (fill, stroke) = surface(button, look, &palette);
        ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, stroke, StrokeKind::Inside);
        paint_content(ui, button, (rect, response.id), (label, content), &palette);
        crate::focus::ring_control(ui, &response, rect);
    }
    if let Some(tooltip) = button.tooltip {
        response = response.on_hover_text(tooltip);
    }
    response
}

fn spinner_id(button: Id) -> Id {
    button.with("spinner")
}

/// The words' and the icon's colour of a `kind` button.
fn ink(kind: Kind, palette: &Palette) -> Color32 {
    match kind {
        Kind::Primary => palette.on_inverse,
        Kind::Danger => palette.on_danger,
        Kind::Secondary | Kind::Subtle => palette.text_control,
        Kind::Quiet => palette.text_secondary,
    }
}

/// Fill and inset edge of `button` in its `look`.
fn surface(button: &Button<'_>, look: Look, palette: &Palette) -> (Color32, Stroke) {
    let Look { is_pressed, hover, active } = look;
    let tint = |rest: Color32| {
        if is_pressed {
            rest.blend(palette.pressed)
        } else {
            rest.blend(palette.hover.gamma_multiply(hover))
        }
    };
    let edge =
        if button.is_outlined { Stroke::new(1.0, palette.line_strong) } else { Stroke::NONE };
    let toggled = |rest: Color32, edge: Stroke| {
        let ring = Stroke::new(1.0, palette.edge_strong);
        let stroke =
            if active > 0.0 { Stroke::new(1.0, mix(edge.color, ring.color, active)) } else { edge };
        (tint(mix(rest, palette.raise, active)), stroke)
    };
    match button.kind {
        Kind::Primary => (mix(palette.inverse, palette.text_strong, hover * 0.5), Stroke::NONE),
        Kind::Danger if is_pressed => (palette.danger_hover.blend(palette.pressed), Stroke::NONE),
        Kind::Danger => (mix(palette.danger, palette.danger_hover, hover), Stroke::NONE),
        Kind::Secondary => toggled(palette.field, edge),
        Kind::Subtle | Kind::Quiet => toggled(Color32::TRANSPARENT, edge),
    }
}

/// The icon slot (or its spinner), the label and the key hint, centred on the button's rect.
fn paint_content(
    ui: &Ui,
    button: &Button<'_>,
    (rect, id): (Rect, Id),
    (label, content): (Option<Arc<Galley>>, f32),
    palette: &Palette,
) {
    let has_icon = button.has_icon_slot();
    let icon_width = if has_icon { button.icon_size } else { 0.0 };
    let gap = if has_icon && label.is_some() { ICON_GAP } else { 0.0 };
    let mut x = rect.center().x - content / 2.0;
    let color = ink(button.kind, palette);
    if has_icon {
        let slot = Rect::from_center_size(
            pos2(x + icon_width / 2.0, rect.center().y),
            vec2(icon_width, icon_width),
        );
        if button.busy == Some(true) {
            spinner(ui, spinner_id(id), slot, color);
        } else if let Some(icon) = button.icon {
            let icon = icon.lit(button.toggled == Some(true));
            crate::glyph::paint(ui, icon, slot.center(), button.icon_size, color);
        }
        x += icon_width + gap;
    }
    if let (Some(galley), Some(words)) = (label, button.label) {
        let width = galley.size().x;
        let drawn = if button.drawn_weight() == button.weight() {
            galley
        } else {
            let font = Button::font_of(button.drawn_weight());
            text::line(ui, words, font, Color32::PLACEHOLDER, f32::INFINITY)
        };
        let at = pos2(x + (width - drawn.size().x) / 2.0, rect.center().y - drawn.size().y / 2.0);
        ui.painter().galley(at, drawn, color);
        x += width;
    }
    if let Some(key) = button.key_hint {
        let on_light = button.kind == Kind::Primary;
        let left_center = pos2(x + button.hint_gap, rect.center().y);
        chips::paint_key_hint(ui, key, left_center, (on_light, button.weight()));
    }
}

/// A three-quarter arc turning in `slot` while the bound loop runs; the still notch otherwise.
pub fn spinner(ui: &Ui, id: Id, slot: Rect, color: Color32) {
    let Some(phase) = SPINNER.phase(ui.ctx(), id, 0) else {
        crate::glyph::paint(ui, icons::CIRCLE_NOTCH, slot.center(), icons::SIZE, color);
        return;
    };
    let radius = slot.width() / 2.0 - 1.5;
    let start = phase * std::f32::consts::TAU;
    let sweep = std::f32::consts::TAU * 0.75;
    let points = (0..=SPINNER_POINTS)
        .map(|step| {
            let angle = start + sweep * f32::from(step) / f32::from(SPINNER_POINTS);
            slot.center() + radius * vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter().add(Shape::line(points, Stroke::new(2.0, color)));
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::accesskit::{Role, Toggled};
    use egui::epaint::{RectShape, Shape};
    use egui::{Color32, Rect, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use ui_theme::theme::fonts::{self, TextWeight};
    use ui_theme::theme::{self, icons, tokens};

    use super::{Button, toggle};

    fn harness<'a>(app: impl FnMut(&mut egui::Ui) + 'a) -> Harness<'a> {
        Harness::builder()
            .with_size(vec2(600.0, 120.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(app)
    }

    #[test]
    fn a_busy_button_keeps_its_width_and_takes_no_clicks() {
        let busy = Rc::new(Cell::new(false));
        let clicks = Rc::new(Cell::new(0));
        let (state, counted) = (busy.clone(), clicks.clone());
        let mut harness = harness(move |ui| {
            ui.horizontal(|ui| {
                if Button::primary("Export")
                    .with_icon(icons::EXPORT)
                    .busy(state.get())
                    .show(ui)
                    .clicked()
                {
                    counted.set(counted.get() + 1);
                }
                Button::secondary("Rescan").busy(state.get()).show(ui);
            });
        });
        harness.run();
        let idle = (harness.get_by_label("Export").rect(), harness.get_by_label("Rescan").rect());
        busy.set(true);
        harness.run();
        let working =
            (harness.get_by_label("Export").rect(), harness.get_by_label("Rescan").rect());
        assert_eq!(idle, working, "busy buttons keep their rects");
        assert!(
            harness
                .query_by_label("Export in progress")
                .is_some_and(|node| node.accesskit_node().role() == Role::ProgressIndicator)
        );
        harness.get_by_label("Export").click();
        harness.run();
        assert_eq!(clicks.get(), 0, "a busy button takes no clicks");
    }

    /// The plates painted on `rect` in the last frame.
    fn plate_on(harness: &Harness<'_>, rect: Rect) -> Option<RectShape> {
        fn plates(shape: &Shape, found: &mut Vec<RectShape>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| plates(shape, found)),
                Shape::Rect(plate) => found.push(plate.clone()),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            plates(&clipped.shape, &mut found);
        }
        let near =
            |a: Rect, b: Rect| (a.min - b.min).length() < 0.5 && (a.max - b.max).length() < 0.5;
        found.into_iter().find(|plate| near(plate.rect, rect))
    }

    #[test]
    fn the_boards_heights_and_fills() {
        let mut harness = harness(|ui| {
            ui.horizontal(|ui| {
                Button::primary("Save").bar().key_hint("Enter").show(ui);
                Button::secondary("Favourite").head().with_icon(icons::STAR).show(ui);
                Button::secondary("Change").outlined().show(ui);
                Button::subtle("Cancel").bar().show(ui);
                Button::icon(icons::GEAR, "Settings").show(ui);
                Button::icon_small(icons::X, "Close details").show(ui);
            });
        });
        harness.run();
        let palette = theme::DARK;
        let cases = [
            ("Save", tokens::BAR_CONTROL, palette.inverse),
            ("Favourite", tokens::HEAD_CONTROL, palette.field),
            ("Change", tokens::ROW_CONTROL, palette.field),
            ("Cancel", tokens::BAR_CONTROL, Color32::TRANSPARENT),
            ("Settings", tokens::BAR_CONTROL, Color32::TRANSPARENT),
            ("Close details", tokens::ROW_CONTROL, Color32::TRANSPARENT),
        ];
        for (name, height, fill) in cases {
            let rect = harness.get_by_label(name).rect();
            assert_eq!(rect.height(), height, "{name}");
            let plate = plate_on(&harness, rect).expect("a plate");
            assert_eq!(plate.fill, fill, "{name}");
            assert_eq!(plate.corner_radius.nw, tokens::RADIUS_CONTROL, "{name}: 8 px corners");
        }
        let change = plate_on(&harness, harness.get_by_label("Change").rect()).expect("plate");
        assert_eq!(change.stroke.color, palette.line_strong, "the .bt inset edge");
        let settings = harness.get_by_label("Settings").rect();
        assert_eq!(settings.width(), tokens::BAR_CONTROL, "a square icon button");
        let close = harness.get_by_label("Close details").rect();
        assert_eq!(close.size(), vec2(32.0, 32.0), "the details' 32 px close square");
    }

    /// The galleys painted in the last frame: their text and their first section's font.
    fn painted(harness: &Harness<'_>) -> Vec<(String, egui::FontId)> {
        fn texts(shape: &Shape, found: &mut Vec<(String, egui::FontId)>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
                Shape::Text(text) => {
                    let font = text.galley.job.sections[0].format.font_id.clone();
                    found.push((text.galley.text().to_owned(), font));
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            texts(&clipped.shape, &mut found);
        }
        found
    }

    /// Trim: Save's words take 600's room but draw at 500 on the light fill (the browser's
    /// dark-on-light 600 has the ink of egui's 500), its key cap's "Enter" in the words' 600 room
    /// (`.kc` inherits the weight) drawn the same step lighter; the details: the close cross from
    /// the 16 px icon, 8 by 8.
    #[test]
    fn the_primary_draws_its_words_a_weight_lighter_in_their_own_room() {
        let mut harness = harness(|ui| {
            ui.horizontal(|ui| {
                Button::primary("Save").bar().key_hint("Enter").show(ui);
                Button::secondary("Set start").bar().key_hint("I").show(ui);
                Button::icon_small(icons::X, "Close details").show(ui);
            });
        });
        harness.run();
        let family = fonts::family;
        let painted = painted(&harness);
        let font_of = |words: &str| {
            painted.iter().find(|(text, _)| text == words).map(|(_, font)| font.clone())
        };
        assert_eq!(font_of("Save").map(|font| font.family), Some(family(TextWeight::Medium)));
        assert_eq!(font_of("Enter").map(|font| font.family), Some(family(TextWeight::Medium)));
        let start = font_of("Set start").map(|font| font.family);
        assert_eq!(start, Some(family(TextWeight::Medium)), "a secondary's words as they are");
        assert_eq!(font_of("I").map(|font| font.family), Some(family(TextWeight::Medium)));
        let close = harness.get_by_label("Close details").rect();
        let icon = harness.output().shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Rect(icon) if icon.brush.is_some() && close.contains_rect(icon.rect) => {
                Some(icon.rect)
            }
            _ => None,
        });
        let side = icon.map(|icon| icon.width());
        assert_eq!(side, Some(16.0), "the cross spans half its 16 px box: 8 by 8");
        // 28 of padding, the words in 600's room (30.8), 7, the cap round "Enter" in 600 (40.0).
        let save = harness.get_by_label("Save").rect();
        assert!((save.width() - 105.84).abs() < 0.5, "105.84: {save:?}");
    }

    #[test]
    fn a_key_hint_stands_7_after_the_words() {
        let measured = Rc::new(Cell::new((0.0_f32, 0.0_f32, 0.0_f32)));
        let shared = measured.clone();
        let mut harness = harness(move |ui| {
            let hinted = Button::secondary("Set start").bar().key_hint("I").show(ui);
            let plain = Button::secondary("Set end").bar().show(ui);
            let cap = super::chips::key_hint_width(ui, "I", TextWeight::Medium);
            let words = |text| super::label_galley(ui, &Button::secondary(text), text).size().x;
            let hinted_words = words("Set start");
            let plain_words = words("Set end");
            shared.set((hinted.rect.width() - hinted_words, plain.rect.width() - plain_words, cap));
        });
        harness.run();
        let (hinted, plain, cap) = measured.get();
        assert!(
            (hinted - plain - cap - 7.0).abs() < 0.01,
            "words, 7, the cap: {hinted} against {plain} with a {cap} cap"
        );
    }

    #[test]
    fn a_pressed_toggle_takes_the_raised_fill_and_ring_labelled_or_icon_only() {
        let on = Rc::new(Cell::new(false));
        let shared = on.clone();
        let mut harness = harness(move |ui| {
            ui.horizontal(|ui| {
                let is_on = shared.get();
                let looped = Button::secondary("Loop").bar().pressed(is_on).show(ui);
                let speaker = (icons::SPEAKER_HIGH, icons::SPEAKER_X);
                toggle(ui, speaker, is_on, "Mute game audio");
                if looped.clicked() {
                    shared.set(!is_on);
                }
            });
        });
        harness.run();
        let looped = harness.get_by_label("Loop");
        assert_eq!(looped.accesskit_node().toggled(), Some(Toggled::False));
        let fill = plate_on(&harness, looped.rect()).map(|plate| plate.fill);
        assert_eq!(fill, Some(theme::DARK.field), "off: the field fill");
        looped.click();
        harness.run();
        harness.event(egui::Event::PointerGone);
        harness.run();
        assert!(on.get(), "the caller flipped it");
        for name in ["Loop", "Mute game audio"] {
            let node = harness.get_by_label(name);
            assert_eq!(node.accesskit_node().toggled(), Some(Toggled::True), "{name}");
            let plate = plate_on(&harness, node.rect()).expect("a plate");
            assert_eq!(plate.fill, theme::DARK.raise, "{name}: the raised fill");
            assert_eq!(plate.stroke.color, theme::DARK.edge_strong, "{name}: the strong ring");
        }
    }
}
