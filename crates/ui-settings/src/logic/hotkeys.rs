//! Hotkey conflicts: which action already holds a binding, which bindings the page refuses, and
//! the action a recorder report names.
//!
//! A binding is refused when another action holds it (one key, one action; the message names the
//! holder and offers to move the key) and when it is a typing key without Ctrl, Alt or Win: the
//! recorder registers hotkeys for the whole session, so a plain letter, digit, space or
//! punctuation key would fire on every chat message. F-keys, the numpad, navigation keys and mouse
//! buttons stay free to bind alone. A file edited by hand can still hold two actions on one key;
//! [`conflicts`] finds those for the page to show.
//!
//! The page names an action as the Keys page's row does ([`name`]), so the row, a refusal and a
//! conflict all say the same words.

use bsp_model::settings::{Hotkey, HotkeyAction, HotkeyInput, HotkeySettings, Modifiers};

/// The action as the page names it: its row's label on the Keys page and the name in its
/// messages.
pub const fn name(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::SaveClip => "Save clip",
        HotkeyAction::SaveShortClip => "Save short clip",
        HotkeyAction::Bookmark => "Bookmark",
        HotkeyAction::ToggleRecording => "Start or stop recording",
        HotkeyAction::ToggleReplayBuffer => "Replay buffer on or off",
    }
}

/// Why a binding was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Another action holds the binding.
    Taken { holder: HotkeyAction },
    /// A typing key without Ctrl, Alt or Win.
    Typing,
}

/// Whether `action` may take `binding`; clearing (`None`) is always allowed.
pub fn check(
    bindings: &HotkeySettings,
    action: HotkeyAction,
    binding: Option<Hotkey>,
) -> Result<(), Refusal> {
    let Some(hotkey) = binding else {
        return Ok(());
    };
    if let Some(holder) = holder(bindings, hotkey, action) {
        return Err(Refusal::Taken { holder });
    }
    if is_typing(hotkey) {
        return Err(Refusal::Typing);
    }
    Ok(())
}

/// The action other than `except` bound to `hotkey`.
pub fn holder(
    bindings: &HotkeySettings,
    hotkey: Hotkey,
    except: HotkeyAction,
) -> Option<HotkeyAction> {
    HotkeyAction::ALL
        .into_iter()
        .find(|action| *action != except && bindings.binding(*action) == Some(hotkey))
}

/// Moves `hotkey` from `from` to `to`: `from` is left without a binding.
pub fn take(bindings: &mut HotkeySettings, from: HotkeyAction, to: HotkeyAction, hotkey: Hotkey) {
    bindings.bindings.insert(from, None);
    bindings.bindings.insert(to, Some(hotkey));
}

/// Every action whose binding an earlier action (in [`HotkeyAction::ALL`] order) holds too, with
/// that earlier action.
pub fn conflicts(bindings: &HotkeySettings) -> Vec<(HotkeyAction, HotkeyAction)> {
    let mut found = Vec::new();
    for (index, action) in HotkeyAction::ALL.into_iter().enumerate() {
        let Some(hotkey) = bindings.binding(action) else {
            continue;
        };
        let earlier = HotkeyAction::ALL
            .into_iter()
            .take(index)
            .find(|other| bindings.binding(*other) == Some(hotkey));
        if let Some(other) = earlier {
            found.push((action, other));
        }
    }
    found
}

/// The action a recorder report names: its label ("Save clip") or its settings key
/// (`save_clip`), compared without case. `None` for anything else.
pub fn named(text: &str) -> Option<HotkeyAction> {
    let text = text.trim();
    HotkeyAction::ALL
        .into_iter()
        .find(|action| action.label().eq_ignore_ascii_case(text) || key_of(*action) == text)
}

/// The action's key in `settings.json`.
const fn key_of(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::SaveClip => "save_clip",
        HotkeyAction::SaveShortClip => "save_short_clip",
        HotkeyAction::ToggleReplayBuffer => "toggle_replay_buffer",
        HotkeyAction::ToggleRecording => "toggle_recording",
        HotkeyAction::Bookmark => "bookmark",
    }
}

