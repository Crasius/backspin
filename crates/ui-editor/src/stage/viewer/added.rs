//! The parts add-ons have in the clip's details (`Place::PlayerDetails`), such as its tags: below
//! each other between the layers' section and the moments, a line between two of them.
//!
//! - **One alone.** A part in which the user opened a list to find something
//!   (`Look::is_alone`) has the whole room between the facts and the foot until it says otherwise;
//!   its list scrolls in it. The details come back where they were scrolled to.
//! - **Its tools** stand in the panel's head before the star, while there is room ([`tools`]).
//! - **Its keys** ([`take_keys`]) work in the whole Viewer while nobody types, as far as the user sees
//!   what has them: not while another page of the panel or a layer's settings stand there. In full
//!   screen, where there is no panel, they are those the details have, and one that opens a list
//!   leaves it. Those with words of their own stand in the keys' sheet ([`listed`]).
//! - **No jump.** While the answer about the next clip is on its way a part keeps the height it had.

use std::collections::HashMap;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::{Button as MouseButton, Gesture, Kind, Node, On, Value};
use egui::{Event, Modifiers, Rect, Sense, Ui, Vec2, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, viewer};
use ui_view::{Added, Painter, Places};
use ui_widgets::controls::buttons::Button;
use ui_widgets::keeps;

use super::super::adds::{self, Here, Name, Stands};
use super::super::parts::{self, SIDE_PAD};
use super::super::{Editor, Mode, Stage, act};
use crate::logic::keys::Focus;

/// What the stage remembers of the parts.
#[derive(Default)]
pub(in crate::stage) struct Parts {
    /// The height each had last.
    heights: HashMap<Name, f32>,
    /// The scope they were drawn in last, on which the lines hang that the user opened.
    scope: Option<egui::Id>,
    /// What closes the list of the part that stands alone now, and whether Escape asked for it.
    leaves: Option<(Rc<Added>, u32)>,
    is_left: bool,
    /// A key opened a list this frame.
    has_opened: bool,
}

impl Parts {
    /// Notes what `here` shows of them.
    pub fn follow(&mut self, here: &Here) {
        self.is_left = false;
        self.leaves = here.details.iter().find_map(|part| {
            let node = node_of(part).filter(|node| node.look.is_alone)?;
            Some((Rc::clone(&part.added), leave_of(node)?))
        });
    }

    /// Escape closes the list of the part that stands alone; whether there is one.
    pub fn escape(&mut self) -> bool {
        self.is_left = self.leaves.is_some();
        self.is_left
    }
}

/// After the frame: tells the add-on that the user left its list, and shows the details where a key
/// opened one.
pub(in crate::stage) fn settle(editor: &mut Editor, places: &Places) {
    let own = &mut editor.adds.details;
    let is_left = std::mem::take(&mut own.is_left);
    if let (true, Some((added, action)), Some(session)) = (is_left, &own.leaves, &editor.session) {
        places.act(added, &adds::about(session.entry.id), *action, Value::None);
    }
    if std::mem::take(&mut own.has_opened) {
        editor.full.stop();
        editor.fullscreen.set(false);
        editor.adds.panel = None;
    }
}

/// What ends the finding in `node`.
fn leave_of(node: &Node) -> Option<u32> {
    node.action(On::Leave).or_else(|| node.children.iter().find_map(leave_of))
}

fn node_of(part: &Stands) -> Option<&Node> {
    match part.content.as_deref()? {
        Content::View(node) => Some(node),
        _ => None,
    }
}

/// The parts with what they show.
fn shown(here: &Here) -> impl Iterator<Item = (&Added, &Node)> {
    here.details.iter().filter_map(|part| Some((&*part.added, node_of(part)?)))
}

/// Whether a part stands alone now.
pub(in crate::stage) fn is_alone(here: &Here) -> bool {
    shown(here).any(|(_, node)| node.look.is_alone)
}

