//! The fixes a message beside a control offers (`crate::logic::fields::Fix`), carried out.

use super::{Action, SettingsPage, encoder};
use crate::logic::fields::{Field, Fix};
use crate::logic::hotkeys;
use crate::save::When;

/// Applies the fix of the message beside `field`.
pub(super) fn apply(page: &mut SettingsPage, field: Field, now: f64) {
    let remedy = page.messages.get(field).and_then(|message| message.remedy.as_ref());
    let Some(fix) = remedy.map(|remedy| remedy.fix) else {
        return;
    };
    match fix {
        Fix::Retry => {
            page.messages.changed(field);
            page.last_field = Some(field);
            page.saver.schedule(When::Now, now);
        }
        Fix::UsePort(port) => {
            page.draft.integrations.gsi_port = port;
            page.view.port = port.to_string();
            page.commit(field, When::Now, now);
        }
        Fix::ChooseKey(action) => page.view.focus = Some(Field::Hotkey(action)),
        Fix::TakeKey { from, hotkey } => {
            if let Field::Hotkey(to) = field {
                hotkeys::take(&mut page.draft.hotkeys, from, to, hotkey);
                page.messages.changed(Field::Hotkey(from));
                page.commit(field, When::Now, now);
            }
        }
        Fix::ClearKey(action) => {
            page.draft.hotkeys.bindings.insert(action, None);
            page.commit(field, When::Now, now);
        }
        Fix::DefaultMicrophone => {
            page.draft.audio.microphone_device = None;
            page.commit(field, When::Now, now);
        }
        Fix::DefaultGpu => {
            page.draft.general.gpu = None;
            page.commit(field, When::Now, now);
        }
        Fix::UseCodec(codec) => {
            page.draft.recording.codec = codec;
            // As picking it from the list does (`crate::ui::bind::video`).
            page.draft.recording.full_chroma &= encoder::full_chroma_offer(page).has(codec);
            page.commit(field, When::Now, now);
        }
        Fix::OpenClipsFolder => {
            page.request(Action::OpenFolder(page.paths.clips_dir().to_path_buf()));
        }
        Fix::StartRecorder => page.request(Action::StartRecorder),
    }
}
