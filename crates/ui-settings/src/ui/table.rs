//! The one table of every settings row ("Search settings" filters across all pages from the same
//! row definitions): each page's groups in the order and the lines they are drawn in, each group's
//! title and head, and each row's label and hint. The pages draw from it (`super::pages`,
//! `super::game`), and the sidebar's search filters it ([`matches()`], `super::search`), so a row
//! the user finds is the row the page shows, with the same words.
//!
//! A row names its control by [`RowId`] (`row_id`), which also names the field whose messages show
//! under it ([`RowId::field`]); `super::bind` draws and commits each. The game page's
//! rows are per game ([`GroupDef::per_game`]): the page draws them for the game it shows, the
//! search lists them with a way to the Games page. Labels and hints that follow the settings ("The
//! last 2 minutes.", the clips folder's path) are [`Words::Of`], built from the page's texts.
//!
//! The Recording and Audio rows are also a game's own rows: its page draws the same groups bound
//! to the game (`SettingsPage::in_game`), each row that stands for a recording or audio field a
//! game can own ([`RowId::game_field`], [`shows`]).

mod row_id;
mod show;

pub(crate) use row_id::RowId;
pub(crate) use show::{groups_of, has_rows, matches, normalized, shows};

use bsp_i18n::{Text, text};
use bsp_model::settings::HotkeyAction;

use crate::page::{Page, Section, SettingsPage, encoder};

/// A label or a hint: fixed, or read from the page.
#[derive(Clone, Copy)]
pub(crate) enum Words {
    Fixed(Text),
    Of(fn(&SettingsPage) -> String),
}

impl Words {
    pub(crate) fn text(self, page: &SettingsPage) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Fixed(text) => std::borrow::Cow::Borrowed(text.get()),
            Self::Of(read) => std::borrow::Cow::Owned(read(page)),
        }
    }

    /// The English of fixed words, by which the search finds them in every language.
    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Fixed(text) => text.source(),
            Self::Of(_) => "",
        }
    }
}

/// One row: its control, label and hint, and words the search also finds it by.
#[derive(Clone, Copy)]
pub(crate) struct RowDef {
    pub id: RowId,
    pub label: Words,
    pub hint: Option<Words>,
    pub also: Option<Text>,
}

/// One group: a title over a card, in a line of a page, left or right.
pub(crate) struct GroupDef {
    pub page: Page,
    pub line: usize,
    pub right: bool,
    pub title: Text,
    pub head: Option<Words>,
    pub rows: &'static [RowDef],
    /// The section an `OpenSettings` from elsewhere opens at this group.
    pub section: Option<Section>,
    /// The game page's rows: drawn per game (module doc). Export's rows are drawn by its own
    /// page too (`super::export`), so they are such groups as well: the search shows them with
    /// Open.
    pub per_game: bool,
}

const fn row(id: RowId, label: Text, hint: Option<Text>) -> RowDef {
    let hint = match hint {
        Some(hint) => Some(Words::Fixed(hint)),
        None => None,
    };
    RowDef { id, label: Words::Fixed(label), hint, also: None }
}

const fn found(def: RowDef, also: Text) -> RowDef {
    RowDef { also: Some(also), ..def }
}

const fn hinted(id: RowId, label: Text, hint: fn(&SettingsPage) -> String) -> RowDef {
    RowDef { id, label: Words::Fixed(label), hint: Some(Words::Of(hint)), also: None }
}

/// The row of the input overlay's layer at `PLACE`, one for each that can have one.
const fn layer<const PLACE: usize>() -> RowDef {
    RowDef {
        id: RowId::OverlayLayer(PLACE),
        label: Words::Of(super::bind::input::layer_name::<PLACE>),
        hint: None,
        also: None,
    }
}

/// The credit of the language at `PLACE` in `LANGUAGES`, one row for each with a translator.
const fn translation<const PLACE: usize>() -> RowDef {
    RowDef {
        id: RowId::Translation(PLACE),
        label: Words::Of(super::about::language_name::<PLACE>),
        hint: Some(Words::Of(super::about::translated_by::<PLACE>)),
        also: Some(text!("row.translation_also")),
    }
}

