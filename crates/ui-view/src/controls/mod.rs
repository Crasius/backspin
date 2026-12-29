//! What a user can do something with: the app's own controls, and any other node that takes a
//! click, a drag, a drop or has a menu.
//!
//! A control draws itself at the cursor of the `ui` it gets, so it stands in a view's layout and in
//! a settings row alike. What the user makes of it shows at once ([`crate::controls::state`]).
//!
//! - **Buttons come in the app's three heights**: a row's; a page head's and a small one where the
//!   view gives that height.
//! - **A chip that can be taken out** has its cross, and one with a plus that can be clicked is a
//!   suggestion: both are the app's own small pills.

pub(crate) mod choices;
pub(crate) mod drag;
pub(crate) mod field;
pub(crate) mod menus;
pub(crate) mod picker;
pub(crate) mod state;
pub(crate) mod typed;

use backspin_contract::view::{Choice, Kind, Node, On, Value, Weight};
use egui::accesskit::Role;
use egui::{Color32, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::{self, TagGround};
use ui_widgets::controls::number::Number;
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::{dropdown, menu, slider, toggles};
use ui_widgets::elide;
use ui_widgets::layout::row;

use crate::look;
use crate::painter::Drawer;

/// Beside the words of a dropdown: 12 before them, 8 to the 12 wide chevron, 10 after it.
const DROPDOWN_ROOM: f32 = 42.0;
/// A dropdown does not grow past this for its longest choice.
const DROPDOWN_MOST: f32 = 320.0;
/// From this many choices on a select's list has a field to narrow it.
const LONG: usize = 13;
/// A slider's track and the gap before it.
const SLIDER: f32 = tokens::PANEL_DROPDOWN_WIDTH + tokens::GAP_10;

pub(crate) fn is_control(node: &Node) -> bool {
    pill(node).is_some()
        || matches!(
            node.kind,
            Kind::Button { .. }
                | Kind::Link { .. }
                | Kind::Toggle { .. }
                | Kind::Check { .. }
                | Kind::Field { .. }
                | Kind::Secret { .. }
                | Kind::Number { .. }
                | Kind::Rate { .. }
                | Kind::Hour(_)
                | Kind::Flash { .. }
                | Kind::Slider { .. }
                | Kind::Select { .. }
                | Kind::Segments { .. }
                | Kind::Tabs { .. }
                | Kind::Menu { .. }
        )
}

/// A chip a user does something with (module doc).
pub(crate) enum Pill<'n> {
    Tag(&'n str),
    Suggestion(&'n str),
}

pub(crate) fn pill(node: &Node) -> Option<Pill<'_>> {
    let Kind::Chip { text, icon } = &node.kind else { return None };
    if node.action(On::Remove).is_some() {
        return Some(Pill::Tag(text));
    }
    let is_offered = icon.as_ref().is_some_and(|icon| look::icon(icon) == icons::PLUS);
    (is_offered && node.action(On::Click).is_some()).then_some(Pill::Suggestion(text))
}

/// The app's button for a node, `None` when it is none. In a settings row it stands on the card
/// without a line around it, as the app's own settings pages have it.
fn button(node: &Node, is_in_settings: bool) -> Option<Button<'_>> {
    let (label, icon, weight, busy) = match &node.kind {
        Kind::Button { label, icon, weight, is_busy } => (label, icon, *weight, *is_busy),
        Kind::Menu { label, icon, .. } if label.is_empty() || icon.is_some() => {
            (label, icon, Weight::Normal, false)
        }
        Kind::Link { label } => {
            return Some(Button::secondary(label).outlined().opens_browser());
        }
        _ => return None,
    };
    let icon = icon.as_ref().map(look::icon);
    let is_head = node.look.height.is_some_and(|height| height >= tokens::HEAD_CONTROL);
    let is_small = node.look.height.is_some_and(|height| height <= tokens::CONTROL_HEIGHT_SMALL);
    let button = if label.is_empty() {
        let icon = icon.unwrap_or(icons::DOTS_THREE);
        if is_head {
            Button::icon(icon, &node.look.hint)
        } else {
            Button::icon_small(icon, &node.look.hint)
        }
    } else {
        let button = match weight {
            Weight::Normal if is_in_settings => Button::secondary(label),
            Weight::Normal => Button::secondary(label).outlined(),
            Weight::Primary => Button::primary(label),
            Weight::Quiet => Button::subtle(label),
            Weight::Danger => Button::danger(label),
        };
        if let Some(icon) = icon { button.with_icon(icon) } else { button }
    };
    let button = if node.look.name.is_empty() { button } else { button.named(&node.look.name) };
    let button = match (is_head, is_small) {
        (true, _) => button.head(),
        (false, true) => button.small(),
        (false, false) => button,
    };
    Some(if busy { button.busy(true) } else { button })
}

