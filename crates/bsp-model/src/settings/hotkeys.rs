//! The hotkeys: the actions, their bindings and what a key cap reads.

use std::collections::BTreeMap;

use bsp_i18n::{Text, t, text};
use serde::{Deserialize, Serialize};

/// Modifier keys as bits: `CTRL | SHIFT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const SHIFT: Self = Self(4);
    pub const WIN: Self = Self(8);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x0f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Middle,
    /// Mouse button 4 (back).
    X1,
    /// Mouse button 5 (forward).
    X2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyInput {
    /// A Windows virtual-key code (`VK_F8` = 0x77).
    Key(u16),
    Mouse(MouseButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub input: HotkeyInput,
}

impl Hotkey {
    pub const fn key(modifiers: Modifiers, vk: u16) -> Self {
        Self { modifiers, input: HotkeyInput::Key(vk) }
    }

    /// "Ctrl+Shift+F8", "Mouse 4": the key in running text and tooltips.
    pub fn label(self) -> String {
        self.joined("+")
    }

    /// "Ctrl + Shift + F8", "Mouse 4": the words of a key cap.
    pub fn cap_label(self) -> String {
        self.joined(" + ")
    }

    /// The modifiers and the input, `plus` between them.
    fn joined(self, plus: &str) -> String {
        let mut out = String::new();
        for (bit, name) in [
            (Modifiers::CTRL, t!("key.ctrl")),
            (Modifiers::ALT, t!("key.alt")),
            (Modifiers::SHIFT, t!("key.shift")),
            (Modifiers::WIN, t!("key.win")),
        ] {
            if self.modifiers.contains(bit) && bit != Modifiers::NONE {
                out.push_str(name);
                out.push_str(plus);
            }
        }
        match self.input {
            HotkeyInput::Key(vk) => out.push_str(&vk_name(vk)),
            HotkeyInput::Mouse(MouseButton::Middle) => out.push_str(t!("key.mouse.middle")),
            HotkeyInput::Mouse(MouseButton::X1) => out.push_str(t!("key.mouse.x1")),
            HotkeyInput::Mouse(MouseButton::X2) => out.push_str(t!("key.mouse.x2")),
        }
        out
    }
}

/// The key-cap name of a Windows virtual-key code. A name of two words holds them together with
/// a non-breaking space: a key cap is one thing to its reader, so a wrapped line never splits it.
pub fn vk_name(vk: u16) -> String {
    let named = match vk {
        0x08 => t!("key.backspace"),
        0x09 => t!("key.tab"),
        0x0D => t!("key.enter"),
        0x13 => t!("key.pause"),
        0x14 => t!("key.caps_lock"),
        0x1B => t!("key.esc"),
        0x20 => t!("key.space"),
        0x21 => t!("key.page_up"),
        0x22 => t!("key.page_down"),
        0x23 => t!("key.end"),
        0x24 => t!("key.home"),
        0x25 => t!("key.left"),
        0x26 => t!("key.up"),
        0x27 => t!("key.right"),
        0x28 => t!("key.down"),
        0x2C => t!("key.print_screen"),
        0x2D => t!("key.insert"),
        0x2E => t!("key.delete"),
        0x6A => "Num\u{a0}*",
        0x6B => "Num\u{a0}+",
        0x6D => "Num\u{a0}-",
        0x6E => "Num\u{a0}.",
        0x6F => "Num\u{a0}/",
        0x90 => t!("key.num_lock"),
        0x91 => t!("key.scroll_lock"),
        0xC0 => "`",
        0xBD => "-",
        0xBB => "=",
        0xDB => "[",
        0xDD => "]",
        0xDC => "\\",
        0xBA => ";",
        0xDE => "'",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => {
            char::from_u32(u32::from(vk)).map_or_else(String::new, String::from)
        }
        0x60..=0x69 => format!("Num\u{a0}{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => t!("key.other", code = format!("0x{vk:02X}")),
    }
}

/// The actions a hotkey can trigger. The aliases are the words a recorder up to 0.7.3 names one
/// in ([`crate::stats::HealthIssue::HotkeyTaken`]): it runs on for a moment after an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    #[serde(alias = "Save clip")]
    SaveClip,
    #[serde(alias = "Save short clip")]
    SaveShortClip,
    #[serde(alias = "Replay buffer on/off")]
    ToggleReplayBuffer,
    #[serde(alias = "Start/stop recording")]
    ToggleRecording,
    #[serde(alias = "Bookmark")]
    Bookmark,
}

impl HotkeyAction {
    pub const ALL: [Self; 5] = [
        Self::SaveClip,
        Self::SaveShortClip,
        Self::Bookmark,
        Self::ToggleRecording,
        Self::ToggleReplayBuffer,
    ];

    pub fn label(self) -> &'static str {
        self.text().get()
    }

    /// The label by its name; a log line has it in English.
    pub const fn text(self) -> Text {
        match self {
            Self::SaveClip => text!("command.save_clip"),
            Self::SaveShortClip => text!("command.save_short_clip"),
            Self::ToggleReplayBuffer => text!("command.replay_buffer"),
            Self::ToggleRecording => text!("command.recording"),
            Self::Bookmark => text!("command.bookmark"),
        }
    }
}

/// One binding per action; `None` leaves the action without a hotkey.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeySettings {
    pub bindings: BTreeMap<HotkeyAction, Option<Hotkey>>,
}

impl HotkeySettings {
    pub fn binding(&self, action: HotkeyAction) -> Option<Hotkey> {
        self.bindings.get(&action).copied().flatten()
    }
}

impl Default for HotkeySettings {
    fn default() -> Self {
        const VK_F7: u16 = 0x76;
        const VK_F8: u16 = 0x77;
        const VK_F9: u16 = 0x78;
        let bindings = BTreeMap::from([
            (HotkeyAction::SaveClip, Some(Hotkey::key(Modifiers::NONE, VK_F8))),
            (HotkeyAction::SaveShortClip, Some(Hotkey::key(Modifiers::SHIFT, VK_F8))),
            (HotkeyAction::Bookmark, Some(Hotkey::key(Modifiers::NONE, VK_F7))),
            (HotkeyAction::ToggleRecording, Some(Hotkey::key(Modifiers::NONE, VK_F9))),
            (HotkeyAction::ToggleReplayBuffer, Some(Hotkey::key(Modifiers::CTRL, VK_F9))),
        ]);
        Self { bindings }
    }
}
