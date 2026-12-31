//! A recorder of another profile (`bsp_model::profile`) beside the user's installed one: what of
//! its settings must not reach the PC both share.
//!
//! - **Keys.** A binding the installed recorder has is dropped here, whichever of the two starts
//!   first: `RegisterHotKey` gives a key to one program, so the installed one would lose it. Its
//!   bindings come from its settings file, which is only read; without the file no Backspin is
//!   installed and every key is free.
//! - **Files in a game's folder.** A push integration's config file has one name for every
//!   Backspin, so this one installs none.
//! - **Start with Windows** stays off; the entry in the registry is the installed one's
//!   (`crate::run`).
//!
//! The settings file itself keeps what the user chose; only the recorder's copy changes.

use bsp_model::settings::{HotkeySettings, Settings};
use bsp_store::{AppPaths, profile};
use tracing::warn;

/// Takes out of `settings` what belongs to the installed Backspin; nothing in the product.
pub(crate) fn keep_apart(settings: &mut Settings) {
    if profile().is_none() {
        return;
    }
    let installed = installed_hotkeys();
    if let Some(installed) = &installed {
        let before = settings.hotkeys.bindings.values().flatten().count();
        drop_shared(&mut settings.hotkeys, installed);
        let left = settings.hotkeys.bindings.values().flatten().count();
        if left < before {
            warn!("{} hotkeys belong to the installed Backspin and stay with it", before - left);
        }
    }
    settings.integrations.installed.clear();
    settings.general.start_with_windows = false;
}

/// The bindings of the installed Backspin; `None` when none is installed. It reads the file
/// itself: `settings_file::load` sets a damaged file aside, which only its owner may do. A file
/// that does not read counts as the shipped bindings.
fn installed_hotkeys() -> Option<HotkeySettings> {
    let file = AppPaths::of_profile(None).ok()?.settings_file();
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some(HotkeySettings::default()),
    };
    let sections = serde_json::from_slice::<serde_json::Value>(&bytes).ok();
    let own = sections.and_then(|mut all| all.get_mut("hotkeys").map(serde_json::Value::take));
    Some(own.and_then(|own| serde_json::from_value(own).ok()).unwrap_or_default())
}

fn drop_shared(own: &mut HotkeySettings, installed: &HotkeySettings) {
    for binding in own.bindings.values_mut() {
        if binding.is_some_and(|key| installed.bindings.values().any(|held| *held == Some(key))) {
            *binding = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::{Hotkey, HotkeyAction, Modifiers};

    use super::*;

    #[test]
    fn a_key_the_installed_recorder_holds_stays_with_it_also_under_another_action() {
        const VK_F8: u16 = 0x77;
        const VK_F10: u16 = 0x79;
        let mut own = HotkeySettings::default();
        let (f8, f10) = (Hotkey::key(Modifiers::NONE, VK_F8), Hotkey::key(Modifiers::NONE, VK_F10));
        own.bindings.insert(HotkeyAction::Bookmark, Some(f10));
        let mut installed = HotkeySettings::default();
        installed.bindings.clear();
        installed.bindings.insert(HotkeyAction::ToggleRecording, Some(f8));

        drop_shared(&mut own, &installed);

        assert_eq!(own.binding(HotkeyAction::SaveClip), None);
        assert_eq!(own.binding(HotkeyAction::Bookmark), Some(f10));
    }
}
