//! The control a row of the table names ([`RowId`]), the recording or audio field a game can own
//! behind it and the field whose messages show under it.

use bsp_model::settings::{GameField, HotkeyAction};

use crate::logic::fields::Field;
use crate::ui::about::pc::Pc;

/// The control of a row (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowId {
    Codec,
    FrameRate,
    Resolution,
    QualityBy,
    /// The bitrate, or the quality level while the quality is constant.
    Bitrate,
    /// 4:4:4; shown only where the GPU records and plays it (`crate::playback`).
    FullChroma,
    KeepLast,
    StartWithGame,
    ClipLength,
    ShortClipLength,
    /// Where the replay buffer keeps its blocks; shown only on an SSD (`crate::drive`).
    KeepItIn,
    Record,
    Cursor,
    /// Sharper regions: its count and the board's Edit (`super::bind::regions`).
    SharpRegions,
    /// The graphics card; its hint names the native encoder SDK that records, or why none does.
    Gpu,
    /// "Record input": the user's mouse and keys beside each clip.
    Input,
    /// "Keys to record": the capture set's count and the board's Edit (`super::super::bind::input`).
    InputKeys,
    /// "Record press depth".
    InputDepth,
    /// The input overlay of the clips without a look of their own: "Own look for this game" (on
    /// a game's page only), the layer's switch, each part's look and switch, and "Overlay editor"
    /// (`super::super::bind::overlay`).
    OverlayOwn,
    OverlayOn,
    OverlayMouse,
    OverlayKeys,
    OverlayEdit,
    GameSound,
    OtherApps,
    Microphone,
    MicrophoneDevice,
    MicTest,
    AudioBitrate,
    Key(HotkeyAction),
    /// A key the app fixes: an index into [`super::FIXED_KEYS`].
    FixedKey(usize),
    Folder,
    OpenFolder,
    AutoBudget,
    LongBudget,
    KeptClips,
    CleanUp,
    /// The place off this PC that gets copies; shown only while one can be picked.
    Places,
    /// The move of clips from one place to another; shown only while there is something to show.
    Move,
    StartWithWindows,
    /// General's way back to the first start's setup, which the shell frames.
    SetUp,
    Language,
    Theme,
    ClipSound,
    BestClipBig,
    HoverPreview,
    Sort,
    /// What the wall's headings stand for.
    GroupBy,
    MatchLine,
    /// The wall's tile size.
    TileSize,
    /// What About tells of this PC (`super::super::about::pc`).
    Pc(Pc),
    /// About's licence of Backspin itself, whose View shows its text.
    OwnLicence,
    /// About's third-party licences, whose Open shows them in a dialog (`super::super::about`).
    ThirdParty,
    /// About's credit for the language at this place in `LANGUAGES`, whose button opens the
    /// translator's page.
    Translation(usize),
    LogFiles,
    SettingsFile,
    /// About's row that opens the activity log (`super::super::about::activity`).
    Activity,
    /// The game page's parts, per game.
    Targets,
    Modes,
    JoinWithin,
    WaitAfter,
    PauseBetween,
    PerDay,
    CopyRules,
    ResetRules,
    Port,
    /// The search's ways to a game's own recording and audio values and to Add a game.
    OwnValues,
    AddGame,
    /// The search's ways to the Export section: its presets, the Exports folder and "Open the
    /// folder"; the section draws its own rows (`super::super::export`).
    ExportPresets,
    ExportFolder,
    ExportReveal,
}

impl RowId {
    /// A row of the input overlay's default, which a game can have as a whole
    /// (`OverlaySettings::games`), not field by field.
    pub(crate) const fn is_overlay(self) -> bool {
        matches!(
            self,
            Self::OverlayOwn
                | Self::OverlayOn
                | Self::OverlayMouse
                | Self::OverlayKeys
                | Self::OverlayEdit
        )
    }

