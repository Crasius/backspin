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

use bsp_model::settings::HotkeyAction;

use crate::page::{Page, Section, SettingsPage, encoder};

/// A label or a hint: fixed, or read from the page.
#[derive(Clone, Copy)]
pub(crate) enum Words {
    Fixed(&'static str),
    Of(fn(&SettingsPage) -> String),
}

impl Words {
    pub(crate) fn text(self, page: &SettingsPage) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Fixed(text) => std::borrow::Cow::Borrowed(text),
            Self::Of(read) => std::borrow::Cow::Owned(read(page)),
        }
    }
}

/// One row: its control, label and hint, and words the search also finds it by.
#[derive(Clone, Copy)]
pub(crate) struct RowDef {
    pub id: RowId,
    pub label: Words,
    pub hint: Option<Words>,
    pub also: &'static str,
}

/// One group: a title over a card, in a line of a page, left or right.
pub(crate) struct GroupDef {
    pub page: Page,
    pub line: usize,
    pub right: bool,
    pub title: &'static str,
    pub head: Option<Words>,
    pub rows: &'static [RowDef],
    /// The section an `OpenSettings` from elsewhere opens at this group.
    pub section: Option<Section>,
    /// The game page's rows: drawn per game (module doc). Export's rows are drawn by its own
    /// page too (`super::export`), so they are such groups as well: the search shows them with
    /// Open.
    pub per_game: bool,
}

const fn row(id: RowId, label: &'static str, hint: Option<&'static str>) -> RowDef {
    let hint = match hint {
        Some(hint) => Some(Words::Fixed(hint)),
        None => None,
    };
    RowDef { id, label: Words::Fixed(label), hint, also: "" }
}

const fn found(def: RowDef, also: &'static str) -> RowDef {
    RowDef { also, ..def }
}

const fn hinted(id: RowId, label: &'static str, hint: fn(&SettingsPage) -> String) -> RowDef {
    RowDef { id, label: Words::Fixed(label), hint: Some(Words::Of(hint)), also: "" }
}

/// The keys the app fixes (Keys, "In the app" and "Trim"): label and cap.
pub(crate) const FIXED_KEYS: [(&str, &str); 7] = [
    ("Play or pause", "Space"),
    ("Previous or next clip", "Left Right"),
    ("Previous or next moment", "J L"),
    ("Previous or next frame", ", ."),
    ("Set start or end", "I O"),
    ("Save", "Enter"),
    ("Favourite", "F"),
];

const fn fixed(index: usize) -> RowDef {
    RowDef {
        id: RowId::FixedKey(index),
        label: Words::Fixed(FIXED_KEYS[index].0),
        hint: None,
        also: "",
    }
}