/// A key that types text: letters, digits, space, Enter, Tab and the punctuation keys, without a
/// modifier that stops it from typing (Shift still types).
fn is_typing(hotkey: Hotkey) -> bool {
    let HotkeyInput::Key(vk) = hotkey.input else {
        return false;
    };
    let guarded = [Modifiers::CTRL, Modifiers::ALT, Modifiers::WIN]
        .into_iter()
        .any(|bit| hotkey.modifiers.contains(bit));
    let types =
        matches!(vk, 0x09 | 0x0D | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDE);
    types && !guarded
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::MouseButton;

    use super::*;

    const VK_F8: u16 = 0x77;
    const VK_F9: u16 = 0x78;

    fn mouse(button: MouseButton) -> Hotkey {
        Hotkey { modifiers: Modifiers::NONE, input: HotkeyInput::Mouse(button) }
    }

    #[test]
    fn a_taken_binding_names_the_action_that_holds_it() {
        let bindings = HotkeySettings::default();
        let f9 = Some(Hotkey::key(Modifiers::NONE, VK_F9));
        assert_eq!(
            check(&bindings, HotkeyAction::Bookmark, f9),
            Err(Refusal::Taken { holder: HotkeyAction::ToggleRecording })
        );
        assert_eq!(check(&bindings, HotkeyAction::ToggleRecording, f9), Ok(()), "its own key");
        let ctrl_shift_f8 = Hotkey::key(Modifiers::CTRL.union(Modifiers::SHIFT), VK_F8);
        assert_eq!(check(&bindings, HotkeyAction::SaveClip, Some(ctrl_shift_f8)), Ok(()));
        assert_eq!(check(&bindings, HotkeyAction::Bookmark, Some(mouse(MouseButton::X1))), Ok(()));
        assert_eq!(check(&bindings, HotkeyAction::Bookmark, None), Ok(()), "clearing");
    }

    #[test]
    fn typing_keys_need_ctrl_alt_or_win() {
        let bindings = HotkeySettings::default();
        let action = HotkeyAction::Bookmark;
        for (modifiers, vk, refused) in [
            (Modifiers::NONE, 0x41, true),
            (Modifiers::SHIFT, 0x41, true),
            (Modifiers::NONE, 0x20, true),
            (Modifiers::NONE, 0xC0, true),
            (Modifiers::CTRL, 0x41, false),
            (Modifiers::ALT, 0x31, false),
            (Modifiers::NONE, 0x61, false),
            (Modifiers::NONE, 0x7B, false),
        ] {
            let result = check(&bindings, action, Some(Hotkey::key(modifiers, vk)));
            assert_eq!(result == Err(Refusal::Typing), refused, "{modifiers:?} 0x{vk:02X}");
        }
    }

    #[test]
    fn moving_a_key_leaves_its_old_action_unbound() {
        let mut bindings = HotkeySettings::default();
        let f9 = Hotkey::key(Modifiers::NONE, VK_F9);
        take(&mut bindings, HotkeyAction::ToggleRecording, HotkeyAction::Bookmark, f9);
        assert_eq!(bindings.binding(HotkeyAction::Bookmark), Some(f9));
        assert_eq!(bindings.binding(HotkeyAction::ToggleRecording), None);
        assert_eq!(conflicts(&bindings), Vec::new());
    }

    #[test]
    fn a_hand_edited_double_binding_is_found_once() {
        let mut bindings = HotkeySettings::default();
        let f8 = Some(Hotkey::key(Modifiers::NONE, VK_F8));
        bindings.bindings.insert(HotkeyAction::Bookmark, f8);
        assert_eq!(conflicts(&bindings), [(HotkeyAction::Bookmark, HotkeyAction::SaveClip)]);
        bindings.bindings.insert(HotkeyAction::SaveClip, None);
        bindings.bindings.insert(HotkeyAction::SaveShortClip, None);
        assert!(conflicts(&bindings).is_empty(), "unbound actions never conflict");
    }

    #[test]
    fn the_page_names_an_action_as_the_keys_board_does() {
        assert_eq!(name(HotkeyAction::SaveClip), "Save clip");
        assert_eq!(name(HotkeyAction::ToggleReplayBuffer), "Replay buffer on or off");
        assert_eq!(name(HotkeyAction::ToggleRecording), "Start or stop recording");
    }

    #[test]
    fn reports_name_an_action_by_label_or_key() {
        assert_eq!(named("Save short clip"), Some(HotkeyAction::SaveShortClip));
        assert_eq!(named(" toggle_recording "), Some(HotkeyAction::ToggleRecording));
        assert_eq!(named("bookmark"), Some(HotkeyAction::Bookmark));
        assert_eq!(named("Push to talk"), None);
    }
}