/// Draws the part that stands alone in `rect`; whether there is one.
pub(super) fn alone(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) -> bool {
    let part = shown(stage.here).find(|(_, node)| node.look.is_alone);
    let (Some((added, node)), Some(painter)) = (part, &mut stage.painter) else { return false };
    let about = adds::about(stage.session.entry.id);
    let room = rect.shrink2(vec2(SIDE_PAD, 0.0));
    ui_widgets::within(ui, room.with_min_y(rect.top() + tokens::SPACE_M), |ui| {
        stage.details.scope = Some(ui.scope_id());
        painter.node(ui, added, &about, node);
    });
    true
}

/// Draws the parts below each other.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>) {
    let about = adds::about(stage.session.entry.id);
    let Some(painter) = &mut stage.painter else { return };
    let width = ui.available_width();
    for (index, part) in stage.here.details.iter().enumerate() {
        if index > 0 {
            parts::divider(ui, tokens::SPACE_L + tokens::SPACE_XS, SIDE_PAD);
            ui.add_space(tokens::SPACE_M);
        }
        let name = adds::name_of(&part.added);
        if let Some(node) = node_of(part) {
            let own = (&*part.added, &about, node);
            let (height, scope) = under(ui, painter, own, (width, vec2(SIDE_PAD, 0.0)));
            stage.details.heights.insert(name, height);
            stage.details.scope = Some(scope);
        } else {
            let height = stage.details.heights.get(&name).copied().unwrap_or_default();
            ui.allocate_exact_size(vec2(width, height), Sense::hover());
        }
    }
}

/// Draws a view under what stands in `ui`, `width` wide with `pad` around it and as high as it
/// likes; that height, and the scope it was drawn in.
pub(super) fn under(
    ui: &mut Ui,
    painter: &mut Painter<'_>,
    (added, about, node): (&Added, &About, &Node),
    (width, pad): (f32, Vec2),
) -> (f32, egui::Id) {
    let room = Rect::from_min_size(ui.cursor().min, vec2(width, ui.available_height()));
    // Where it is drawn: only that scope knows the lines the user opened.
    let (height, scope) = ui_widgets::within(ui, room, |ui| {
        let own = (added, about);
        (painter.height(ui, own, node, width - 2.0 * pad.x), ui.scope_id())
    });
    let (whole, _) = ui.allocate_exact_size(vec2(width, height + 2.0 * pad.y), Sense::hover());
    ui_widgets::within(ui, whole.shrink2(pad), |ui| painter.node(ui, added, about, node));
    (height, scope)
}

/// A tool of a part, which has a button in the head.
pub(super) struct Tool<'h> {
    added: &'h Added,
    /// What the part shows, and what of it the tool is.
    root: &'h Node,
    node: &'h Node,
}

/// The icon buttons the parts have for the head, in their order.
pub(super) fn tools(here: &Here) -> Vec<(Tool<'_>, Button<'_>)> {
    let each = shown(here).flat_map(|(added, root)| {
        root.tools.iter().filter_map(move |node| {
            let Kind::Button { label, icon: Some(icon), .. } = &node.kind else { return None };
            let words = if label.is_empty() { &node.look.hint } else { label };
            let button = Button::icon(icons::Icon::named(&icon.0)?, words).head();
            Some((Tool { added, root, node }, button))
        })
    });
    each.collect()
}

/// Does what a click on `tool` does.
pub(super) fn click(ui: &Ui, stage: &mut Stage<'_>, tool: &Tool<'_>) {
    let at = (ui, stage.details.scope.unwrap_or(ui.scope_id()));
    let about = adds::about(stage.session.entry.id);
    if let Some(painter) = &mut stage.painter {
        painter.click(at, (tool.added, &about), (tool.root, tool.node));
    }
}

/// Whether a click on `node` does something.
fn takes_click(node: &Node) -> bool {
    let is_click = |own: &Gesture| *own == Gesture::Click(MouseButton::Left);
    node.action(On::Click).is_some() || node.look.hands.iter().any(|hand| is_click(&hand.what))
}