/// The width a button of `node` takes: its own, or that of the longest words it has at times.
fn button_width(ui: &Ui, node: &Node, button: &Button<'_>) -> f32 {
    let others = node.look.room_for.iter().map(|other| Button::secondary(other).width(ui));
    others.fold(button.width(ui), f32::max)
}

/// Whether a button being drawn has a ground of its own under it, and so no line around it.
const fn stands_on_a_ground(d: &Drawer<'_, '_>) -> bool {
    d.setting.is_some() || d.is_plain
}

/// What each choice is called: its label, or its hint where it has none.
fn labels(choices: &[Choice]) -> Vec<&str> {
    let mut labels = Vec::with_capacity(choices.len());
    for Choice { label, hint, .. } in choices {
        labels.push(if label.is_empty() { hint.as_str() } else { label.as_str() });
    }
    labels
}

fn place(chosen: Option<u32>) -> usize {
    chosen.map_or(usize::MAX, |chosen| chosen as usize)
}

/// The size a control takes where there is room.
pub(crate) fn size(ui: &Ui, node: &Node) -> Vec2 {
    let words = |words: &str, role: TypeRole| elide::width(ui, words, role.font());
    // The line takes no room.
    if let Some(button) = button(node, false) {
        return vec2(button_width(ui, node, &button), tokens::ROW_CONTROL);
    }
    if let Some(pill) = pill(node) {
        let width = match pill {
            Pill::Tag(words) => chips::tag_width(ui, words),
            Pill::Suggestion(words) => chips::suggestion_width(ui, words),
        };
        return vec2(width, tokens::CONTROL_HEIGHT_SMALL);
    }
    match &node.kind {
        Kind::Toggle { label, .. } if label.is_empty() => {
            vec2(tokens::SWITCH.x, tokens::ROW_CONTROL)
        }
        Kind::Toggle { label, .. } => {
            let label = tokens::GAP_10 + words(label, TypeRole::Label);
            vec2(tokens::SWITCH.x + label, tokens::ROW_CONTROL)
        }
        Kind::Check { label, .. } => {
            let label = words(label, TypeRole::Body);
            vec2(tokens::ICON + tokens::SPACE_S + label, tokens::CONTROL_HEIGHT_SMALL)
        }
        Kind::Field { lines, .. } => field::size(ui, *lines),
        Kind::Secret { .. } => field::size(ui, 1),
        Kind::Hour(_) => vec2(tokens::ROW_STEPPER_WIDTH, tokens::ROW_CONTROL),
        Kind::Rate { .. } => {
            let unit = tokens::SPACE_M + tokens::PANEL_DROPDOWN_WIDTH;
            vec2(tokens::ROW_STEPPER_WIDTH + unit, tokens::ROW_CONTROL)
        }
        Kind::Number { value, unit, .. } => {
            let signs = 2.0 * (tokens::ROW_CONTROL + tokens::SPACE_S);
            let own = words(&value.to_string(), TypeRole::Lead) + signs;
            vec2(own.max(tokens::ROW_STEPPER_WIDTH) + unit_room(ui, unit), tokens::ROW_CONTROL)
        }
        Kind::Slider { min, max, step, unit, .. } => {
            let end = |end: f64| words(&with_unit(end, *step, unit), TypeRole::Group);
            vec2(end(*min).max(end(*max)) + SLIDER, tokens::CONTROL_HEIGHT_SMALL)
        }
        Kind::Select { choices, .. } => {
            let widest = labels(choices).into_iter().map(|own| words(own, TypeRole::Control));
            let own = (widest.fold(0.0, f32::max) + DROPDOWN_ROOM).ceil();
            vec2(own.clamp(tokens::PANEL_DROPDOWN_WIDTH, DROPDOWN_MOST), tokens::ROW_CONTROL)
        }
        Kind::Menu { label, .. } => {
            vec2((words(label, TypeRole::Control) + DROPDOWN_ROOM).ceil(), tokens::ROW_CONTROL)
        }
        Kind::Segments { choices, chosen } => {
            let width = tabs::segmented_width(ui, Segments::Row, &labels(choices), place(*chosen));
            vec2(width, tokens::ROW_CONTROL)
        }
        Kind::Tabs { choices, .. } => {
            vec2(tabs::tabs_width(ui, &labels(choices)), tabs::TAB_HEIGHT)
        }
        _ => Vec2::ZERO,
    }
}

