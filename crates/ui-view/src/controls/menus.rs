//! An add-on's menus as the app's own: the same popup, the same keys.
//!
//! The app's menu opens one menu beside an entry; what an add-on nests deeper stands in that one,
//! after a line. An entry with an action and entries is picked itself or as one of them
//! ([`Entry::variants`]).

use backspin_contract::view::{MenuEntry, Value};
use egui::{Context, Key, KeyboardShortcut, Modifiers, Response, Ui};
use ui_widgets::controls::menu::{self, Entry, Menu, Pick};

use crate::look;
use crate::painter::Drawer;

/// Draws the menu of `owner` while it is open and runs what the user picks.
pub(crate) fn show(d: &Drawer<'_, '_>, ui: &Ui, owner: &Response, entries: &[MenuEntry]) {
    if let Some(action) = pick(ui, owner, entries) {
        d.run(action, Value::None);
        d.painter.places.picked_at(owner.rect, Some(owner.id));
    }
}

/// Draws the menu of `owner` while it is open; the action of what the user picked.
pub(crate) fn pick(ui: &Ui, owner: &Response, entries: &[MenuEntry]) -> Option<u32> {
    // Most frames have no menu open, and a menu's entries are only made for one that has.
    let is_asked = owner.secondary_clicked() || owner.has_focus() || menu::is_open(ui, owner);
    if !is_asked {
        return None;
    }
    let below: Vec<Vec<&MenuEntry>> = entries.iter().map(|entry| flat(&entry.entries)).collect();
    let made: Vec<Vec<Entry<'_>>> =
        entries.iter().zip(&below).map(|(entry, below)| beside(entry, below)).collect();
    let menus: Vec<Menu<'_>> = entries
        .iter()
        .zip(&made)
        .map(|(entry, made)| {
            let note = Some(entry.note.as_str()).filter(|note| !note.is_empty());
            Menu { note, ..Menu::new(made) }
        })
        .collect();
    let all: Vec<Entry<'_>> = entries
        .iter()
        .zip(&menus)
        .map(|(entry, menu)| match entry.action {
            _ if menu.entries.is_empty() => item(entry, false),
            Some(_) => item(entry, false).variants(menu),
            None => item(entry, false).submenu(menu),
        })
        .collect();
    let Pick { entry, sub } = menu::show(ui, owner, &Menu::new(&all))?;
    match sub {
        Some(sub) => below.get(entry)?.get(sub)?.action,
        None => entries.get(entry)?.action,
    }
}

/// What stands beside `entry`: the ways it runs all have room for the check mark.
fn beside<'a>(entry: &MenuEntry, below: &[&'a MenuEntry]) -> Vec<Entry<'a>> {
    let is_way = entry.action.is_some();
    below.iter().map(|entry| item(entry, is_way)).collect()
}

/// The entries of a menu with those below them behind it.
fn flat(entries: &[MenuEntry]) -> Vec<&MenuEntry> {
    let mut all = Vec::new();
    for entry in entries {
        if entry.entries.is_empty() {
            all.push(entry);
        } else {
            all.extend(flat(&entry.entries));
        }
    }
    all
}

fn item(entry: &MenuEntry, is_way: bool) -> Entry<'_> {
    if entry.label.is_empty() {
        return Entry::Separator;
    }
    let mut item = if entry.is_checked || is_way {
        Entry::check(&entry.label, entry.is_checked)
    } else {
        let item = Entry::item(&entry.label);
        entry.icon.as_ref().map_or(item, |icon| item.with_icon(look::icon(icon)))
    };
    if !entry.detail.is_empty() {
        item = item.columns("", &entry.detail);
    }
    if !entry.key.is_empty() {
        item = item.shortcut(&entry.key);
    }
    if entry.is_danger {
        item = item.danger();
    }
    match &entry.disabled_because {
        Some(because) => item.disabled_because(because),
        None => item,
    }
}

/// Runs the entry whose key is pressed, while `is_listening`.
pub(crate) fn keys(d: &Drawer<'_, '_>, ui: &Ui, entries: &[MenuEntry], is_listening: bool) {
    if !is_listening {
        return;
    }
    for entry in entries {
        keys(d, ui, &entry.entries, true);
        let is_free = !entry.key.is_empty() && entry.disabled_because.is_none();
        if let Some(action) = entry.action.filter(|_| is_free)
            && let Some(key) = shortcut(&entry.key)
            && is_pressed(ui.ctx(), key)
        {
            d.run(action, Value::None);
        }
    }
}

/// Takes the press of `key`; one without Ctrl or Alt rests while the user types.
pub(crate) fn is_pressed(ctx: &Context, key: KeyboardShortcut) -> bool {
    let is_plain = !key.modifiers.command && !key.modifiers.alt;
    if is_plain && ui_theme::keys::is_typing(ctx) {
        return false;
    }
    ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key))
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
