//! Keys as the contract writes them: `Ctrl+Shift+D`, in English whatever the user's language. They
//! are read by [`shortcut`], as everywhere an add-on names one.

use bsp_model::settings::{Hotkey, HotkeyInput, Modifiers as Bits};
use egui::Key;
use ui_theme::keys::virtual_key;
use ui_view::shortcut;

/// `text` as the settings' key field holds a key.
pub fn hotkey(text: &str) -> Option<Hotkey> {
    let shortcut = shortcut(text)?;
    let held = shortcut.modifiers;
    let bits =
        [(held.command || held.ctrl, Bits::CTRL), (held.alt, Bits::ALT), (held.shift, Bits::SHIFT)];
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
        assert_eq!(hotkey("Ctrl+Del"), hotkey("Ctrl+Delete"));
        for text in ["", "Ctrl", "Ctrl+Whatever"] {
            assert_eq!(hotkey(text), None, "{text}");
        }
    }
}