/// How narrow a control can be that likes to be `wide`.
pub(crate) fn least(node: &Node, wide: f32) -> f32 {
    match node.kind {
        Kind::Field { .. } | Kind::Secret { .. } | Kind::Select { .. } => {
            wide.min(tokens::ROW_STEPPER_WIDTH)
        }
        Kind::Tabs { .. } => wide.min(tokens::PANEL_DROPDOWN_WIDTH),
        _ => wide,
    }
}

/// The name of a control that shows none, for a screen reader: its own, its settings row's, or its
/// hint.
pub(crate) fn name<'n>(d: &Drawer<'n, '_>, node: &'n Node) -> &'n str {
    if node.look.name.is_empty() { d.setting.unwrap_or(&node.look.hint) } else { &node.look.name }
}

/// Draws a control at the cursor of `ui`.
pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id) {
    let response = match &node.kind {
        Kind::Button { .. } | Kind::Link { .. } => pressed(d, ui, node),
        Kind::Menu { label, entries, .. } => {
            let owner = if let Some(button) = button(node, stands_on_a_ground(d)) {
                button.show(ui)
            } else {
                let width = size(ui, node).x.min(ui.available_width());
                dropdown::panel_dropdown(ui, label, label, width)
            };
            if owner.clicked() {
                menu::toggle_below(ui, &owner);
            }
            menus::show(d, ui, &owner, entries);
            let is_listening = menu::is_open(ui, &owner) || d.listens(ui);
            menus::keys(d, ui, entries, ui.is_enabled() && is_listening);
            Some(owner)
        }
        Kind::Chip { .. } => pressed_pill(d, ui, node),
        Kind::Toggle { label, is_on } => Some(toggle(d, ui, node, id, (label, *is_on))),
        Kind::Check { label, is_on } => {
            let mut now = state::shown(ui, id, is_on, d.answers);
            let response = toggles::checkbox(ui, &mut now, label);
            if response.changed() {
                state::changed(ui, id, (is_on, now), d.answers);
                d.act(node, On::Change, Value::Bool(now));
            }
            Some(response)
        }
        Kind::Field { .. } => Some(field::draw(d, ui, node, id)),
        Kind::Secret { name, placeholder, is_shown } => {
            Some(typed::secret(d, ui, node, (name, placeholder, *is_shown)))
        }
        Kind::Rate { value, min, max } => {
            typed::rate(d, ui, node, id, (*value, *min, *max));
            None
        }
        Kind::Hour(minute) => {
            typed::hour(d, ui, node, id, *minute);
            None
        }
        Kind::Flash { text, times } => {
            typed::flash(ui, id, (text, *times));
            None
        }
        Kind::Number { value, min, max, step, unit } => {
            number(d, ui, node, id, (*value, (*min, *max), *step, unit));
            None
        }
        Kind::Slider { value, min, max, step, unit } => {
            Some(slide(d, ui, node, id, (*value, (*min, *max), *step, unit)))
        }
        Kind::Select { choices, chosen } => Some(select(d, ui, node, id, (choices, *chosen))),
        Kind::Segments { choices, chosen } => {
            let theirs = place(*chosen);
            let mut now = state::shown(ui, id, &theirs, d.answers);
            if tabs::segmented(ui, Segments::Row, &labels(choices), &mut now) {
                choose(d, ui, node, id, (theirs, now));
            }
            None
        }
        Kind::Tabs { choices, chosen } => {
            tab_row(d, ui, node, id, (choices, *chosen as usize));
            None
        }
        _ => None,
    };
    if let Some(response) = response {
        // An icon's hint is its name and its tooltip already.
        let is_said = match &node.kind {
            Kind::Button { label, .. } | Kind::Menu { label, .. } => label.is_empty(),
            _ => false,
        };
        attend(d, ui, node, response, is_said);
    }
}

