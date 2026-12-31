//! What each setting of the setup does, in words for somebody who never set up a recorder: the info
//! mark beside the row says them (`ui_widgets::controls::info`).

use std::borrow::Cow;

use bsp_i18n::t;
use bsp_model::settings::HotkeyAction;

use crate::logic::export;
use crate::page::SettingsPage;
use crate::ui::table::RowId;

/// The words for `row`, if the setup explains it.
pub(crate) fn words(page: &SettingsPage, row: RowId) -> Option<Cow<'static, str>> {
    Some(Cow::Borrowed(match row {
        RowId::Codec => t!("explain.codec"),
        RowId::Resolution => t!("explain.resolution"),
        RowId::FrameRate => t!("explain.frame_rate"),
        RowId::QualityBy => t!("explain.quality"),
        RowId::Bitrate => t!("explain.bitrate"),
        RowId::Key(HotkeyAction::SaveClip) => t!("explain.save_clip"),
        RowId::Key(HotkeyAction::SaveShortClip) => t!("explain.save_short_clip"),
        RowId::Key(HotkeyAction::Bookmark) => t!("explain.bookmark"),
        RowId::Key(HotkeyAction::ToggleRecording) => t!("explain.toggle_recording"),
        RowId::Key(HotkeyAction::ToggleReplayBuffer) => t!("explain.toggle_replay_buffer"),
        RowId::ClipLength => t!("explain.clip_length"),
        RowId::KeepLast => t!("explain.keep_last"),
        RowId::KeepItIn => return Some(Cow::Owned(ram_or_ssd(page))),
        RowId::OtherApps => t!("explain.other_apps"),
        RowId::Microphone => t!("explain.microphone"),
        RowId::MicrophoneDevice => t!("explain.microphone_device"),
        RowId::ClipSound => t!("explain.clip_sound"),
        RowId::Folder => t!("explain.folder"),
        RowId::AutoBudget => t!("explain.auto_budget"),
        RowId::LongBudget => t!("explain.long_budget"),
        RowId::CleanUp => t!("explain.clean_up"),
        RowId::StartWithWindows => t!("explain.start_with_windows"),
        _ => return None,
    }))
}

/// When the replay buffer is better in RAM and when on the SSD, with what it takes now.
pub(super) fn ram_or_ssd(page: &SettingsPage) -> String {
    let settings = page.settings();
    let recording = &settings.recording;
    let takes = recording.buffer_bytes(&settings.audio, recording.replay_buffer);
    t!("explain.keep_it_in", size = export::size_words(takes))
}
