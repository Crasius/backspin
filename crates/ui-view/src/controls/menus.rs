//! An add-on's menus as the app's own: the same popup, the same keys.
//!
//! What stands in one is what the view showed as it opened, and a pick is for that
//! ([`crate::menu`]). The keys of its entries are always for what the view shows now.

use backspin_contract::view::{Kind, MenuEntry, Node, On, Value};
use bsp_view::Stage as _;
use egui::{Context, Event, Key, KeyboardShortcut, Modifiers, Response, Ui};
use ui_widgets::controls::menu;

use crate::menu::{Choice, Line, Rests, Whose, held, lines, show as shown};
use crate::painter::{Drawer, Hand};

/// Draws the menu of `owner` while it is open and runs what the user picks.
pub(crate) fn show(hand: &mut Hand<'_, '_>, ui: &Ui, owner: &Response, entries: &[MenuEntry]) {
    // Most frames have no menu open, and a menu's entries are only made for one that has.
    if !(owner.secondary_clicked() || owner.has_focus() || menu::is_open(ui, owner)) {
        return;
    }
    let places = hand.painter.places;
    let Some(stands) = held(ui, owner, || [opened(hand, entries)]) else { return };
    if let Some(choice) = shown(ui, owner, &*stands.what) {
        places.choose(&choice);
        places.picked_at(owner.rect, Some(owner.id));
    }
}

/// `entries` as they stand in the view now. While that is not about what the user sees, or from
/// before the add-on answered, nothing in them can be picked.
fn opened(hand: &Hand<'_, '_>, entries: &[MenuEntry]) -> Vec<Line<Choice>> {
    let Hand { added, about, painter, .. } = hand;
    let answer = painter.places.answer_in(added, about).filter(|_| hand.is_heard());
    let whose = || Whose {
        addon: added.addon.clone(),
        contribution: added.contribution.id.clone(),
        about: (*about).clone(),
    };
    let choice = |action| Choice { whose: whose(), entry: answer.map(|answer| (answer, action)) };
    let mut all = lines(entries, &choice);
    if answer.is_none() {
        for line in all.iter_mut().filter(|line| !line.is_separator()) {
            line.rests = Rests::Silent;
        }
    }
    all
}

/// Runs the entry whose key is pressed, while `is_listening`.
pub(crate) fn keys(hand: &mut Hand<'_, '_>, ui: &Ui, entries: &[MenuEntry], is_listening: bool) {
    if !is_listening {
        return;
    }
    for entry in entries {
        keys(hand, ui, &entry.entries, true);
        let is_free = !entry.key.is_empty() && entry.disabled_because.is_none();
        if let Some(action) = entry.action.filter(|_| is_free)
            && let Some(key) = shortcut(&entry.key)
            && is_pressed(ui.ctx(), key)
        {
            hand.send(action, Value::None, false);
        }
    }
}

/// The keys of `node` and what is in it that work on the whole page ([`crate::Painter::keys`]).
pub(crate) fn page_keys<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node) {
    if let Kind::Opener { key, .. } = &node.kind
        && !key.is_empty()
        && is_typed(ui.ctx(), key)
    {
        d.act(node, On::Click, Value::None);
    }
    if d.is_on_wall(node) {
        for entry in &node.look.menu {
            let is_held = |key: &KeyboardShortcut| key.modifiers.command;
            let key = shortcut(&entry.key).filter(is_held);
            if let Some(action) = entry.action.filter(|_| entry.disabled_because.is_none())
                && key.is_some_and(|key| is_pressed(ui.ctx(), key))
            {
                d.stage.send(action, Value::None, false);
            }
        }
    }
    for child in &node.children {
        page_keys(d, ui, child);
    }
}

/// Takes the press of `key`, or the character it is where no key has its name: `#` lies elsewhere
/// on every keyboard.
fn is_typed(ctx: &Context, key: &str) -> bool {
    if let Some(key) = shortcut(key) {
        return is_pressed(ctx, key);
    }
    ctx.input_mut(|input| {
        let count = input.events.len();
        input.events.retain(|event| !matches!(event, Event::Text(text) if text == key));
        input.events.len() < count
    })
}

/// Takes the press of `key`; one without Ctrl or Alt rests while the user types.
pub(crate) fn is_pressed(ctx: &Context, key: KeyboardShortcut) -> bool {
    let is_plain = !key.modifiers.command && !key.modifiers.alt;
    if is_plain && ui_theme::keys::is_typing(ctx) {
        return false;
    }
    ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key))
}

/// When an add-on's key is asked. Backspin's own Ctrl+A also takes Ctrl+Shift+A (egui's rule), so
/// the longer key of an add-on goes before it, and one Backspin has itself stays Backspin's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyTurn {
    /// Before Backspin's own keys: it has two of Ctrl, Shift and Alt or more.
    First,
    /// After them.
    Last,
}

impl KeyTurn {
    pub fn of(key: KeyboardShortcut) -> Self {
        let Modifiers { alt, shift, command, .. } = key.modifiers;
        let held = [alt, shift, command].into_iter().filter(|is_held| *is_held).count();
        if held > 1 { Self::First } else { Self::Last }
    }
}

/// A key as an add-on writes it: `F2`, `Del`, `Ctrl+Shift+N`.
pub fn shortcut(words: &str) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    let mut parts = words.split('+').map(str::trim).rev();
    let last = parts.next()?;
    let key = match last.to_ascii_lowercase().as_str() {
        "del" => Key::Delete,
        "esc" => Key::Escape,
        "return" => Key::Enter,
        "ins" => Key::Insert,
        _ => Key::from_name(last).or_else(|| Key::from_name(&last.to_uppercase()))?,
    };
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "strg" => modifiers = modifiers.plus(Modifiers::COMMAND),
            "shift" => modifiers = modifiers.plus(Modifiers::SHIFT),
            "alt" => modifiers = modifiers.plus(Modifiers::ALT),
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(modifiers, key))
}

#[cfg(test)]
mod tests {
    use egui::{Key, Modifiers};

    use super::shortcut;

    #[test]
    fn keys_read_as_an_add_on_writes_them() {
        let read = |words: &str| shortcut(words).map(|key| (key.modifiers, key.logical_key));
        assert_eq!(read("F2"), Some((Modifiers::NONE, Key::F2)));
        assert_eq!(read("Del"), Some((Modifiers::NONE, Key::Delete)));
        let both = Modifiers::COMMAND.plus(Modifiers::SHIFT);
        assert_eq!(read("Ctrl+Shift+N"), Some((both, Key::N)));
        assert_eq!(read("ctrl + d"), Some((Modifiers::COMMAND, Key::D)));
        assert_eq!(read("Hyper+D"), None);
    }
}