fn pressed(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node) -> Option<Response> {
    let button = button(node, stands_on_a_ground(d))?;
    let is_wide = node.look.width.is_some() || node.look.grow > 0.0;
    let least = if is_wide { ui.available_width() } else { button_width(ui, node, &button) };
    let button = button.min_width(least);
    let response = button.show(ui);
    if response.clicked() {
        clicked(d, node, &response);
    }
    Some(response)
}

fn pressed_pill(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node) -> Option<Response> {
    match pill(node)? {
        Pill::Tag(words) => {
            let chip = chips::tag_chip(ui, words, TagGround::Panel);
            if chip.remove.clicked() {
                d.act(node, On::Remove, Value::Text(words.to_owned()));
            }
            Some(chip.chip)
        }
        Pill::Suggestion(words) => {
            let response = chips::suggestion_chip(ui, words);
            if response.clicked() {
                clicked(d, node, &response);
            }
            Some(response)
        }
    }
}

fn toggle(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (label, is_on): (&str, bool),
) -> Response {
    let mut now = state::shown(ui, id, &is_on, d.answers);
    let name = if label.is_empty() { name(d, node) } else { label };
    let mut response = if ui.is_enabled() {
        toggles::switch(ui, &mut now, name)
    } else {
        toggles::switch_disabled(ui, now, name)
    };
    if !label.is_empty() {
        let ink = d.palette.text_primary;
        ui.add_space(tokens::GAP_10 - ui.spacing().item_spacing.x);
        let galley = text::line(ui, label, TypeRole::Label.font(), ink, ui.available_width());
        let (rect, words) = ui.allocate_exact_size(galley.size(), Sense::CLICK);
        ui.painter().galley(rect.min, galley, ink);
        if words.clicked() {
            now = !now;
            response.mark_changed();
        }
    }
    if response.changed() {
        state::changed(ui, id, (&is_on, now), d.answers);
        d.act(node, On::Change, Value::Bool(now));
    }
    response
}

/// How many decimals a value with this step shows.
fn decimals(step: f64) -> u8 {
    let mut scaled = step.abs();
    for decimals in 0..3 {
        if (scaled - scaled.round()).abs() < 1e-6 {
            return decimals;
        }
        scaled *= 10.0;
    }
    3
}

fn with_unit(value: f64, step: f64, unit: &str) -> String {
    let value = bsp_i18n::decimal(value, usize::from(decimals(step)));
    if unit.is_empty() { value } else { format!("{value}\u{a0}{unit}") }
}

/// The room a unit takes beside a number.
fn unit_room(ui: &Ui, unit: &str) -> f32 {
    if unit.is_empty() {
        return 0.0;
    }
    tokens::SPACE_S + elide::width(ui, unit, TypeRole::Body.font())
}

/// A number of the add-on: its value, its ends, its step and its unit.
type Range<'n> = (f64, (f64, f64), f64, &'n str);

