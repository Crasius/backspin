//! The page's vocabulary for the app shell: what it starts from ([`Setup`]), its pages and the
//! places inside them ([`Page`], [`Section`]) and what it asks the shell to do ([`Action`]).

use std::path::PathBuf;
use std::sync::Arc;

use bsp_i18n::{Text, text};
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::settings_file::SettingsLoad;
use ui_base::platform::{PickExe, PickFolder, PickPicture};
use ui_base::runtime::Spawner;

use super::addons::{MoveAsked, PlaceAsked};
use crate::drive::DriveCheck;
use crate::free::FreeSpace;
use crate::logic::backdrop::Backdrops;
use crate::playback::PlaybackProbe;
use crate::ui::bind::backdrop::Frames;

/// What the page starts from.
pub struct Setup {
    /// The data folders (`AppPaths::for_user` in the app, temp folders in tests); the page
    /// applies the clips folder of the settings itself.
    pub paths: AppPaths,
    /// `bsp_store::settings_file::load`; a note goes to the activity log.
    pub load: SettingsLoad,
    /// Stamps the activity log.
    pub clock: Arc<dyn Clock>,
    /// The app's `ui_base::runtime::Background` workers, for the writes and the games' pictures.
    pub spawner: Spawner,
    /// `ui_base::platform::utc_offset_minutes`, for the log's times.
    pub utc_offset_minutes: i32,
    /// Change's folder picker: `ui_base::platform::pick_folder` in the app, a fake in tests.
    pub pick_folder: PickFolder,
    /// Add a game's program picker: `ui_base::platform::pick_exe` in the app, a fake in tests.
    pub pick_exe: PickExe,
    /// A game's own picture's picker: `ui_base::platform::pick_picture` in the app, a fake in
    /// tests.
    pub pick_picture: PickPicture,
    /// The Steam client's folder (`bsp_store::steam::steam_folder`), whose pictures of a game the
    /// Games pages show; `None` shows each game by its name.
    pub steam: Option<PathBuf>,
    /// The running build, the app's licence and the third-party notices, for About.
    pub about: crate::About,
    /// Reads the free space of the clips folder's drive (`bsp_store::free_space` in the app).
    pub free_space: FreeSpace,
    /// Asks whether the replay buffer's drive is an SSD (`AppPaths::check_replay_buffer_drive` in
    /// the app).
    pub buffer_drive: DriveCheck,
    /// Asks the player's hardware decoder what it plays in 4:4:4
    /// (`ui_player::hardware::full_chroma` in the app, a fake in tests; `crate::playback`).
    pub playback: PlaybackProbe,
    /// The library's frame decoder, for the overlay page's backdrop (`crate::ui::bind::backdrop`):
    /// the library's picture source in the app, synthetic frames in tests.
    pub frames: Frames,
    /// The overlay page's backdrop of each scope as the app kept it (`crate::logic::backdrop`).
    pub backdrops: Backdrops,
}

/// The settings' eight pages, in the sidebar's order (About last).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Page {
    Recording,
    Audio,
    Keys,
    Games,
    Storage,
    Export,
    General,
    About,
}

impl Page {
    pub const ALL: [Self; 8] = [
        Self::Recording,
        Self::Audio,
        Self::Keys,
        Self::Games,
        Self::Storage,
        Self::Export,
        Self::General,
        Self::About,
    ];

    /// The page's title, its sidebar item and its accessible name.
    pub fn label(self) -> &'static str {
        self.title().get()
    }

    /// [`Self::label`] as the message it is.
    pub(crate) const fn title(self) -> Text {
        match self {
            Self::Recording => text!("page.recording"),
            Self::Audio => text!("page.audio"),
            Self::Keys => text!("page.keys"),
            Self::Games => text!("page.games"),
            Self::Storage => text!("page.storage"),
            Self::Export => text!("page.export"),
            Self::General => text!("page.general"),
            Self::About => text!("page.about"),
        }
    }
}

/// The places that `OpenSettings(section)` from other pages opens at: a page, scrolled to the group
/// that holds the section ([`Section::page`]); Activity opens the activity log over About.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Recording,
    Audio,
    Hotkeys,
    Games,
    Storage,
    General,
    Activity,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::Recording,
        Self::Audio,
        Self::Hotkeys,
        Self::Games,
        Self::Storage,
        Self::General,
        Self::Activity,
    ];

    /// The page that holds the section.
    pub const fn page(self) -> Page {
        match self {
            Self::Recording => Page::Recording,
            Self::Audio => Page::Audio,
            Self::Hotkeys => Page::Keys,
            Self::Games => Page::Games,
            Self::Storage => Page::Storage,
            Self::General => Page::General,
            Self::Activity => Page::About,
        }
    }
}

/// What the page asks the app shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open the folder in Explorer (`ui_base::platform::open_folder`).
    OpenFolder(PathBuf),
    /// Show the file selected in its folder (`ui_base::platform::show_in_folder`).
    ShowFile(PathBuf),
    /// Open this page and empty the search (a search result's Open).
    Open(Page),
    /// Start the recorder: Add a game needs it for a program file.
    StartRecorder,
    /// Open this web page in the default browser (`ui_base::platform::open_link`): About's
    /// publisher link. The app itself connects to nothing.
    OpenLink(&'static str),
    /// Open the support page in the default browser: the Games page's "Leave a tip". The shell
    /// holds its address, the one the settings sidebar's support link opens.
    OpenSupport,
    /// Storage's "Where clips go": a place was picked, or its line's button pressed.
    Place(PlaceAsked),
    /// Storage's "Move clips".
    Move(MoveAsked),
    /// General's "Colours": the look at this place of [`Looks::names`], or Backspin's own.
    Look(Option<usize>),
}

/// The looks add-ons bring, as the shell knows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub names: Vec<String>,
    /// The place of the one the app wears; `None` is Backspin's own.
    pub worn: Option<usize>,
}
