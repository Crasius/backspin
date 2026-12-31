//! Keys: single-key shortcuts that never swallow a modified one, the typing gate, shortcut labels
//! as Windows writes them ([`said`] in the language in use), and the Windows virtual-key code of an egui key for the hotkey field.
//!
//! [`consume_plain`] takes a key pressed with no modifier at all: egui's
//! `consume_key(Modifiers::NONE, ..)` also matches it with Alt or Shift held, so a bare letter
//! would swallow the Alt or Shift shortcut on the same key (UI-01). [`plain_key`] adds the typing
//! gate: while a text field has the keyboard, a letter is text. [`consume_shortcut`] is the same for
//! the key of an add-on: egui's takes Ctrl+Shift+A for Ctrl+A.

use std::borrow::Cow;

use bsp_i18n::t;
use egui::{Context, Event, InputState, Key, KeyboardShortcut, WidgetRect};

/// Consumes the presses of `key` made with no modifier held; with Alt, Shift, Ctrl or Win they
/// stay for the shortcut that has them. True when there was one.
pub fn consume_plain(input: &mut InputState, key: Key) -> bool {
    let before = input.events.len();
    input.events.retain(|event| {
        !matches!(
            event,
            Event::Key { key: pressed, modifiers, pressed: true, .. }
                if *pressed == key && modifiers.is_none()
        )
    });
    input.events.len() != before
}

/// Consumes the presses of `shortcut` made with exactly its modifiers; with Shift or Alt beside them
/// they stay for the shortcut that has those too. True when there was one.
pub fn consume_shortcut(input: &mut InputState, shortcut: KeyboardShortcut) -> bool {
    let before = input.events.len();
    input.events.retain(|event| {
        !matches!(
            event,
            Event::Key { key: pressed, modifiers: held, pressed: true, .. }
                if *pressed == shortcut.logical_key && held.matches_exact(shortcut.modifiers)
        )
    });
    input.events.len() != before
}

/// Whether a text field (or a custom editor that registered a text edit state) has the keyboard:
/// single-key shortcuts rest then. A focused button, card or slider is not typing: egui's
/// `egui_wants_keyboard_input` is true for any focused widget, which would mute every single-key
/// shortcut while the user tabs through the controls.
pub fn is_typing(ctx: &Context) -> bool {
    ctx.text_edit_focused()
}

/// What has the keyboard, where it was drawn last. Only to look at: `Context::read_response` of it, in a frame
/// with a press beside it, takes the keyboard from what was given it in that very frame, such as the search
/// field over a list in which the user ticked a line.
pub fn focused(ctx: &Context) -> Option<WidgetRect> {
    let id = ctx.memory(egui::Memory::focused)?;
    ctx.viewport(|own| {
        let drawn = own.this_pass.widgets.get(id).or_else(|| own.prev_pass.widgets.get(id));
        drawn.copied()
    })
}

/// A single-key shortcut (Space, J, K, L, I, O, Delete): `key` pressed with no modifier while no
/// text field has the keyboard. Consumes the press.
pub fn plain_key(ctx: &Context, key: Key) -> bool {
    !is_typing(ctx) && ctx.input_mut(|input| consume_plain(input, key))
}

/// A shortcut's label as Windows writes it: `shortcut!(ctrl "K")` is "Ctrl+K". A literal, so it
/// fits `concat!` and constants; what draws it says it with [`said`].
#[macro_export]
macro_rules! shortcut {
    (ctrl shift $key:literal) => {
        concat!("Ctrl+Shift+", $key)
    };
    (ctrl $key:literal) => {
        concat!("Ctrl+", $key)
    };
    (alt $key:literal) => {
        concat!("Alt+", $key)
    };
    (shift $key:literal) => {
        concat!("Shift+", $key)
    };
    ($key:literal) => {
        $key
    };
}

/// The keys of a shortcut ("Ctrl+C", "Left Right", "Shift + F10") as the user's keyboard names
/// them: the code names keys in English, and a German keyboard has "Strg". A letter, a function
/// key or a word that names no key stays as it is.
pub fn said(keys: &str) -> Cow<'_, str> {
    const BETWEEN: [char; 2] = [' ', '+'];
    if keys.split(BETWEEN).all(|key| name(key) == key) {
        return Cow::Borrowed(keys);
    }
    let parts = keys.split_inclusive(BETWEEN).flat_map(|part| {
        let key = part.trim_end_matches(BETWEEN);
        [name(key), &part[key.len()..]]
    });
    Cow::Owned(parts.collect())
}

fn name(key: &str) -> &str {
    match key {
        "Ctrl" => t!("key.ctrl"),
        "Shift" => t!("key.shift"),
        "Space" => t!("key.space"),
        "Del" => t!("key.del"),
        "Delete" => t!("key.delete"),
        "Left" => t!("key.left"),
        "Right" => t!("key.right"),
        "Up" => t!("key.up"),
        "Down" => t!("key.down"),
        "Home" => t!("key.home"),
        "End" => t!("key.end"),
        _ => key,
    }
}