/// A number with its two signs, its unit after it.
fn number(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (theirs, range, step, unit): Range<'_>,
) {
    let value = state::shown(ui, id, &theirs, d.answers);
    let name = name(d, node);
    let step = if step > 0.0 { step } else { 1.0 };
    let [less, more] = typed::signs(d, node);
    let spec = Number { value, range, step, decimals: decimals(step), name, signs: (&less, &more) };
    ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
    // In a settings row the last one stands first.
    let is_from_right = ui.layout().prefer_right_to_left();
    let say = |ui: &mut Ui| {
        if !unit.is_empty() {
            elide::label(ui, unit, TypeRole::Body, d.palette.text_secondary);
        }
    };
    if is_from_right {
        say(ui);
    }
    let room = if is_from_right { 0.0 } else { unit_room(ui, unit) };
    let width = match node.look.width {
        Some(_) => ui.available_width() - room,
        None => tokens::ROW_STEPPER_WIDTH,
    };
    let picked = ui_widgets::controls::number::number(ui, &spec, width);
    if !is_from_right {
        say(ui);
    }
    if let Some(picked) = picked {
        state::changed(ui, id, (&theirs, picked), d.answers);
        d.act(node, On::Change, Value::Number(picked));
    }
}

fn slide(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (theirs, (min, max), step, unit): Range<'_>,
) -> Response {
    let value = state::shown(ui, id, &theirs, d.answers);
    let mut now = ui_theme::narrow(value);
    let step = if step > 0.0 { step } else { 1.0 };
    let range = (ui_theme::narrow(min)..=ui_theme::narrow(max), ui_theme::narrow(step));
    let format = |value: f32| with_unit(f64::from(value), step, unit);
    let response = slider::slider(ui, &mut now, range, name(d, node), format);
    if response.changed() {
        // A slider moves in its steps, whatever point of the track the pointer is on.
        let moved = (min + ((f64::from(now) - min) / step).round() * step).clamp(min, max);
        if (moved - value).abs() > f64::EPSILON {
            state::changed(ui, id, (&theirs, moved), d.answers);
            d.act(node, On::Change, Value::Number(moved));
        }
    }
    response
}

fn select(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (choices, chosen): (&[Choice], Option<u32>),
) -> Response {
    let theirs = place(chosen);
    let now = state::shown(ui, id, &theirs, d.answers);
    let shown = choices.get(now).map_or("", |choice| choice.label.as_str());
    let name = name(d, node);
    // In the settings every list is as wide as the app's own there.
    let wide = || if d.setting.is_some() { tokens::PANEL_DROPDOWN_WIDTH } else { size(ui, node).x };
    let width = node.look.width.unwrap_or_else(wide).min(ui.available_width());
    let owner = dropdown::panel_dropdown(ui, shown, name, width);
    let picked = if choices.len() < LONG {
        if owner.clicked() {
            menu::toggle_below(ui, &owner);
        }
        let entries: Vec<menu::Entry<'_>> = choices
            .iter()
            .enumerate()
            .map(|(at, choice)| {
                let entry = menu::Entry::check(&choice.label, at == now);
                if choice.hint.is_empty() {
                    entry
                } else {
                    entry.state(menu::State::Word(&choice.hint))
                }
            })
            .collect();
        menu::context_menu(ui, &owner, &entries)
    } else {
        choices::choose(ui, &owner, choices, now)
    };
    if let Some(picked) = picked.filter(|picked| *picked != now) {
        choose(d, ui, node, id, (theirs, picked));
    }
    owner
}

/// The tabs, which scroll sideways where they do not fit.
fn tab_row(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (choices, theirs): (&[Choice], usize),
) {
    let mut now = state::shown(ui, id, &theirs, d.answers);
    let labels = labels(choices);
    let line = id.with("line");
    let changed = if tabs::tabs_width(ui, &labels) > ui.available_width() {
        let area = egui::ScrollArea::horizontal().id_salt("tabs").auto_shrink([false, true]);
        area.show(ui, |ui| tabs::tabs(ui, line, &labels, &mut now)).inner
    } else {
        tabs::tabs(ui, line, &labels, &mut now)
    };
    if changed {
        choose(d, ui, node, id, (theirs, now));
    }
}

/// The user chose the place `now`.
fn choose(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, (theirs, now): (usize, usize)) {
    state::changed(ui, id, (&theirs, now), d.answers);
    d.act(node, On::Change, Value::Index(u32::try_from(now).unwrap_or(u32::MAX)));
}

