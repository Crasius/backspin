//! Every path the app and the recorder keep data at (rule `desktop`, Data folders). A new file
//! gets its accessor here; no other code builds a data path.
//!
//! Three roots: the config folder (`%APPDATA%\Backspin`: settings, the detected games), the
//! local folder (`%LOCALAPPDATA%\Backspin`: UI state, logs, the library's catalogue, caches, the
//! crash-safe recording state, the fallback clips folder, each add-on's data folder) and the
//! clips folder
//! (`settings.storage.clips_folder`, else `Videos\Backspin`, one subfolder per game). The roots
//! come from the shell's known folders, not from environment variables, which a launcher may
//! leave out.
//!
//! Another Backspin beside the product has roots of its own (`Backspin-v2` for the profile `v2`,
//! [`bsp_model::profile`]).
//!
//! File accessors are pure; folder accessors that callers write into create the folder on
//! demand. Writers of files create their parent folders themselves ([`crate::atomic`]).
//!
//! # The fallback folder
//! When the clips folder cannot be written (its drive is gone, or the folder cannot be created),
//! a new clip goes to [`AppPaths::fallback_clips_dir`], `fallback-clips` in the local folder (our
//! own choice: the local folder sits on the system drive, which is there whenever Windows runs),
//! with the same game subfolders (`crate::library::new_clip_path_or_fallback`). Nothing moves a
//! clip out of it on its own, since only the user knows whether the drive comes back; the
//! library lists its clips while it holds any (`crate::library::scan`).
//!
//! # `OneDrive`
//! [`check_clips_folder`] refuses a clips folder inside `OneDrive`: Files On-Demand can replace a
//! file's local copy with an online placeholder, which breaks a clip the recorder writes or the
//! player reads. The check is pure and goes by name: a path part named `OneDrive` (the personal
//! folder) or `OneDrive - <organisation>` (how `OneDrive` names a work or school account's folder
//! \[untested\]). A `OneDrive` folder the user renamed is not seen.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use bsp_i18n::{Text, text};
use bsp_model::addon::AddonId;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::profile;
use bsp_model::settings::StorageSettings;

use crate::library::catalogue::LAYOUT;
use crate::platform::{KnownFolder, known_folder, ssd_check};

/// The folder name under each root.
const APP_FOLDER: &str = "Backspin";
/// The fallback clips folder under the local folder (module doc, The fallback folder).
const FALLBACK_FOLDER: &str = "fallback-clips";
/// The replay buffer's ring files under the local folder.
const REPLAY_BUFFER_FOLDER: &str = "replay-buffer";
/// The add-ons' data folders under the local folder.
const ADDONS_FOLDER: &str = "addons";

/// Where Backspin lies unless the user chose another folder in its setup:
/// `%LOCALAPPDATA%\Programs\Backspin`, where per-user programs go.
pub fn default_install_dir() -> Option<PathBuf> {
    let local = known_folder(KnownFolder::LocalAppData).ok()?;
    Some(local.join("Programs").join(APP_FOLDER))
}

/// The data folders of one user (or one test).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    config: PathBuf,
    local: PathBuf,
    clips: PathBuf,
    /// The clips folder without the settings' override.
    default_clips: PathBuf,
}

impl AppPaths {
    /// Folders of the current user with the default clips folder; apply the settings with
    /// [`AppPaths::with_storage`] once they are loaded (they live in the config folder).
    ///
    /// A build for tests has no folders of the user's own Backspin: a test that asks for them
    /// without a profile once left its made-up clips in a real library, which uploaded them.
    pub fn for_user() -> io::Result<Self> {
        let profile = profile::profile();
        if cfg!(any(test, feature = "test-support")) && profile.is_none() {
            let why = format!("a test needs a profile of its own ({})", profile::VARIABLE);
            return Err(io::Error::other(why));
        }
        Self::of_profile(profile)
    }

    /// The folders of the profile `profile`, `None` for the product. A Backspin of another
    /// profile only reads them.
    pub fn of_profile(profile: Option<&str>) -> io::Result<Self> {
        let folder = profile::with(APP_FOLDER, profile);
        Ok(Self::new(
            known_folder(KnownFolder::RoamingAppData)?.join(&folder),
            known_folder(KnownFolder::LocalAppData)?.join(&folder),
            known_folder(KnownFolder::Videos)?.join(&folder),
        ))
    }

    /// Explicit folders: tests pass temp folders, so they never touch the user's data.
    pub fn new(config: PathBuf, local: PathBuf, clips: PathBuf) -> Self {
        Self { config, local, default_clips: clips.clone(), clips }
    }

