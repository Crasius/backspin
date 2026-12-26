//! What each setting of the setup does, in words for somebody who never set up a recorder: the info
//! mark beside the row says them (`ui_widgets::controls::info`).

use bsp_i18n::t;
use bsp_model::settings::HotkeyAction;

use crate::ui::table::RowId;

/// The words for `row`, if the setup explains it.
pub(crate) fn words(row: RowId) -> Option<&'static str> {
    Some(match row {
        RowId::Codec => t!("explain.codec"),
        RowId::Resolution => t!("explain.resolution"),
        RowId::FrameRate => t!("explain.frame_rate"),
        RowId::QualityBy => t!("explain.quality"),
        RowId::Bitrate => t!("explain.bitrate"),
        RowId::Key(HotkeyAction::SaveClip) => t!("explain.save_clip"),
        RowId::ClipLength => t!("explain.clip_length"),
        RowId::KeepLast => t!("explain.keep_last"),
        RowId::KeepItIn => t!("explain.keep_it_in"),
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
    })
}
