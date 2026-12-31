//! A hotkey's key cap, on its settings row ([`row`]) and on the setup's welcome ([`cap`]): it takes a
//! new key and refuses one that another action holds or that types (`crate::logic::hotkeys`).

use bsp_model::settings::HotkeyAction;
use egui::{Id, Response, Ui};
use ui_widgets::controls::keys::{self, Capture};
use ui_widgets::focus;

use crate::logic::fields::{self, Field};
use crate::logic::hotkeys;
use crate::page::SettingsPage;
use crate::save::When;

/// The control of the row of `action`, as `super::control` says.
pub(super) fn row(
    ui: &mut Ui,
    page: &mut SettingsPage,
    action: HotkeyAction,
    (name, label): (&str, Id),
    wants_focus: bool,
) -> Option<When> {
    let (response, changed) = cap(ui, page, action, name);
    let response = response.labelled_by(label);
    if wants_focus {
        response.request_focus();
        focus::use_keyboard(ui.ctx());
    }
    changed
}

/// The key cap of `action`, read as `name`; when to save the key it took, if it took one.
pub(super) fn cap(
    ui: &mut Ui,
    page: &mut SettingsPage,
    action: HotkeyAction,
    name: &str,
) -> (Response, Option<When>) {
    let current = page.draft.hotkeys.binding(action);
    let (response, capture) = keys::key_capture(ui, current, name);
    let Capture::Changed(heard) = capture else {
        return (response, None);
    };
    let changed = match hotkeys::check(&page.draft.hotkeys, action, heard) {
        Ok(()) => {
            page.draft.hotkeys.bindings.insert(action, heard);
            Some(When::Now)
        }
        Err(refusal) => {
            if let Some(hotkey) = heard {
                page.messages
                    .refuse(Field::Hotkey(action), move || fields::refusal(hotkey, refusal));
            }
            None
        }
    };
    (response, changed)
}