    /// The recording or audio field the row sets, which a game can have its own value of. "Quality
    /// by" and the rate under it are the two halves of one field.
    pub(crate) const fn game_field(self) -> Option<GameField> {
        Some(match self {
            Self::Codec => GameField::Codec,
            Self::FrameRate => GameField::FrameRate,
            Self::Resolution => GameField::Resolution,
            Self::QualityBy | Self::Bitrate => GameField::RateControl,
            Self::FullChroma => GameField::FullChroma,
            Self::KeepLast => GameField::ReplayBuffer,
            Self::StartWithGame => GameField::BufferWithGame,
            Self::KeepItIn => GameField::BufferStorage,
            Self::ClipLength => GameField::ClipLength,
            Self::ShortClipLength => GameField::ShortClipLength,
            Self::Record => GameField::Capture,
            Self::Cursor => GameField::Cursor,
            Self::SharpRegions => GameField::SharpRegions,
            Self::Input => GameField::Input,
            Self::InputKeys => GameField::InputKeys,
            Self::InputDepth => GameField::InputDepth,
            Self::OtherApps => GameField::SystemAudio,
            Self::Microphone => GameField::Microphone,
            Self::MicrophoneDevice => GameField::MicrophoneDevice,
            Self::AudioBitrate => GameField::AudioBitrate,
            _ => return None,
        })
    }

    /// The field whose messages show under the row.
    pub(crate) const fn field(self) -> Option<Field> {
        Some(match self {
            Self::Codec => Field::Codec,
            Self::FrameRate => Field::FrameRate,
            Self::Resolution => Field::Resolution,
            Self::QualityBy => Field::RateControl,
            Self::Bitrate => Field::Bitrate,
            Self::FullChroma => Field::FullChroma,
            Self::KeepLast => Field::ReplayBuffer,
            Self::StartWithGame => Field::BufferWithGame,
            Self::KeepItIn => Field::BufferStorage,
            Self::ClipLength => Field::ClipLength,
            Self::ShortClipLength => Field::ShortClipLength,
            Self::Record => Field::Capture,
            Self::Cursor => Field::Cursor,
            Self::SharpRegions => Field::SharpRegions,
            Self::Gpu => Field::Gpu,
            Self::Input => Field::Input,
            Self::InputKeys => Field::InputKeys,
            Self::InputDepth => Field::InputDepth,
            Self::OverlayOwn
            | Self::OverlayOn
            | Self::OverlayMouse
            | Self::OverlayKeys
            | Self::OverlayEdit => Field::Overlay,
            Self::OtherApps => Field::SystemAudio,
            Self::Microphone => Field::Microphone,
            Self::MicrophoneDevice => Field::MicrophoneDevice,
            Self::AudioBitrate => Field::AudioBitrate,
            Self::Key(action) => Field::Hotkey(action),
            Self::Folder => Field::ClipsFolder,
            Self::AutoBudget => Field::AutoClipBudget,
            Self::LongBudget => Field::RecordingBudget,
            Self::CleanUp => Field::MaxAge,
            Self::Places => Field::Addons,
            Self::StartWithWindows | Self::Pc(Pc::Start) => Field::StartWithWindows,
            Self::Language => Field::Language,
            Self::Theme => Field::Theme,
            Self::ClipSound => Field::ClipSound,
            Self::BestClipBig => Field::BestClipBig,
            Self::HoverPreview => Field::HoverPreview,
            Self::Sort => Field::LibrarySort,
            Self::GroupBy => Field::LibraryGroups,
            Self::MatchLine => Field::MatchLine,
            Self::TileSize => Field::TileSize,
            Self::Port => Field::GsiPort,
            Self::JoinWithin => Field::FightSpan,
            Self::WaitAfter => Field::Watch,
            Self::PauseBetween => Field::Cooldown,
            Self::PerDay => Field::DailyLimit,
            Self::Modes => Field::GameModes,
            Self::Targets | Self::CopyRules | Self::ResetRules => Field::GameRules,
            Self::GameSound
            | Self::MicTest
            | Self::FixedKey(_)
            | Self::OpenFolder
            | Self::KeptClips
            | Self::Move
            | Self::Pc(_)
            | Self::OwnLicence
            | Self::ThirdParty
            | Self::SetUp
            | Self::Translation(_)
            | Self::LogFiles
            | Self::SettingsFile
            | Self::Activity
            | Self::OwnValues
            | Self::AddGame
            | Self::ExportPresets
            | Self::ExportFolder
            | Self::ExportReveal => return None,
        })
    }
}
