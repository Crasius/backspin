//! Keys as the contract writes them: `Ctrl+Shift+D`, in English whatever the user's language.

use bsp_model::settings::{Hotkey, HotkeyInput, Modifiers as Bits};
use egui::{Key, KeyboardShortcut, Modifiers};
use ui_theme::keys::virtual_key;

/// The keys of `text`; `None` for words that name none.
pub fn read(text: &str) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => modifiers = modifiers.plus(Modifiers::COMMAND),
            "shift" => modifiers = modifiers.plus(Modifiers::SHIFT),
            "alt" => modifiers = modifiers.plus(Modifiers::ALT),
            _ => key = Some(Key::from_name(part)?),
        }
    }
    Some(KeyboardShortcut::new(modifiers, key?))
}

/// `text` as the settings' key field holds a key.
pub fn hotkey(text: &str) -> Option<Hotkey> {
    let shortcut = read(text)?;
    let held = shortcut.modifiers;
    let bits = [
        (held.command || held.ctrl, Bits::CTRL),
        (held.alt, Bits::ALT),
        (held.shift, Bits::SHIFT),
    ];
    let bits = bits.into_iter().filter(|(is_held, _)| *is_held);
    let bits = bits.fold(Bits::NONE, |all, (_, bit)| all.union(bit));
    Some(Hotkey::key(bits, virtual_key(shortcut.logical_key)?))
}

/// `hotkey` as the contract writes it; `None` for a mouse button and a key without a name.
pub fn written(hotkey: Hotkey) -> Option<String> {
    let HotkeyInput::Key(code) = hotkey.input else { return None };
    let key = Key::ALL.iter().find(|key| virtual_key(**key) == Some(code))?;
    let mut text = String::new();
    for (bit, name) in [(Bits::CTRL, "Ctrl+"), (Bits::ALT, "Alt+"), (Bits::SHIFT, "Shift+")] {
        if hotkey.modifiers.contains(bit) {
            text.push_str(name);
        }
    }
    Some(text + key.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_as_it_was_written_and_words_are_no_key() {
        for text in ["Ctrl+D", "Ctrl+Shift+F5", "F9", "Alt+Enter"] {
            assert_eq!(hotkey(text).and_then(written).as_deref(), Some(text));
        }
        assert_eq!(hotkey("ctrl + d"), hotkey("Ctrl+D"));
        for text in ["", "Ctrl", "Ctrl+Whatever"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