/// The key of a node, as the add-on writes it.
fn key_of(node: &Node) -> &str {
    match &node.kind {
        Kind::Opener { key, .. } => key,
        _ => &node.look.key,
    }
}

/// How wide the parts are in full screen, where nobody sees them: as in the panel.
const UNSEEN: f32 = viewer::PANEL - 2.0 * SIDE_PAD;

/// The parts' keys for the sheet of all keys: what each does, and the key.
pub(in crate::stage) fn listed(ui: &Ui, stage: &mut Stage<'_>) -> Vec<(String, String)> {
    let Some(painter) = &mut stage.painter else { return Vec::new() };
    let mut found = Vec::new();
    let at = (ui, stage.details.scope.unwrap_or(ui.scope_id()));
    let is_said = |own: &&Node| !key_of(own).is_empty() && !own.look.key_does.is_empty();
    for (added, root) in shown(stage.here) {
        painter.each_seen(at, (added, &stage.here.about), (root, UNSEEN), &mut |_, _, node| {
            for own in std::iter::once(node).chain(&node.tools).filter(is_said) {
                found.push((own.look.key_does.clone(), key_of(own).to_owned()));
            }
        });
    }
    found
}

/// Whether `event` is the press of `key`. A sign that needs Shift on some keyboards comes as text.
fn is_press(event: &Event, key: &str) -> bool {
    match event {
        Event::Text(text) => text == key && !key.chars().any(char::is_alphanumeric),
        Event::Key { key: pressed, pressed: true, repeat: false, modifiers, .. } => {
            // Ctrl is the command key here, however the press says it.
            let held = Modifiers { command: modifiers.command || modifiers.ctrl, ..*modifiers };
            ui_view::shortcut(key)
                .is_some_and(|own| own.logical_key == *pressed && held.matches_exact(own.modifiers))
        }
        _ => false,
    }
}

/// Takes the presses that are the parts' (module doc, Its keys), where the Viewer has the `details`
/// so wide.
pub(in crate::stage) fn take_keys(
    editor: &mut Editor,
    ui: &Ui,
    (here, details): (&Here, Option<f32>),
    painter: &mut Painter<'_>,
) {
    let ctx = ui.ctx();
    let is_typing = act::focus(editor, ctx).is_none_or(|own| own == Focus::Text);
    let width = if editor.fullscreen.is_on {
        Some(UNSEEN)
    } else {
        details.filter(|_| !is_covered(editor, here))
    };
    let Some(width) = width.filter(|_| editor.mode == Mode::Viewer && !is_typing) else { return };
    let (mut opens, kept) = (false, keeps::kept(ctx));
    let mut is_pressed = |node: &Node| {
        let key = key_of(node);
        if key.is_empty() || !takes_click(node) || node.look.disabled_because.is_some() {
            return false;
        }
        let is_taken = ctx.input_mut(|input| {
            let before = input.events.len();
            input.events.retain(|event| kept.takes(event) || !is_press(event, key));
            input.events.len() < before
        });
        opens |= is_taken && matches!(node.kind, Kind::Opener { .. });
        is_taken
    };
    let at = (ui, editor.adds.details.scope.unwrap_or(ui.scope_id()));
    for (added, root) in shown(here) {
        painter.press(at, (added, &here.about), (root, width), &mut is_pressed);
    }
    editor.adds.details.has_opened = opens;
}

/// Whether something else stands where the parts do: the settings of a layer, or the panel of an
/// add-on.
fn is_covered(editor: &Editor, here: &Here) -> bool {
    let overlay = editor.session.as_ref().and_then(|own| own.overlay.as_ref());
    let layer = overlay.and_then(|own| editor.layers.get(own.edit.selected?));
    let is_picked = |own: &Stands| editor.adds.panel.as_ref() == Some(&adds::name_of(&own.added));
    layer.is_some() || here.panels.iter().any(is_picked)
}