/// What a fixed key's cap shows: a key that has a word, or arrows and letters, which every
/// language shows alike.
#[derive(Clone, Copy)]
pub(crate) enum Cap {
    Word(Text),
    Keys(&'static str),
}

impl Cap {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Word(word) => word.get(),
            Self::Keys(keys) => keys,
        }
    }
}

/// The keys the app fixes (Keys, "In the app" and "Trim"): label and cap.
pub(crate) const FIXED_KEYS: [(Text, Cap); 7] = [
    (text!("key.play"), Cap::Word(text!("key.play_cap"))),
    (text!("key.clip"), Cap::Keys("Left Right")),
    (text!("key.moment"), Cap::Keys("J L")),
    (text!("key.frame"), Cap::Keys(", .")),
    (text!("key.range"), Cap::Keys("I O")),
    (text!("key.save"), Cap::Word(text!("key.save_cap"))),
    (text!("key.favourite"), Cap::Keys("F")),
];

const fn fixed(index: usize) -> RowDef {
    RowDef {
        id: RowId::FixedKey(index),
        label: Words::Fixed(FIXED_KEYS[index].0),
        hint: None,
        also: None,
    }
}

/// "Move clips", which stands on the pages of the storage add-ons and on none of these: only the
/// search shows it (`super::search`).
pub(crate) const MOVE_CLIPS: GroupDef = GroupDef {
    page: Page::Storage,
    line: 0,
    right: false,
    title: text!("group.move"),
    head: None,
    rows: &[found(
        row(RowId::Move, text!("group.move"), Some(text!("row.move_hint"))),
        text!("row.move_also"),
    )],
    section: None,
    per_game: false,
};