/// What a click on any node does, which is drawn at `response`.
pub(crate) fn clicked(d: &mut Drawer<'_, '_>, node: &Node, response: &Response) {
    if !node.look.keeps.is_empty() {
        typed::keep(d, &response.ctx, &node.look.keeps);
    }
    if let Some(shows) = &node.look.shows {
        d.painter.parts.show_on_wall(&d.added.addon, shows);
    }
    if d.act(node, On::Click, Value::None) {
        d.painter.places.picked_at(response.rect, Some(response.id));
    }
}

/// Whether a click on a node does something.
pub(crate) fn takes_click(node: &Node) -> bool {
    node.action(On::Click).is_some() || node.look.shows.is_some()
}

/// What every node can have beside what it is: a tooltip, a menu with its keys, something to carry
/// away and something to drop on it. `is_said`: the node says its hint itself.
pub(crate) fn attend<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    response: Response,
    is_said: bool,
) {
    let look = &node.look;
    if !look.menu.is_empty() {
        menus::show(d, ui, &response, &look.menu);
        menus::keys(d, ui, &look.menu, response.has_focus());
    }
    if let Some(item) = &look.drags {
        drag::carry(d, &response, item);
    }
    if look.takes.is_some() {
        drag::offer(d, ui, node, response.rect);
    }
    if let Some(because) = &look.disabled_because {
        if !because.is_empty() {
            response.on_disabled_hover_text(because);
        }
    } else if !is_said && !look.hint.is_empty() {
        response.on_hover_text(&look.hint);
    }
}

/// What lies under a node that is no control: a card's surface, and the plate of what can be
/// clicked. Its response when the user can click it.
pub(crate) fn surface<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    rect: Rect,
) -> Option<Response> {
    let is_clickable = takes_click(node) || node.action(On::Open).is_some();
    let is_selected = node.look.is_selected || d.is_on_wall(node);
    let response = touched(node, is_clickable).map(|sense| {
        let response = ui.interact(rect, id.with("surface"), sense);
        if is_clickable {
            let hint = &node.look.hint;
            let name = if hint.is_empty() { node.words().join(", ") } else { hint.clone() };
            response.widget_info(|| {
                WidgetInfo::selected(Role::Button, response.enabled(), is_selected, &name)
            });
        }
        if response.double_clicked() && node.action(On::Open).is_some() {
            d.act(node, On::Open, Value::None);
        } else if response.clicked() && takes_click(node) {
            clicked(d, node, &response);
        }
        response
    });
    let palette = &d.palette;
    let is_surface = matches!(node.kind, Kind::Card) && !look::is_settings_card(node);
    let is_chip = matches!(node.kind, Kind::Chip { .. });
    let radius = if is_surface { tokens::RADIUS_MEDIUM } else { tokens::RADIUS_CONTROL };
    let ground = match (is_surface, is_selected && !is_chip) {
        (true, _) => palette.panel,
        (false, true) => palette.raise,
        (false, false) => Color32::TRANSPARENT,
    };
    let lit = response.as_ref().filter(|_| is_clickable && !is_chip);
    let fill = lit.map_or(ground, |response| row::state_fill(ui, response, ground));
    let edge = match (is_surface, is_selected) {
        (true, true) => Stroke::new(tokens::RING_WIDTH, palette.inverse),
        (true, false) => Stroke::new(1.0, palette.line),
        (false, _) => Stroke::NONE,
    };
    if fill != Color32::TRANSPARENT || edge != Stroke::NONE {
        ui.painter().rect(rect, radius, fill, edge, StrokeKind::Inside);
    }
    if let Some(response) = &response {
        attend(d, ui, node, response.clone(), false);
    }
    response.filter(|_| is_clickable)
}

/// What the pointer can do with a node that is no control, `None` for nothing.
fn touched(node: &Node, is_clickable: bool) -> Option<Sense> {
    let look = &node.look;
    let has_words = !look.hint.is_empty() || look.disabled_because.is_some();
    let sense = if is_clickable || !look.menu.is_empty() {
        Sense::click()
    } else if look.drags.is_some() || look.takes.is_some() || has_words {
        Sense::hover()
    } else {
        return None;
    };
    Some(if look.drags.is_some() { sense | Sense::drag() } else { sense })
}
