//! What each setting does and what to choose when in doubt, in words for somebody who never set up a
//! recorder: the info mark after a row's label says them (`ui_widgets::controls::info`), on the
//! pages, on a game's page and in the setup. Rows that a page draws by itself (the export
//! presets, a game's fight rules, the port) name their words where they are drawn.
//!
//! Where a list marks its entries, the words also say what "Suggested" and "Recommended" mean
//! (`crate::page::encoder::recommended`).

use std::borrow::Cow;

use bsp_i18n::t;
use bsp_model::settings::HotkeyAction;

use super::RowId;
use crate::logic::export;
use crate::page::SettingsPage;
use crate::page::encoder::recommended;
use crate::ui::about::pc::Pc;

/// The words for `row`; `None` for one that says all of it itself (a language, a button that opens
/// something, a key that cannot be changed) and for the rows drawn elsewhere (module doc).
pub(crate) fn words(page: &SettingsPage, row: RowId) -> Option<Cow<'static, str>> {
    let and = |words: &str, more: &str| Some(Cow::Owned(format!("{words}\n\n{more}")));
    Some(Cow::Borrowed(match row {
        RowId::Codec => return and(t!("explain.codec"), t!("explain.marks")),
        RowId::Resolution => return and(t!("explain.resolution"), t!("explain.marks")),
        RowId::FrameRate => return and(t!("explain.frame_rate"), t!("explain.marks")),
        RowId::QualityBy => return and(t!("explain.quality"), &recommended::rates(page)),
        RowId::Bitrate => return and(t!("explain.bitrate"), &recommended::rates(page)),
        RowId::KeepItIn | RowId::Pc(Pc::Buffer) => {
            return Some(Cow::Owned(ram_or_ssd(page)));
        }
        RowId::Pc(Pc::Codec) => t!("explain.pc_codec"),
        RowId::Pc(Pc::Picture) => t!("explain.pc_picture"),
        RowId::FullChroma => t!("explain.full_chroma"),
        RowId::KeepLast => t!("explain.keep_last"),
        RowId::StartWithGame => t!("explain.start_with_game"),
        RowId::ClipLength => t!("explain.clip_length"),
        RowId::ShortClipLength => t!("explain.short_clip_length"),
        RowId::Record => t!("explain.record"),
        RowId::Cursor => t!("explain.cursor"),
        RowId::Gpu => t!("explain.gpu"),
        RowId::SharpRegions => t!("explain.regions"),
        RowId::Input => t!("explain.input"),
        RowId::InputKeys => t!("explain.input_keys"),
        RowId::InputDepth => t!("explain.input_depth"),
        RowId::OverlayOwn => t!("explain.overlay_own"),
        RowId::OverlayOn => t!("explain.overlay_on"),
        RowId::OverlayMouse => t!("explain.overlay_mouse"),
        RowId::OverlayKeys => t!("explain.overlay_keys"),
        RowId::GameSound => t!("explain.game_sound"),
        RowId::OtherApps => t!("explain.other_apps"),
        RowId::Microphone => t!("explain.microphone"),
        RowId::MicrophoneDevice => t!("explain.microphone_device"),
        RowId::MicTest => t!("explain.mic_test"),
        RowId::AudioBitrate => t!("explain.audio_bitrate"),
        RowId::Key(HotkeyAction::SaveClip) => t!("explain.save_clip"),
        RowId::Key(HotkeyAction::SaveShortClip) => t!("explain.save_short_clip"),
        RowId::Key(HotkeyAction::Bookmark) => t!("explain.bookmark"),
        RowId::Key(HotkeyAction::ToggleRecording) => t!("explain.toggle_recording"),
        RowId::Key(HotkeyAction::ToggleReplayBuffer) => t!("explain.toggle_replay_buffer"),
        RowId::Folder => t!("explain.folder"),
        RowId::AutoBudget => t!("explain.auto_budget"),
        RowId::LongBudget => t!("explain.long_budget"),
        RowId::KeptClips => t!("explain.kept_clips"),
        RowId::CleanUp => t!("explain.clean_up"),
        RowId::StartWithWindows | RowId::Pc(Pc::Start) => t!("explain.start_with_windows"),
        RowId::Theme => t!("explain.theme"),
        RowId::ClipSound => t!("explain.clip_sound"),
        RowId::BestClipBig => t!("explain.best_clip"),
        RowId::HoverPreview => t!("explain.hover"),
        RowId::Sort => t!("explain.sort"),
        RowId::GroupBy => t!("explain.group_by"),
        RowId::MatchLine => t!("explain.match_line"),
        RowId::TileSize => t!("explain.tile_size"),
        _ => return None,
    }))
}

/// When the replay buffer is better in RAM and when on the SSD, with what it takes now.
pub(crate) fn ram_or_ssd(page: &SettingsPage) -> String {
    let settings = page.settings();
    let recording = &settings.recording;
    let takes = recording.buffer_bytes(&settings.audio, recording.replay_buffer);
    t!("explain.keep_it_in", size = export::size_words(takes))
}