/// Every group of every page, in the pages' order (module doc).
pub(crate) const GROUPS: &[GroupDef] = &[
    GroupDef {
        page: Page::Recording,
        line: 0,
        right: false,
        title: text!("group.video"),
        head: None,
        rows: &[
            found(
                row(RowId::Codec, text!("row.codec"), Some(text!("row.codec_hint"))),
                text!("row.codec_also"),
            ),
            found(
                row(RowId::FrameRate, text!("row.frame_rate"), None),
                text!("row.frame_rate_also"),
            ),
            row(RowId::Resolution, text!("row.resolution"), Some(text!("row.resolution_hint"))),
            found(row(RowId::QualityBy, text!("row.quality"), None), text!("row.quality_also")),
            RowDef {
                id: RowId::Bitrate,
                label: Words::Of(|page| page.rate_words().0.to_owned()),
                hint: Some(Words::Of(|page| page.rate_words().1.to_owned())),
                also: Some(text!("row.bitrate_also")),
            },
            found(
                row(
                    RowId::FullChroma,
                    text!("row.full_chroma"),
                    Some(text!("row.full_chroma_hint")),
                ),
                text!("row.full_chroma_also"),
            ),
        ],
        section: Some(Section::Recording),
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 0,
        right: true,
        title: text!("group.replay_buffer"),
        head: Some(Words::Fixed(text!("group.replay_buffer_head"))),
        rows: &[
            row(RowId::KeepLast, text!("row.keep_last"), Some(text!("row.keep_last_hint"))),
            hinted(RowId::StartWithGame, text!("row.start_with_game"), |page| {
                page.texts.buffer_key.clone()
            }),
            row(RowId::ClipLength, text!("row.clip_length"), None),
            row(RowId::ShortClipLength, text!("row.short_clip_length"), None),
            found(
                row(RowId::KeepItIn, text!("row.keep_it_in"), Some(text!("row.keep_it_in_hint"))),
                text!("row.keep_it_in_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 1,
        right: false,
        title: text!("group.capture"),
        head: None,
        rows: &[
            found(row(RowId::Record, text!("row.record"), None), text!("row.record_also")),
            row(RowId::Cursor, text!("row.cursor"), None),
            found(
                hinted(RowId::Gpu, text!("row.gpu"), encoder::backend_words),
                text!("row.gpu_also"),
            ),
            found(
                row(RowId::SharpRegions, text!("row.regions"), Some(text!("row.regions_hint"))),
                text!("row.regions_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 1,
        right: true,
        title: text!("group.input"),
        head: None,
        rows: &[
            found(
                row(RowId::Input, text!("row.input"), Some(text!("row.input_hint"))),
                text!("row.input_also"),
            ),
            found(
                row(RowId::InputKeys, text!("row.input_keys"), Some(text!("row.input_keys_hint"))),
                text!("row.input_keys_also"),
            ),
            found(
                hinted(RowId::InputDepth, text!("row.input_depth"), |page| page.keyboards.line()),
                text!("row.input_depth_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 2,
        right: false,
        title: text!("group.overlay"),
        head: Some(Words::Fixed(text!("group.overlay_head"))),
        rows: &[
            row(RowId::OverlayOwn, text!("row.overlay_own"), None),
            found(
                row(RowId::OverlayOn, text!("row.overlay_on"), Some(text!("row.overlay_on_hint"))),
                text!("row.overlay_on_also"),
            ),
            layer::<0>(),
            layer::<1>(),
            layer::<2>(),
            layer::<3>(),
            layer::<4>(),
            layer::<5>(),
            layer::<6>(),
            layer::<7>(),
            found(
                row(RowId::OverlayEdit, text!("row.overlay_edit"), None),
                text!("row.overlay_edit_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Audio,
        line: 0,
        right: false,
        title: text!("group.tracks"),
        head: Some(Words::Fixed(text!("group.tracks_head"))),
        rows: &[
            row(RowId::GameSound, text!("row.game_sound"), Some(text!("row.game_sound_hint"))),
            found(
                row(RowId::OtherApps, text!("row.other_apps"), Some(text!("row.other_apps_hint"))),
                text!("row.other_apps_also"),
            ),
            found(
                row(RowId::Microphone, text!("row.microphone"), None),
                text!("row.microphone_also"),
            ),
            found(
                row(RowId::MicrophoneDevice, text!("row.microphone_device"), None),
                text!("row.microphone_device_also"),
            ),
            found(
                row(RowId::MicTest, text!("row.mic_test"), Some(text!("row.mic_test_hint"))),
                text!("row.mic_test_also"),
            ),
        ],
        section: Some(Section::Audio),
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 2,
        right: false,
        title: text!("group.overlay"),
        head: Some(Words::Fixed(text!("group.overlay_head"))),
        rows: &[
            row(RowId::OverlayOwn, text!("row.overlay_own"), None),
            found(
                row(RowId::OverlayOn, text!("row.overlay_on"), Some(text!("row.overlay_on_hint"))),
                text!("row.overlay_on_also"),
            ),
            layer::<0>(),
            layer::<1>(),
            layer::<2>(),
            layer::<3>(),
            layer::<4>(),
            layer::<5>(),
            layer::<6>(),
            layer::<7>(),
            found(
                row(RowId::OverlayEdit, text!("row.overlay_edit"), None),
                text!("row.overlay_edit_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Audio,
        line: 0,
        right: true,
        title: text!("row.quality"),
        head: Some(Words::Fixed(text!("group.audio_quality_head"))),
        rows: &[found(
            row(RowId::AudioBitrate, text!("row.audio_bitrate"), None),
            text!("row.audio_bitrate_also"),
        )],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 0,
        right: false,
        title: text!("group.clips"),
        head: Some(Words::Fixed(text!("group.clips_head"))),
        rows: &[
            found(
                hinted(RowId::Key(HotkeyAction::SaveClip), text!("action.save_clip"), |page| {
                    page.texts.save_hint.clone()
                }),
                text!("action.also"),
            ),
            found(
                hinted(
                    RowId::Key(HotkeyAction::SaveShortClip),
                    text!("action.save_short_clip"),
                    |page| page.texts.short_hint.clone(),
                ),
                text!("action.also"),
            ),
            found(
                row(
                    RowId::Key(HotkeyAction::Bookmark),
                    text!("action.bookmark"),
                    Some(text!("row.bookmark_hint")),
                ),
                text!("action.also"),
            ),
        ],
        section: Some(Section::Hotkeys),
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 0,
        right: true,
        title: text!("page.recording"),
        head: Some(Words::Fixed(text!("group.recording_head"))),
        rows: &[
            found(
                row(
                    RowId::Key(HotkeyAction::ToggleRecording),
                    text!("action.toggle_recording"),
                    None,
                ),
                text!("action.also"),
            ),
            found(
                row(
                    RowId::Key(HotkeyAction::ToggleReplayBuffer),
                    text!("action.toggle_replay_buffer"),
                    None,
                ),
                text!("action.also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 1,
        right: false,
        title: text!("group.in_app"),
        head: Some(Words::Fixed(text!("group.in_app_head"))),
        rows: &[fixed(0), fixed(1), fixed(2), fixed(3)],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 1,
        right: true,
        title: text!("group.trim"),
        head: None,
        rows: &[fixed(4), fixed(5), fixed(6)],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 0,
        right: false,
        title: text!("group.clips_folder"),
        head: Some(Words::Of(|page| page.free.words(page.paths.clips_dir()))),
        rows: &[
            RowDef {
                id: RowId::Folder,
                label: Words::Of(|page| page.texts.folder.clone()),
                hint: None,
                also: Some(text!("row.folder_also")),
            },
            found(
                row(RowId::OpenFolder, text!("row.open_folder"), None),
                text!("row.open_folder_also"),
            ),
        ],
        section: Some(Section::Storage),
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 0,
        right: true,
        title: text!("group.space"),
        head: Some(Words::Fixed(text!("group.space_head"))),
        rows: &[
            found(row(RowId::AutoBudget, text!("row.auto_budget"), None), text!("row.budget_also")),
            found(row(RowId::LongBudget, text!("row.long_budget"), None), text!("row.budget_also")),
            row(RowId::KeptClips, text!("row.kept_clips"), None),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 1,
        right: false,
        title: text!("group.clean_up"),
        head: None,
        rows: &[found(
            row(RowId::CleanUp, text!("row.clean_up"), Some(text!("row.clean_up_hint"))),
            text!("row.clean_up_also"),
        )],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 1,
        right: true,
        title: text!("group.places"),
        head: None,
        rows: &[found(row(RowId::Places, text!("row.places"), None), text!("row.places_also"))],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::General,
        line: 0,
        right: false,
        title: text!("group.app"),
        head: None,
        rows: &[
            found(
                row(RowId::Language, text!("row.language"), Some(text!("row.language_hint"))),
                text!("row.language_also"),
            ),
            found(
                row(
                    RowId::StartWithWindows,
                    text!("row.start_with_windows"),
                    Some(text!("row.start_with_windows_hint")),
                ),
                text!("row.start_with_windows_also"),
            ),
            found(row(RowId::Theme, text!("row.theme"), None), text!("row.theme_also")),
            found(row(RowId::Look, text!("row.look"), None), text!("row.look_also")),
            row(RowId::ClipSound, text!("row.clip_sound"), Some(text!("row.clip_sound_hint"))),
        ],
        section: Some(Section::General),
        per_game: false,
    },
    GroupDef {
        page: Page::General,
        line: 0,
        right: true,
        title: text!("group.library"),
        head: None,
        rows: &[
            row(RowId::BestClipBig, text!("row.best_clip"), None),
            found(
                row(RowId::HoverPreview, text!("row.hover"), Some(text!("row.hover_hint"))),
                text!("row.hover_also"),
            ),
            found(row(RowId::Sort, text!("row.sort"), None), text!("row.sort_also")),
            found(
                row(RowId::TileSize, text!("row.tile_size"), Some(text!("row.tile_size_hint"))),
                text!("row.tile_size_also"),
            ),
        ],
        section: None,
        per_game: false,
    },
    // About: under the app's own head (`super::about`), which the search finds through the licence
    // row's words.
    GroupDef {
        page: Page::About,
        line: 0,
        right: false,
        title: text!("group.licences"),
        head: None,
        rows: &[
            found(
                row(RowId::OwnLicence, text!("row.own_licence"), Some(super::about::OWN_LICENCE)),
                text!("row.own_licence_also"),
            ),
            RowDef {
                id: RowId::ThirdParty,
                label: Words::Fixed(text!("row.third_party")),
                hint: Some(Words::Of(super::about::third_party_hint)),
                also: Some(text!("row.third_party_also")),
            },
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::About,
        line: 0,
        right: true,
        title: text!("group.bug_reports"),
        head: None,
        rows: &[
            found(row(RowId::LogFiles, text!("row.log_files"), None), text!("row.log_files_also")),
            row(RowId::SettingsFile, text!("row.settings_file"), None),
            found(
                row(RowId::Activity, text!("row.activity"), Some(text!("row.activity_hint"))),
                text!("row.activity_also"),
            ),
        ],
        // The Activity row's dialog opens over it (`super::about::activity`).
        section: Some(Section::Activity),
        per_game: false,
    },
    GroupDef {
        page: Page::About,
        line: 1,
        right: false,
        title: text!("group.translations"),
        head: None,
        rows: &[translation::<2>()],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: false,
        title: text!("group.each_game"),
        head: None,
        rows: &[
            found(
                row(RowId::OwnValues, text!("row.own_values"), Some(text!("row.own_values_hint"))),
                text!("row.own_values_also"),
            ),
            found(
                row(RowId::AddGame, text!("row.add_game"), Some(text!("row.add_game_hint"))),
                text!("row.add_game_also"),
            ),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: false,
        title: text!("group.targets"),
        head: Some(Words::Fixed(text!("group.targets_head"))),
        rows: &[
            found(
                row(RowId::Targets, text!("group.targets"), Some(text!("row.targets_hint"))),
                text!("row.targets_also"),
            ),
            found(
                row(RowId::CopyRules, text!("row.copy_rules"), None),
                text!("row.copy_rules_also"),
            ),
            row(RowId::ResetRules, text!("row.reset_rules"), None),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: text!("group.modes"),
        head: Some(Words::Fixed(text!("group.modes_head"))),
        rows: &[found(
            row(RowId::Modes, text!("group.modes"), Some(text!("row.modes_hint"))),
            text!("row.modes_also"),
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: text!("group.fight"),
        head: None,
        rows: &[
            found(row(RowId::JoinWithin, text!("row.join"), None), text!("row.join_also")),
            found(row(RowId::WaitAfter, text!("row.wait"), None), text!("row.wait_also")),
            found(row(RowId::PauseBetween, text!("row.pause"), None), text!("row.pause_also")),
            found(row(RowId::PerDay, text!("row.per_day"), None), text!("row.per_day_also")),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: text!("group.detection"),
        head: Some(Words::Fixed(text!("group.detection_head"))),
        rows: &[found(
            row(RowId::Port, text!("row.port"), Some(text!("row.port_hint"))),
            text!("row.port_also"),
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Export,
        line: 0,
        right: false,
        title: text!("group.presets"),
        head: None,
        rows: &[found(
            row(
                RowId::ExportPresets,
                text!("row.export_presets"),
                Some(text!("row.export_presets_hint")),
            ),
            text!("row.export_presets_also"),
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Export,
        line: 1,
        right: false,
        title: text!("group.export_done"),
        head: None,
        rows: &[
            found(
                row(RowId::ExportFolder, text!("row.export_folder"), None),
                text!("row.export_folder_also"),
            ),
            found(
                row(
                    RowId::ExportReveal,
                    text!("row.export_reveal"),
                    Some(text!("row.export_reveal_hint")),
                ),
                text!("row.export_reveal_also"),
            ),
        ],
        section: None,
        per_game: true,
    },
];