/// The Windows virtual-key code of `key`, for the hotkey field; `None` for keys a global hotkey
/// cannot name (the clipboard keys, punctuation egui reports only as text).
pub fn virtual_key(key: Key) -> Option<u16> {
    use Key::{
        A, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, B, Backslash, Backspace, Backtick, C,
        CloseBracket, Comma, D, Delete, E, End, Enter, Equals, Escape, F, F1, F2, F3, F4, F5, F6,
        F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24, G,
        H, Home, I, Insert, J, K, L, M, Minus, N, Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7,
        Num8, Num9, O, OpenBracket, P, PageDown, PageUp, Period, Plus, Q, Quote, R, S, Semicolon,
        Slash, Space, T, Tab, U, V, W, X, Y, Z,
    };
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    let digits = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
    let functions = [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
        F21, F22, F23, F24,
    ];
    let offset = |keys: &[Key], base: u16| {
        let index = keys.iter().position(|candidate| *candidate == key)?;
        u16::try_from(index).ok().map(|index| base + index)
    };
    let named = match key {
        Backspace => Some(0x08),
        Tab => Some(0x09),
        Enter => Some(0x0D),
        Escape => Some(0x1B),
        Space => Some(0x20),
        PageUp => Some(0x21),
        PageDown => Some(0x22),
        End => Some(0x23),
        Home => Some(0x24),
        ArrowLeft => Some(0x25),
        ArrowUp => Some(0x26),
        ArrowRight => Some(0x27),
        ArrowDown => Some(0x28),
        Insert => Some(0x2D),
        Delete => Some(0x2E),
        Semicolon => Some(0xBA),
        Equals | Plus => Some(0xBB),
        Comma => Some(0xBC),
        Minus => Some(0xBD),
        Period => Some(0xBE),
        Slash => Some(0xBF),
        Backtick => Some(0xC0),
        OpenBracket => Some(0xDB),
        Backslash => Some(0xDC),
        CloseBracket => Some(0xDD),
        Quote => Some(0xDE),
        _ => None,
    };
    named
        .or_else(|| offset(&letters, 0x41))
        .or_else(|| offset(&digits, 0x30))
        .or_else(|| offset(&functions, 0x70))
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::vk_name;
    use egui::{Event, InputState, Key, KeyboardShortcut, Modifiers, RawInput};

    use super::{consume_plain, consume_shortcut, plain_key, virtual_key};

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn a_plain_key_leaves_its_alt_and_shift_shortcuts_alone() {
        let mut input = InputState::default();
        input.events = vec![press(Key::J, Modifiers::ALT), press(Key::F7, Modifiers::SHIFT)];
        assert!(!consume_plain(&mut input, Key::J), "Alt+J is not J");
        assert!(!consume_plain(&mut input, Key::F7), "Shift+F7 is not F7");
        assert_eq!(input.events.len(), 2, "both stay for their own shortcuts");
        input.events.push(press(Key::J, Modifiers::NONE));
        assert!(consume_plain(&mut input, Key::J));
        assert_eq!(input.events.len(), 2, "only the plain J was taken");
    }

    #[test]
    fn a_shortcut_leaves_the_one_with_shift_beside_it_alone() {
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let mut input = InputState::default();
        input.events = vec![press(Key::A, ctrl | Modifiers::SHIFT)];
        let short = KeyboardShortcut::new(Modifiers::COMMAND, Key::A);
        assert!(!consume_shortcut(&mut input, short), "it is not Ctrl+A");
        let both = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
        assert!(consume_shortcut(&mut input, both));
        input.events.push(press(Key::A, ctrl));
        assert!(!consume_shortcut(&mut input, both), "nor the other way round");
        assert!(consume_shortcut(&mut input, short));
    }

    /// Regression: the typing gate read any focused widget as a text field, so a single-key
    /// shortcut never fired while a button or a card had the focus.
    #[test]
    fn a_focused_button_lets_a_plain_key_through_and_a_text_field_does_not() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        // Each pass draws a button and a text field, focuses one of them, then reads J.
        let mut pass = |focus_field: bool| {
            let input =
                RawInput { events: vec![press(Key::J, Modifiers::NONE)], ..RawInput::default() };
            let mut fired = false;
            let mut output = ctx.run_ui(input, |ui| {
                let play = ui.button("Play");
                let field = ui.text_edit_singleline(&mut text);
                if focus_field {
                    field.request_focus();
                } else {
                    play.request_focus();
                }
                fired = plain_key(ui.ctx(), Key::J);
            });
            // No renderer takes the font atlas here; egui asks for that to be said.
            output.textures_delta.clear();
            fired
        };
        // The first pass of each case moves the focus; the second reads J with it in place.
        pass(false);
        assert!(pass(false), "a focused button is not typing");
        pass(true);
        assert!(!pass(true), "J in a focused text field is text");
    }

    /// The hotkey field stores what the recorder's settings name: the key caps read back as the
    /// key that was pressed.
    #[test]
    fn virtual_keys_read_back_as_their_key_caps() {
        let cases = [
            (Key::F8, "F8"),
            (Key::A, "A"),
            (Key::Num5, "5"),
            (Key::ArrowLeft, "Left"),
            (Key::Space, "Space"),
            (Key::F24, "F24"),
            (Key::Minus, "-"),
        ];
        for (key, cap) in cases {
            let vk = virtual_key(key).unwrap_or_else(|| panic!("{key:?} has a code"));
            assert_eq!(vk_name(vk), cap, "{key:?}");
        }
        assert_eq!(virtual_key(Key::Copy), None);
    }
}
