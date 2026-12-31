//! The settings: eight pages beside the app's settings sidebar, [`Page`]:
//!
//! - **Recording**: Video (codec, frame rate, resolution, quality by bitrate or constant
//!   quality), Replay buffer (keep the last, start with the game, the clip lengths, and on
//!   an SSD whether it keeps its blocks in RAM or on the SSD, module `drive`) and Capture (what
//!   is recorded, the cursor, the graphics card).
//! - **Audio**: the tracks (game sound, other apps, microphone and its device, the microphone's
//!   level from the recorder's meter) and the audio bitrate.
//! - **Keys**: the hotkeys, and the app's fixed keys for reference.
//! - **Games**: the gallery of the games with auto clips, the game that runs and the games the user
//!   added, and each game's page: its auto clips (its targets with their seconds, its match modes,
//!   how one fight becomes one clip, detection) and its own Recording and Audio values.
//! - **Storage**: the clips folder with its drive's free space (module `free`), the space auto
//!   clips and long recordings may take, the clean-up of old auto clips, and, while a place off
//!   this PC that keeps clips is installed, which one gets copies ([`Place`]).
//! - **Export**: the export presets the Export menus offer, in their order, each with its limit,
//!   picture, frame rate and the rest under More, the table of what four clip lengths become, and
//!   the Exports folder with "Open the folder" (`ui::export`, module `export_folder`).
//! - **General**: the app (start with Windows, theme, the sound on save), the library (the best
//!   clip big, the preview on hover, the order, the tile size).
//! - **About**, the last page: the app's mark, name and version, the build line and the publisher
//!   with a link to its site ([`Action::OpenLink`]), then Licences (Backspin's own licence and the
//!   third-party software, in a searchable dialog, module `about`) and For bug reports (log files,
//!   the settings file, the activity log) and Community translations (who contributed a language).
//!
//! Every word lives in the crate's `locales`; a switch of the language shows at once (module
//! `page::language`).
//!
//! Every row comes from one table (module `ui::table`) that the pages draw and the sidebar's
//! search filters, so a search finds a row with the words its page shows.
//!
//! [`SettingsPage`] holds the state of all of them; the app shell calls [`SettingsPage::show`]
//! with the page its sidebar chose (and the search's words) for every frame a page is visible
//! and [`SettingsPage::poll`] for every other frame. [`SettingsPage::open`] scrolls the group
//! of a section into view and names the page the shell opens for it; [`SettingsPage::finds`]
//! names the pages the search finds rows on, for the sidebar.
//!
//! # The page model
//! The page edits a working copy of the user's `Settings`. A committed change (a switch, a choice,
//! a key, an entered field, a slider step) runs through `Settings::normalized` at once, so the view
//! shows what the file will hold: a shorter replay buffer pulls the clip lengths down with it, as
//! the recorder would. The page then saves the copy through `bsp_store::settings_file::save` on a
//! background worker and, once the file is on disk, sends `Command::ReloadSettings`; the recorder
//! reads the file and applies it, and writes or removes the integration file of each push game
//! (Counter-Strike 2, Dota 2) whose auto clips the user switched then (there is no command of its
//! own). Switches, choices and fields save at once; a slider saves [`SAVE_DELAY`] after its last
//! step or when its drag ends, so a drag writes the file once. One write runs at a time, and a
//! change during it saves again afterwards. A write that fails keeps the user's values on screen
//! with the reason and a Try again button under the control (UW-06: the retry writes what is shown,
//! not a copy).
//!
//! A game's page edits the game's own auto clip rules (`logic::rules`): the settings keep what
//! differs from the values the game ships with (`AutoClipSettings::edit`), and no rule set of
//! all games stands between a game and those.
//!
//! # A game's own recording and audio values
//! A game's page shows the Recording and Audio pages' rows bound to the game (`ui::bind`,
//! `Settings::for_game`): a row follows the defaults until the user changes it there, which makes
//! that field the game's own (`PerGameSettings::set`); Reset makes it follow again, and "Use the
//! defaults again" takes the game's entry with all its own values away. Where the replay buffer is
//! kept has no row per game: it is a choice per drive.
//!
//! While games run (the recorder's status), a changed row says what the change does to them
//! (`bsp_model::settings::ChangeClass`): on a running game's page, and on the Recording and Audio
//! pages when a running game follows the changed default. There is one saving model for all of
//! these pages, the one above, with one exception (`logic::live`): a change that restarts the
//! replay buffer of a running game, the one in front or a parked one, is not saved until the user
//! presses Apply in the bar under the page, which says what is lost; Undo takes it back, and the
//! games that stop end the wait.
//!
//! # Failures under their controls
//! A message sits under the row of the control it concerns ([`logic::fields`] has the order):
//! values the page refuses (a hotkey another action holds, a typing key alone, a port below
//! 1024, a relative folder); a failed write; `CommandFailed` for `ReloadSettings`, which names
//! no value, so it goes on the control changed last; what the settings and the recorder's lists
//! say together (two actions on one key in a hand-edited file, a microphone or GPU that is gone);
//! and the health issues of the recorder's last status (`GsiPortInUse` under the integration
//! port, `HotkeyTaken` under its action, a lost microphone, a full drive). Every message names
//! its fix, and most carry a button that applies it.
//!
//! # The microphone meter
//! While Audio shows, the page asks the recorder to measure the chosen microphone every
//! [`METER_RENEWAL`] seconds (`Command::MeterMicrophone`, a 3 s lease); the levels it sends
//! (`Notice::MicLevel`) fill "Test your microphone". Leaving the page stops the asks, and the
//! recorder closes the microphone when the lease runs out.
//!
//! # Detected games
//! The games the recorder found without a profile are not settings: every such game records, and
//! its Record switch lives in the recorder's tray menu while it runs. The recorder owns their file,
//! `games.json`. The page reads it at start (`bsp_store::games_file::read`) and then keeps the
//! recorder's list (`Notice::DetectedGames`): the gallery names the detected game that runs and the
//! ones the user added by it, Add a game offers the others (`logic::games`), and the shell names a
//! detected game in its title row by it ([`SettingsPage::detected_games`]).
//!
//! # Add a game
//! The gallery's last tile opens a dialog (`ui::games::add`). Its first card lists the programs
//! that draw with the GPU right now (`Command::ListRunningPrograms`, measured by the recorder); Add
//! sends that program's path as a picked file does. A game the recorder has seen gets its entry at
//! once (`PerGameSettings::add`) and its page opens. A program file the user picks goes to the
//! recorder (`Command::AddGame`), which alone knows which game a program is: its
//! `Notice::GameAdded` gives the game its entry and opens its page, its `Notice::CommandFailed`
//! shows in the dialog in the recorder's words. Without a recorder the dialog says so and asks the
//! shell to start it ([`Action::StartRecorder`]).
//!
//! # The activity log
//! Background events go to the log, never to a toast (UW-02); About's Activity row opens it in a
//! dialog (`ui::about::activity`): a failed write, a recorder that is not running, every `CommandFailed`, new health issues, a
//! damaged settings file at start. It holds the last [`ACTIVITY_BOUND`] entries; the oldest go
//! first and the copied text counts them.
//!
//! # What the shell provides
//! - [`Setup`]: the data folders, the loaded settings, a clock, the background workers, the
//!   folder picker, the program picker, the Steam folder, the build's time, the drive's free
//!   space ([`FreeSpace`]) and whether the replay buffer's is an SSD ([`DriveCheck`]).
//! - A [`RecorderLink`] in `show` and `poll` (`bsp_ipc::IpcClient`, `Option<IpcClient>`). The
//!   page sends `ListAudioDevices`, `ListGpus`, `ListDetectedGames` and `ListIntegrations` once
//!   (again after [`SettingsPage::request_lists`]), `ReloadSettings` after every write,
//!   `MeterMicrophone` while Audio shows, and for Add a game `ListDetectedGames` and
//!   `ListRunningPrograms` when its dialog opens (`ListRunningPrograms` again on its Refresh and
//!   after [`SettingsPage::request_lists`] while it stands) and `AddGame` with a picked or a
//!   running program.
//! - Every recorder notice through [`SettingsPage::on_notice`], and [`SettingsPage::recorder_gone`]
//!   when the link drops. A game's integration status, its detector profile's state included, comes
//!   only with `Notice::Integrations`.
//! - What the clips use ([`SettingsPage::set_usage`]), and the library's clips
//!   ([`SettingsPage::set_clips`]), whose frames the overlay page decodes through the
//!   [`Frames`] of its [`Setup`]; it keeps [`SettingsPage::backdrops`] in its UI state.
//! - The places off this PC that keep copies of the clips ([`SettingsPage::set_places`]), each with
//!   its state in words; the shell switches, opens and starts them ([`Action::Place`]). Moving
//!   the clips of one away is the shell's, on that add-on's page: the search leads there
//!   ([`SettingsPage::finds_move`], [`Action::MoveClips`]).
//! - The app's quick settings open a game's page ([`quick::open_game`]) or Add a game
//!   ([`quick::open_add_game`]) from outside, show a game's picture ([`quick::game_art`]) and
//!   choose the microphone ([`quick::set_microphone`]).
//! - It carries out the [`Action`] `show` returns (open a folder, show a file, open a page, start
//!   the recorder) and applies the window theme itself only at start; the page switches it when the
//!   user picks another.
#![forbid(unsafe_code)]

