//! The GSI config files in the games' folders: the only files the app writes outside its own
//! folders, each the game's documented integration file, written only after the user pressed
//! Install for that game's integration and removed when they press Remove (rule `desktop`, Data
//! folders; rule `anticheat`, AC-04). One file per push game (`bsp_integration::GsiDef`), all
//! pointing at the one listener.
//!
//! - [`install`] writes `gamestate_integration_backspin.cfg` atomically (a temp file next to it,
//!   then a rename), without a byte-order mark, which the games refuse (Valve's GSI page). It asks
//!   for the components the game's tracker reads (`GsiDef::components`, listed per game in
//!   `docs/games.md`) with `buffer` 0 and `throttle` 0.1 s, so a change arrives within about
//!   0.1 s, and a 30 s `heartbeat`. The game reads it at its next start.
//! - **Folders.** The file goes into the game's config folder below its install folder
//!   (`GsiDef::config_dir`). That folder is the game's, so [`install`] creates nothing, with one
//!   exception a game's integration may need: Dota 2 reads `cfg\gamestate_integration`, which a
//!   fresh install lacks, so for a game with `config_dir_may_be_missing` it creates that last
//!   folder inside the game's existing `cfg`. [`uninstall`] removes our file and leaves the
//!   folder, and only when the file carries our token: one written for another data folder (a
//!   second installation, a test's scratch folder) stays where it is.
//! - [`find_config_dir`] looks in the game's install folders in Valve's order (module
//!   `crate::steam_library`) for `<install folder>/<config folder>`, and takes the first that
//!   exists, or for a folder the game may lack the first whose parent exists.
//! - [`new_token`] makes the `auth` token: 32 hex digits from the system RNG. All files carry the
//!   same token, so the listener checks one.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use bsp_integration::{Game, GsiDef};

use crate::platform;
use crate::steam_library::{self, read_small};
use crate::vdf::{self, Vdf};

/// The file name; the games load every `gamestate_integration_*.cfg` in their config folder.
pub const CONFIG_FILE: &str = "gamestate_integration_backspin.cfg";

/// Writes `game`'s config file into `config_dir`, replacing an earlier one, and returns its
/// path. The folder must exist, except the last one of a game that may lack it (module doc,
/// Folders). A game without a push integration has no config file.
pub fn install(game: &Game, config_dir: &Path, port: u16, token: &str) -> io::Result<PathBuf> {
    install_as(CONFIG_FILE, game, config_dir, port, token)
}

/// [`install`] under the file name `file`, for a program with a listener of its own beside the
/// recorder's: the games post to every file's address.
pub fn install_as(
    file: &str,
    game: &Game,
    config_dir: &Path,
    port: u16,
    token: &str,
) -> io::Result<PathBuf> {
    let Some(gsi) = &game.gsi else {
        let message = format!("{} has no Game State Integration", game.name);
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    };
    let valid =
        !token.is_empty() && token.len() <= 64 && token.bytes().all(|b| b.is_ascii_alphanumeric());
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the GSI token must be 1 to 64 letters or digits",
        ));
    }
    if gsi.config_dir_may_be_missing {
        // Only the last folder: its parent is the game's and must already be there.
        match fs::create_dir(config_dir) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            Ok(()) | Err(_) => {}
        }
    }
    let target = config_dir.join(file);
    let temp = config_dir.join(format!("{file}.tmp"));
    let written = write_synced(&temp, config_text(gsi, port, token).as_bytes())
        .and_then(|()| fs::rename(&temp, &target));
    if written.is_err() {
        // The write already failed; a temp file that cannot be removed either changes nothing.
        let _cleanup_failed = fs::remove_file(&temp);
    }
    written.map(|()| target)
}

/// Removes our config file from `config_dir` if it carries `token`, and a temp file a failed
/// write left; a missing file is fine (module doc, Folders). The folder stays.
pub fn uninstall(config_dir: &Path, token: &str) -> io::Result<()> {
    uninstall_as(CONFIG_FILE, config_dir, token)
}

/// [`uninstall`] of the file [`install_as`] wrote as `file`.
pub fn uninstall_as(file: &str, config_dir: &Path, token: &str) -> io::Result<()> {
    let target = config_dir.join(file);
    let ours = match read_small(&target) {
        Ok(text) => carries(&text, token),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let temp = config_dir.join(format!("{file}.tmp"));
    for path in ours.then_some(target).into_iter().chain([temp]) {
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            Ok(()) | Err(_) => {}
        }
    }
    Ok(())
}

/// `game`'s config folder below the Steam folder `steam`, or `None` when the game is not
/// installed or has no push integration (module doc).
pub fn find_config_dir(game: &Game, steam: &Path) -> Option<PathBuf> {
    let (gsi, app_id) = (game.gsi.as_ref()?, game.steam_app_id?);
    let libraries = steam_library::read_libraries(steam);
    config_dir_in(gsi, app_id, &libraries, steam, Path::is_dir)
}

/// A new `auth` token: 16 bytes of the system RNG as 32 lowercase hex digits.
pub fn new_token() -> io::Result<String> {
    let mut bytes = [0_u8; 16];
    platform::fill_random(&mut bytes)?;
    let digit = |nibble: u8| char::from_digit(u32::from(nibble), 16).unwrap_or('0');
    Ok(bytes.iter().flat_map(|b| [digit(b >> 4), digit(b & 0x0f)]).collect())
}

fn config_text(gsi: &GsiDef, port: u16, token: &str) -> String {
    let data = gsi.components.iter().fold(String::new(), |mut data, component| {
        data.push_str("    \"");
        data.push_str(component);
        data.push_str("\" \"1\"\n");
        data
    });
    format!(
        r#""Backspin"
{{
  "uri"       "http://127.0.0.1:{port}"
  "timeout"   "5.0"
  "buffer"    "0.0"
  "throttle"  "0.1"
  "heartbeat" "30.0"
  "auth"
  {{
    "token" "{token}"
  }}
  "data"
  {{
{data}  }}
}}
"#
    )
}

/// Whether the config file `text` names `token` in its `auth` block.
fn carries(text: &str, token: &str) -> bool {
    let root = vdf::parse(text).ok();
    let config = root.as_ref().and_then(|root| root.get("Backspin"));
    let sent = config.and_then(|config| config.get("auth")).and_then(|auth| auth.get("token"));
    sent.and_then(Vdf::as_text) == Some(token)
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// The config folder of the game of `gsi` and Steam app `app_id` among the libraries of
/// `libraryfolders` (the file's text) and the Steam folder `steam`: the first whose folder that
/// must exist passes `is_dir` (module doc, Folders).
fn config_dir_in(
    gsi: &GsiDef,
    app_id: u32,
    libraryfolders: &str,
    steam: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    steam_library::install_dirs(libraryfolders, steam, app_id, gsi.install_dir)
        .into_iter()
        .map(|game| gsi.config_dir.iter().fold(game, |path, part| path.join(part)))
        .find(|dir| {
            let must_exist =
                if gsi.config_dir_may_be_missing { dir.parent() } else { Some(&**dir) };
            must_exist.is_some_and(&is_dir)
        })
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