/// Every group of every page, in the pages' order (module doc).
pub(crate) const GROUPS: &[GroupDef] = &[
    GroupDef {
        page: Page::Recording,
        line: 0,
        right: false,
        title: "Video",
        head: None,
        rows: &[
            found(
                row(
                    RowId::Codec,
                    "Codec",
                    Some("AV1 makes the smallest files. H.264 plays everywhere."),
                ),
                "av1 hevc h.265 h.264 encoder",
            ),
            found(row(RowId::FrameRate, "Frame rate", None), "fps"),
            row(RowId::Resolution, "Resolution", Some("Or scale to 1080p, 1440p or 2160p.")),
            found(
                row(RowId::QualityBy, "Quality", None),
                "balanced near lossless preset bitrate constant quality level",
            ),
            RowDef {
                id: RowId::Bitrate,
                label: Words::Of(|page| page.rate_words().0.to_owned()),
                hint: Some(Words::Of(|page| page.rate_words().1.to_owned())),
                also: "mbps quality level size per hour gb",
            },
            row(RowId::Hdr, "HDR", Some("Off: HDR games are saved as SDR.")),
            found(
                row(
                    RowId::FullChroma,
                    "4:4:4 colour",
                    Some("Sharper coloured text. Plays in Backspin and in few other players."),
                ),
                "chroma 444 full colour subsampling text sharp",
            ),
        ],
        section: Some(Section::Recording),
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 0,
        right: true,
        title: "Replay buffer",
        head: Some(Words::Fixed(
            "Always keeps the last minutes, so you can save after it happened.",
        )),
        rows: &[
            row(RowId::KeepLast, "Keep the last", Some("15 seconds to 20 minutes.")),
            hinted(RowId::StartWithGame, "Start with the game", |page| {
                page.texts.buffer_key.clone()
            }),
            row(RowId::ClipLength, "Clip length", None),
            row(RowId::ShortClipLength, "Short clip length", None),
            found(
                row(RowId::KeepItIn, "Keep it in", Some("SSD leaves the RAM to the game.")),
                "storage memory ssd nvme drive disk",
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 1,
        right: false,
        title: "Capture",
        head: None,
        rows: &[
            found(row(RowId::Record, "Record", None), "game window whole monitor screen"),
            row(RowId::Cursor, "Mouse cursor", None),
            found(
                hinted(RowId::Gpu, "Graphics card", encoder::backend_words),
                "gpu encoder nvenc amf onevpl",
            ),
            found(
                row(
                    RowId::SharpRegions,
                    "Sharper regions",
                    Some("More of the bitrate for parts of the picture."),
                ),
                "crosshair hud region quality sharp",
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 1,
        right: true,
        title: "Input",
        head: None,
        rows: &[
            found(
                row(
                    RowId::Input,
                    "Record input",
                    Some("Your mouse movement and key presses, beside each clip."),
                ),
                "mouse keys keyboard keystrokes overlay",
            ),
            found(
                row(
                    RowId::InputKeys,
                    "Keys to record",
                    Some("Only while the game is in front, and never while you type."),
                ),
                "keyboard capture set",
            ),
            found(
                hinted(RowId::InputDepth, "Record press depth", |page| page.keyboards.line()),
                "analog keyboard hall effect wooting razer",
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Recording,
        line: 2,
        right: false,
        title: "Input overlay",
        head: Some(Words::Fixed(
            "The default for all games. A game or a clip with a look of its own keeps it.",
        )),
        rows: &[
            row(RowId::OverlayOwn, "Own look for this game", None),
            found(
                row(RowId::OverlayOn, "Show on clips", Some("T switches it for one clip.")),
                "mouse keys keyboard trail",
            ),
            found(row(RowId::OverlayMouse, "Mouse", None), "look plate ink heat trail"),
            found(row(RowId::OverlayKeys, "Keys", None), "look fill edge rail caps keyboard"),
            found(
                row(RowId::OverlayEdit, "Overlay editor", None),
                "edit overlay arrange move size layout caps position",
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Audio,
        line: 0,
        right: false,
        title: "Tracks",
        head: Some(Words::Fixed("Each one is its own track, so you can mute it later.")),
        rows: &[
            row(RowId::GameSound, "Game sound", Some("Always recorded.")),
            found(
                row(
                    RowId::OtherApps,
                    "Other apps",
                    Some("Voice chat, music, everything else the PC plays."),
                ),
                "discord system",
            ),
            found(row(RowId::Microphone, "Microphone", None), "mic voice"),
            found(row(RowId::MicrophoneDevice, "Microphone device", None), "mic headset"),
            found(
                row(RowId::MicTest, "Test your microphone", Some("Speak to see the level.")),
                "mic meter",
            ),
        ],
        section: Some(Section::Audio),
        per_game: false,
    },
    GroupDef {
        page: Page::Audio,
        line: 0,
        right: true,
        title: "Quality",
        head: Some(Words::Fixed("Applies to every track.")),
        rows: &[found(row(RowId::AudioBitrate, "Audio bitrate", None), "kbps")],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 0,
        right: false,
        title: "Clips",
        head: Some(Words::Fixed("Click a key, then press the new one. Esc removes it.")),
        rows: &[
            found(
                hinted(RowId::Key(HotkeyAction::SaveClip), "Save clip", |page| {
                    page.texts.save_hint.clone()
                }),
                "hotkey",
            ),
            found(
                hinted(RowId::Key(HotkeyAction::SaveShortClip), "Save short clip", |page| {
                    page.texts.short_hint.clone()
                }),
                "hotkey",
            ),
            found(
                row(
                    RowId::Key(HotkeyAction::Bookmark),
                    "Bookmark",
                    Some("Marks the moment in a long recording."),
                ),
                "hotkey",
            ),
        ],
        section: Some(Section::Hotkeys),
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 0,
        right: true,
        title: "Recording",
        head: Some(Words::Fixed("Work while the game runs.")),
        rows: &[
            found(
                row(RowId::Key(HotkeyAction::ToggleRecording), "Start or stop recording", None),
                "hotkey",
            ),
            found(
                row(RowId::Key(HotkeyAction::ToggleReplayBuffer), "Replay buffer on or off", None),
                "hotkey",
            ),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 1,
        right: false,
        title: "In the app",
        head: Some(Words::Fixed("Fixed keys for the clip viewer and trim.")),
        rows: &[fixed(0), fixed(1), fixed(2), fixed(3)],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Keys,
        line: 1,
        right: true,
        title: "Trim",
        head: None,
        rows: &[fixed(4), fixed(5), fixed(6)],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 0,
        right: false,
        title: "Clips folder",
        head: Some(Words::Of(|page| page.free.words(page.paths.clips_dir()))),
        rows: &[
            RowDef {
                id: RowId::Folder,
                label: Words::Of(|page| page.texts.folder.clone()),
                hint: None,
                also: "clips folder change",
            },
            found(row(RowId::OpenFolder, "Open in Explorer", None), "clips folder"),
        ],
        section: Some(Section::Storage),
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 0,
        right: true,
        title: "Space",
        head: Some(Words::Fixed("When a limit is reached, the oldest ones go first.")),
        rows: &[
            found(row(RowId::AutoBudget, "Auto clips up to", None), "budget disk"),
            found(row(RowId::LongBudget, "Long recordings up to", None), "budget disk"),
            row(RowId::KeptClips, "Saved and favourite clips", None),
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 1,
        right: false,
        title: "Clean up",
        head: None,
        rows: &[found(
            row(RowId::CleanUp, "Delete old auto clips permanently", Some("Also long recordings.")),
            "delete age days",
        )],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 1,
        right: true,
        title: "Where clips go",
        head: None,
        rows: &[found(
            row(RowId::Places, "Copies off this PC", None),
            "cloud upload backup online network share nas s3",
        )],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::Storage,
        line: 2,
        right: false,
        title: "Move clips",
        head: None,
        rows: &[found(
            row(RowId::Move, "Move clips", None),
            "migrate transfer copy storage place cloud network share nas s3",
        )],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::General,
        line: 0,
        right: false,
        title: "App",
        head: None,
        rows: &[
            found(
                row(
                    RowId::StartWithWindows,
                    "Start with Windows",
                    Some("Starts in the tray, ready to record."),
                ),
                "startup",
            ),
            found(row(RowId::Theme, "Theme", None), "dark light"),
            row(
                RowId::ClipSound,
                "Sound when a clip is saved",
                Some("The only feedback while you play."),
            ),
        ],
        section: Some(Section::General),
        per_game: false,
    },
    GroupDef {
        page: Page::General,
        line: 0,
        right: true,
        title: "Library",
        head: None,
        rows: &[
            row(RowId::BestClipBig, "Show the best clip of each day big", None),
            found(
                row(
                    RowId::HoverPreview,
                    "Preview on hover",
                    Some("Moments plays only the kills, cut together."),
                ),
                "hover",
            ),
            found(row(RowId::Sort, "Sort", None), "newest oldest order"),
            found(
                row(RowId::GroupBy, "Group by", Some("Match needs an add-on that knows it.")),
                "day match group heading",
            ),
            found(
                row(
                    RowId::TileSize,
                    "Tile size",
                    Some("Ctrl+wheel over the clips changes it too."),
                ),
                "thumbnail thumbnails tiles zoom columns larger smaller",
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
        title: "Licences",
        head: None,
        rows: &[
            found(
                row(RowId::OwnLicence, "Backspin", Some(super::about::OWN_LICENCE)),
                "licence license copyright fsl functional source version build commit publisher northbyte",
            ),
            RowDef {
                id: RowId::ThirdParty,
                label: Words::Fixed("Third-party software"),
                hint: Some(Words::Of(super::about::third_party_hint)),
                also: "licences licenses notices open source packages crates",
            },
        ],
        section: None,
        per_game: false,
    },
    GroupDef {
        page: Page::About,
        line: 0,
        right: true,
        title: "For bug reports",
        head: None,
        rows: &[
            found(row(RowId::LogFiles, "Log files", None), "logs"),
            row(RowId::SettingsFile, "Settings file", None),
            found(
                row(RowId::Activity, "Activity", Some("What happened in the background.")),
                "log events errors",
            ),
        ],
        // The Activity row's dialog opens over it (`super::about::activity`).
        section: Some(Section::Activity),
        per_game: false,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: false,
        title: "Each game",
        head: None,
        rows: &[
            found(
                row(
                    RowId::OwnValues,
                    "Recording and audio per game",
                    Some("A game's own values over the defaults, on its page."),
                ),
                "own settings override",
            ),
            found(
                row(
                    RowId::AddGame,
                    "Add a game",
                    Some("For its own recording and audio settings."),
                ),
                "program file exe list",
            ),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: false,
        title: "Clip targets",
        head: Some(Words::Fixed("What makes a clip")),
        rows: &[
            found(
                row(
                    RowId::Targets,
                    "Clip targets",
                    Some("Each game's own, with the seconds before and after."),
                ),
                "auto clips before after seconds condition",
            ),
            found(row(RowId::CopyRules, "Copy rules from", None), "another game"),
            row(RowId::ResetRules, "Reset to defaults", None),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: "Match modes",
        head: Some(Words::Fixed("Auto clips only in these modes")),
        rows: &[found(
            row(
                RowId::Modes,
                "Match modes",
                Some("Counter-Strike 2's modes that make auto clips."),
            ),
            "competitive premier wingman casual deathmatch arms race retakes workshop",
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: "One clip per fight",
        head: None,
        rows: &[
            found(row(RowId::JoinWithin, "Join targets within", None), "fight length"),
            found(row(RowId::WaitAfter, "Wait after the last", None), "wait for more"),
            found(row(RowId::PauseBetween, "Pause between clips", None), "cooldown"),
            found(row(RowId::PerDay, "Auto clips per day", None), "daily limit budget"),
        ],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Games,
        line: 0,
        right: true,
        title: "Detection",
        head: Some(Words::Fixed("For every game")),
        rows: &[found(
            row(RowId::Port, "Integration port", Some("Where CS2 and Dota 2 send events.")),
            "gsi",
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Export,
        line: 0,
        right: false,
        title: "Presets",
        head: None,
        rows: &[found(
            row(
                RowId::ExportPresets,
                "Export presets",
                Some("What the Export menu offers, in its order."),
            ),
            "discord youtube compact share size bitrate mb picture frame rate codec sound              overlay new duplicate reset restore order",
        )],
        section: None,
        per_game: true,
    },
    GroupDef {
        page: Page::Export,
        line: 1,
        right: false,
        title: "When an export is done",
        head: None,
        rows: &[
            found(
                row(RowId::ExportFolder, "Exports folder", None),
                "export folder change open empty",
            ),
            found(
                row(
                    RowId::ExportReveal,
                    "Open the folder",
                    Some("With the new files selected. Never over a game."),
                ),
                "explorer export reveal show",
            ),
        ],
        section: None,
        per_game: true,
    },
];