bsp_i18n::catalog!("en", "de", "es");

mod about;
mod activity;
mod drive;
mod export_folder;
mod free;
mod game_settings;
mod language;
mod link;
pub mod logic;
mod page;
mod save;
#[cfg(test)]
mod tests;
mod texts;
mod ui;

pub use about::{About, Build, Channel, asks_for_tips};
pub use activity::{ACTIVITY_BOUND, ActivityLog, Entry as ActivityEntry, Level};
pub use drive::DriveCheck;
pub use free::{FreeSpace, REREAD};
pub use link::RecorderLink;
pub use logic::backdrop::{Backdrops, LibraryClip};
pub use logic::fields::{Field, FieldMessage, Fix, Remedy, Tone};
pub use page::encoder::{CodecTest, codec_test, recommended};
pub use page::{Action, METER_RENEWAL, Page, SCREEN, Section, SettingsPage, Setup, quick};
pub use page::{Added, AddonKey, GamePart, Looks};
pub use page::{Place, PlaceAsked, PlaceFix, PlaceState, PlaceTone, Standing};
pub use save::SAVE_DELAY;
pub use ui::art::GamePicture;
pub use ui::bind::backdrop::Frames;
pub use ui::bind::overlay::open_overlay;
pub use ui::bind::overlay::pictures::tidy_pictures;
pub use ui::bind::setup::SetupPage;
pub use ui::export::open_export;
pub use ui::game::{Tab as GameTab, part_head};
