//! The parts add-ons have in the clip's details (`Place::PlayerDetails`), such as its tags: below
//! each other between the layers' section and the moments, a line between two of them.
//!
//! - **One alone.** A part in which the user opened a list to find something
//!   (`Look::is_alone`) has the whole room between the facts and the foot until it says otherwise;
//!   its list scrolls in it. The details come back where they were scrolled to.
//! - **Its tools** stand in the panel's head before the star, while there is room ([`tools`]).
//! - **Its keys** ([`take_keys`]) work in the whole Viewer while nobody types. One that opens a list
//!   leaves full screen, where there is no panel. Those with words of their own stand in the keys'
//!   sheet ([`listed`]).
//! - **No jump.** While the answer about the next clip is on its way a part keeps the height it had.

use std::collections::HashMap;
use std::rc::Rc;

use backspin_contract::place::Content;
use backspin_contract::view::{Kind, Node, On, Value};
use egui::{Context, Event, Modifiers, Rect, Sense, Ui, vec2};
use ui_theme::theme::{icons, tokens};
use ui_view::{Added, Places};
use ui_widgets::controls::buttons::Button;

use super::super::adds::{self, Here, Name, Stands};
use super::super::parts::{self, SIDE_PAD};
use super::super::{Editor, Mode, Stage, act};
use crate::logic::keys::Focus;

/// What the stage remembers of the parts.
#[derive(Default)]
pub(in crate::stage) struct Parts {
    /// The height each had last.
    heights: HashMap<Name, f32>,
    /// What closes the list of the part that stands alone now, and whether Escape asked for it.
    leaves: Option<(Rc<Added>, u32)>,
    is_left: bool,
    /// A key opened a list this frame.
    has_opened: bool,
    /// The details stood somewhere in the last frame of the Viewer; a player of an add-on can leave
    /// them out, and their keys with them.
    pub(super) has_room: bool,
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
        let wide = width - 2.0 * SIDE_PAD;
        let (height, node) = match node_of(part) {
            Some(node) => (painter.height(ui, (&part.added, &about), node, wide), Some(node)),
            None => (stage.details.heights.get(&name).copied().unwrap_or_default(), None),
        };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        if let Some(node) = node {
            stage.details.heights.insert(name, height);
            ui_widgets::within(ui, rect.shrink2(vec2(SIDE_PAD, 0.0)), |ui| {
                painter.node(ui, &part.added, &about, node);
            });
        }
    }
}

/// The icon buttons the parts have for the head, in their order.
pub(super) fn tools(here: &Here) -> Vec<(&Added, &Node, Button<'_>)> {
    let each = shown(here).flat_map(|(added, node)| node.tools.iter().map(move |own| (added, own)));
    each.filter_map(|(added, tool)| {
        let Kind::Button { label, icon: Some(icon), .. } = &tool.kind else { return None };
        let words = if label.is_empty() { &tool.look.hint } else { label };
        Some((added, tool, Button::icon(icons::Icon::named(&icon.0)?, words).head()))
    })
    .collect()
}

/// Does what a click on `node` of the part `added` does.
pub(super) fn click(stage: &Stage<'_>, added: &Added, node: &Node) {
    if let (Some(action), Some(painter)) = (node.action(On::Click), &stage.painter) {
        painter.places.act(added, &adds::about(stage.session.entry.id), action, Value::None);
    }
}

/// The key of a node, as the add-on writes it.
fn key_of(node: &Node) -> &str {
    match &node.kind {
        Kind::Opener { key, .. } => key,
        _ => &node.look.key,
    }
}

/// Every node of `node` that has a key.
fn with_key<'a>(node: &'a Node, found: &mut Vec<&'a Node>) {
    if !key_of(node).is_empty() {
        found.push(node);
    }
    for child in node.children.iter().chain(&node.tools) {
        with_key(child, found);
    }
}

/// The parts' keys for the sheet of all keys: what each does, and the key.
pub(in crate::stage) fn listed(here: &Here) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    for (_, node) in shown(here) {
        with_key(node, &mut found);
    }
    found.retain(|node| !node.look.key_does.is_empty());
    found.into_iter().map(|node| (node.look.key_does.as_str(), key_of(node))).collect()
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

/// Takes the presses that are the parts' (module doc, Its keys).
pub(in crate::stage) fn take_keys(
    editor: &mut Editor,
    ctx: &Context,
    here: &Here,
    places: &Places,
) {
    let is_there = editor.fullscreen.is_on || editor.adds.details.has_room;
    let is_typing = act::focus(editor, ctx).is_none_or(|own| own == Focus::Text);
    if editor.mode != Mode::Viewer || !is_there || is_typing {
        return;
    }
    let Some(session) = &editor.session else { return };
    let about = adds::about(session.entry.id);
    let mut opens = false;
    for (added, root) in shown(here) {
        let mut found = Vec::new();
        with_key(root, &mut found);
        for node in found {
            let Some(action) = node.action(On::Click) else { continue };
            let is_taken = ctx.input_mut(|input| {
                let before = input.events.len();
                input.events.retain(|event| !is_press(event, key_of(node)));
                input.events.len() < before
            });
            if is_taken {
                places.act(added, &about, action, Value::None);
                opens |= matches!(node.kind, Kind::Opener { .. });
            }
        }
    }
    editor.adds.details.has_opened = opens;
}