    /// The paths with the clips folder from the settings: their absolute override, else the
    /// default. A relative override (a hand-edited file) is ignored.
    #[must_use]
    pub fn with_storage(mut self, storage: &StorageSettings) -> Self {
        self.clips = match &storage.clips_folder {
            Some(folder) if folder.is_absolute() => folder.clone(),
            _ => self.default_clips.clone(),
        };
        self
    }

    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    pub fn local_dir(&self) -> &Path {
        &self.local
    }

    pub fn clips_dir(&self) -> &Path {
        &self.clips
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// The games the recorder found without a profile and remembers, with their Record switch
    /// ([`crate::games_file`]). The recorder is its only writer.
    pub fn detected_games_file(&self) -> PathBuf {
        self.config.join("games.json")
    }

    /// What the recorder's codec test found per graphics card . The recorder is its only reader and
    /// writer.
    pub fn tested_codecs_file(&self) -> PathBuf {
        self.local.join("codecs.json")
    }

    /// What the encoder of each graphics card said it encodes. The recorder is its only reader and
    /// writer.
    pub fn encoders_file(&self) -> PathBuf {
        self.local.join("encoders.json")
    }

    /// The user's own pictures of games ([`crate::game_picture`]): the user's own
    /// choice, kept with the settings. Nothing is created.
    pub fn game_pictures_dir(&self) -> PathBuf {
        self.config.join("game-pictures")
    }

    /// The user's own picture of `game` ([`crate::game_picture`]): a JPEG named like the game's
    /// clips folder.
    pub fn game_picture_file(&self, game: &GameId) -> PathBuf {
        self.game_pictures_dir().join(format!("{}.jpg", game_folder_name(game)))
    }

    /// The user's own pictures in the looks for a game and for all games ([`crate::library::films::shelf`]), kept
    /// with the settings that name them. Nothing is created.
    pub fn look_pictures_dir(&self) -> PathBuf {
        self.config.join("overlay-pictures")
    }

    /// The program file of each game the user added by it ([`crate::game_picture`], Programs):
    /// the app is its only writer.
    pub fn game_programs_file(&self) -> PathBuf {
        self.config.join("game-programs.json")
    }

    /// The app's window, panel, filter and zoom state (rule `ui`, Owner preferences).
    pub fn ui_state_file(&self) -> PathBuf {
        self.local.join("ui-state.json")
    }

    /// The move of clips between storages while there is one ([`crate::library::clip_move::order`]).
    /// The add-on host is its only writer.
    pub fn clip_move_file(&self) -> PathBuf {
        self.local.join("clip-move.json")
    }

    /// The library's catalogue ([`crate::library::catalogue`]), which every program of Backspin
    /// writes. A layout of its tables has a file of its own.
    pub fn catalogue_file(&self) -> PathBuf {
        self.local.join(format!("library-{LAYOUT}.db"))
    }

    /// The long recording `id` while it runs, so a crash leaves a record of what to finalise (PL-08).
    pub fn recording_state_file(&self, id: ClipId) -> PathBuf {
        self.local.join(format!("recording-state-{id}.json"))
    }

    /// The clip `id` while the recorder writes it, so one that a crash cuts off before its sidecar is a
    /// clip at the next start.
    pub fn clip_state_file(&self, id: ClipId) -> PathBuf {
        self.local.join(format!("clip-state-{id}.json"))
    }

    /// Whether a file called `name` in [`Self::local_dir`] is one of these two, or the
    /// `recording-state.json` that every recording had up to 0.7.3.
    pub fn is_state_file(name: &str) -> bool {
        let is_of_a_kind =
            |own: &str| ["recording-state", "clip-state"].iter().any(|kind| own.starts_with(kind));
        name.strip_suffix(".json").is_some_and(is_of_a_kind)
    }

    /// The clips no add-on had heard of when the recorder ended, by their ids. The recorder is its
    /// only reader and writer.
    pub fn untold_clips_file(&self) -> PathBuf {
        self.local.join("untold-clips.json")
    }

    /// The log folder, created on demand.
    pub fn logs_dir(&self) -> io::Result<PathBuf> {
        created(self.local.join("logs"))
    }

    /// The game watcher's shadow log of its evidence, under the log folder; not created
    /// here: the log creates it with its first line.
    pub fn discovery_logs_dir(&self) -> PathBuf {
        self.local.join("logs").join("discovery")
    }

    /// The thumbnail cache, created on demand ([`crate::cache`]).
    pub fn thumbs_dir(&self) -> io::Result<PathBuf> {
        created(self.local.join("cache").join("thumbs"))
    }

    /// The timeline strip cache, created on demand ([`crate::cache`]).
    pub fn strips_dir(&self) -> io::Result<PathBuf> {
        created(self.local.join("cache").join("strips"))
    }

    /// The strips kept for clips whose video left this PC, created on demand
    /// ([`crate::library::strip`]). It is no cache: nothing evicts them.
    pub fn kept_strips_dir(&self) -> io::Result<PathBuf> {
        created(self.local.join("kept-strips"))
    }

    /// The clips subfolder of a game, created on demand.
    pub fn game_dir(&self, game: &GameId) -> io::Result<PathBuf> {
        created(self.clips.join(game_folder_name(game)))
    }

    /// The folder new clips go to while the clips folder cannot be written (module doc, The
    /// fallback folder).
    pub fn fallback_clips_dir(&self) -> PathBuf {
        self.local.join(FALLBACK_FOLDER)
    }

    /// The fallback folder's subfolder of a game, created on demand.
    pub fn fallback_game_dir(&self, game: &GameId) -> io::Result<PathBuf> {
        created(self.fallback_clips_dir().join(game_folder_name(game)))
    }

    /// The token of the push integrations: one for every Game State Integration the user
    /// installed (Counter-Strike 2, Dota 2). The recorder checks each payload against it, and the
    /// same token goes into each game's config file. Local, never synced, never logged.
    pub fn gsi_token_file(&self) -> PathBuf {
        self.local.join("gsi-token.txt")
    }

    /// The folder of the replay buffer's ring files in SSD mode. It holds nothing else,
    /// so the recorder removes every file in it that is not open when a session starts: the
    /// leftover of a session that ended without closing its file (a power loss).
    pub fn replay_buffer_dir(&self) -> PathBuf {
        self.local.join(REPLAY_BUFFER_FOLDER)
    }

    /// The ring file of recording session `session` of this process, its folder created on
    /// demand. A name per process and session, since a clip writer may still read the previous
    /// session's file when the next one starts.
    pub fn replay_buffer_file(&self, session: u64) -> io::Result<PathBuf> {
        let name = format!("ring-{}-{session}.bin", std::process::id());
        Ok(created(self.replay_buffer_dir())?.join(name))
    }

    /// The data folder of the add-on `id`: `addons\<id>` in the local folder. The add-on
    /// alone writes in it and names what is inside (its settings, journals, caches); the base
    /// never reads it. Nothing is created.
    pub fn addon_dir(&self, id: &AddonId) -> PathBuf {
        self.local.join(ADDONS_FOLDER).join(id.as_str())
    }

    /// The packages the user installed ([`crate::packages`]), one folder each. Nothing is created.
    pub fn user_packages_dir(&self) -> PathBuf {
        self.local.join(ADDONS_FOLDER)
    }

    /// What the user chose about the add-ons ([`crate::packages::Choices`]).
    pub fn addon_choices_file(&self) -> PathBuf {
        self.config.join("addons.json")
    }

    /// The settings of the add-on `id`, for all games and per game, which the add-on host writes.
    pub fn addon_settings_file(&self, id: &str) -> PathBuf {
        self.config.join("addon-settings").join(format!("{id}.json"))
    }

    /// What the add-on host keeps for the add-on `id`: its saved values and pictures.
    pub fn addon_data_dir(&self, id: &str) -> PathBuf {
        self.local.join("addon-data").join(id)
    }

    /// A picture the add-on `id` kept (`Picture::Kept(name)`); the add-on host writes it, whole.
    pub fn kept_picture_file(&self, id: &str, name: &str) -> PathBuf {
        self.addon_data_dir(id).join("pictures").join(crate::packages::file_name(name))
    }

    /// What the add-ons' views showed last, a cache of the app (`bsp-app`, `host::line::kept`).
    pub fn addon_views_dir(&self) -> PathBuf {
        self.local.join("cache").join("addon-views")
    }

    /// The files of videos on their way for add-ons; the add-on host empties it at its start.
    pub fn studio_dir(&self) -> PathBuf {
        self.local.join("cache").join("studio")
    }

    /// The modules of add-ons compiled on this PC; a cache of the add-on host.
    pub fn compiled_addons_dir(&self) -> PathBuf {
        self.local.join("cache").join("addon-code")
    }

    /// `Ok` when the replay buffer's ring file would live on an SSD, so SSD mode may be offered
    /// and used: no seek penalty, on a bus that is not USB, SD or MMC. An
    /// [`io::ErrorKind::Unsupported`] error says why the drive is not one; any other error means
    /// the drive did not answer, which counts as not an SSD.
    pub fn check_replay_buffer_drive(&self) -> io::Result<()> {
        ssd_check(&self.replay_buffer_dir())
    }

    /// The kind and size of that drive (`crate::disk`).
    pub fn replay_buffer_disk(&self) -> io::Result<crate::Disk> {
        crate::disk(&self.replay_buffer_dir())
    }
}

fn created(dir: PathBuf) -> io::Result<PathBuf> {
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A clips folder inside `OneDrive` (module doc, `OneDrive`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsideOneDrive;

impl InsideOneDrive {
    /// The refusal in the user's words, beside the folder field.
    pub const MESSAGE: Text = text!("folder.onedrive");
}

/// Refuses a clips folder inside `OneDrive` (module doc, `OneDrive`); the folder picker's check.
pub fn check_clips_folder(folder: &Path) -> Result<(), InsideOneDrive> {
    let in_onedrive = folder.components().any(|part| match part {
        Component::Normal(name) => is_onedrive_name(&name.to_string_lossy()),
        _ => false,
    });
    if in_onedrive { Err(InsideOneDrive) } else { Ok(()) }
}

/// `OneDrive`, or `OneDrive - <organisation>`, in any case.
fn is_onedrive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "onedrive" || lower.starts_with("onedrive - ")
}

/// The folder name of a game. Ids are slugs, but one read from a sidecar or a message could hold
/// anything, so every character outside `a-z0-9-_` becomes `_` (no `..`, no separators), and
/// Windows device names get a leading `_`.
pub(crate) fn game_folder_name(game: &GameId) -> String {
    let mut name: String = game
        .as_str()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if name.is_empty() {
        name.push_str("unknown");
    }
    if is_device_name(&name) {
        name.insert(0, '_');
    }
    name
}

/// `CON`, `NUL`, `COM1` and the others Windows reserves in every folder, compared without case.
pub(crate) fn is_device_name(stem: &str) -> bool {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let lower = stem.to_ascii_lowercase();
    if RESERVED.contains(&lower.as_str()) {
        return true;
    }
    let numbered = lower.strip_prefix("com").or_else(|| lower.strip_prefix("lpt"));
    numbered.is_some_and(|n| n.len() == 1 && n.chars().all(|c| matches!(c, '1'..='9')))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> AppPaths {
        AppPaths::new(PathBuf::from(r"C:\cfg"), PathBuf::from(r"C:\local"), PathBuf::from(r"C:\v"))
    }

    #[test]
    fn a_test_never_gets_the_folders_of_the_users_own_backspin() {
        assert_eq!(AppPaths::for_user().is_ok(), profile::profile().is_some());
    }

    #[test]
    fn game_ids_from_outside_cannot_leave_the_clips_folder() {
        for (id, folder) in [
            ("cs2", "cs2"),
            ("the-finals", "the-finals"),
            (r"..\..\Windows", "______Windows"),
            ("a/b", "a_b"),
            ("", "unknown"),
            ("CON", "_CON"),
            ("com3", "_com3"),
            ("com10", "com10"),
        ] {
            assert_eq!(game_folder_name(&GameId::new(id)), folder, "{id:?}");
        }
    }

    #[test]
    fn the_clips_folder_follows_an_absolute_override_and_falls_back() {
        let mut storage = StorageSettings {
            clips_folder: Some(PathBuf::from(r"D:\Clips")),
            ..StorageSettings::default()
        };
        let moved = paths().with_storage(&storage);
        assert_eq!(moved.clips_dir(), Path::new(r"D:\Clips"));
        storage.clips_folder = Some(PathBuf::from(r"relative\clips"));
        assert_eq!(moved.clone().with_storage(&storage).clips_dir(), Path::new(r"C:\v"));
        storage.clips_folder = None;
        assert_eq!(moved.with_storage(&storage).clips_dir(), Path::new(r"C:\v"));
    }

    #[test]
    fn a_clips_folder_inside_onedrive_is_refused() {
        for (folder, refused) in [
            (r"C:\Users\me\OneDrive\Videos\Clips", true),
            (r"C:\Users\me\onedrive\Clips", true),
            (r"C:\Users\me\OneDrive - Contoso\Clips", true),
            (r"D:\OneDrive", true),
            (r"D:\Clips", false),
            (r"D:\OneDriveBackup\Clips", false),
            (r"D:\Clips\Not OneDrive", false),
        ] {
            let found = check_clips_folder(Path::new(folder));
            assert_eq!(found, if refused { Err(InsideOneDrive) } else { Ok(()) }, "{folder}");
        }
    }

    #[test]
    fn user_folders_resolve_to_absolute_backspin_folders() {
        for (profile, folder) in [(None, "Backspin"), (Some("v2"), "Backspin-v2")] {
            let user = AppPaths::of_profile(profile).unwrap();
            for dir in [user.config_dir(), user.local_dir(), user.clips_dir()] {
                assert!(dir.is_absolute() && dir.ends_with(folder), "{}", dir.display());
            }
            assert_ne!(user.config_dir(), user.local_dir());
        }
    }
}
