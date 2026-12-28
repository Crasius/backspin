//! The add-on's own Game State Integration: its file in the game's `cfg` folder and its listener
//! on this PC. The file is written only while the user has the score of Counter-Strike 2 switched
//! on, and removed when they switch it off; the game reads it at its next start.

use bsp_i18n::{Kept, kept};
use std::path::{Path, PathBuf};
use std::{fs, io};

use bsp_events::gsi::GsiListener;
use bsp_events::gsi_config;
use bsp_store::steam;

use super::{GAME, Report};

/// The add-on's file; the recorder's has a name of its own.
const FILE: &str = "gamestate_integration_backspin_matches.cfg";
/// Beside the recorder's port, 52317.
const PORT: u16 = 52_318;

/// Writes the file and listens; every post goes to `sink`. Why not, in the user's words.
pub fn open(
    folder: &Path,
    mut sink: impl FnMut(Report) + Send + 'static,
) -> Result<GsiListener, Kept> {
    let dir = config_dir().ok_or_else(|| kept!("cs2.not_found"))?;
    let token = token(folder).map_err(|error| kept!("cs2.key", error = error.to_string()))?;
    let listener = GsiListener::start(PORT, &token, vec![&GAME], move |payload| {
        if let Some(report) = payload.get::<Report>() {
            sink(report.clone());
        }
    });
    let listener = listener.map_err(|error| kept!("cs2.listener", error = error.to_string()))?;
    gsi_config::install_as(FILE, &GAME, &dir, PORT, &token)
        .map_err(|error| kept!("cs2.file", error = error.to_string()))?;
    Ok(listener)
}

/// Takes the add-on's file out of the game's folder, if it is there.
pub fn remove(folder: &Path) -> io::Result<()> {
    match (config_dir(), fs::read_to_string(token_file(folder))) {
        (Some(dir), Ok(token)) => gsi_config::uninstall_as(FILE, &dir, token.trim()),
        // Without a key the add-on never wrote one.
        _ => Ok(()),
    }
}

/// The game's `cfg` folder; in a debug build that of a shot start (`crate::paths`).
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("BSP_SHOT_CS2") {
        return Some(PathBuf::from(dir));
    }
    gsi_config::find_config_dir(&GAME, &steam::steam_folder()?)
}

/// The key the game sends with every post, made once. Never logged.
fn token(folder: &Path) -> io::Result<String> {
    let file = token_file(folder);
    if let Ok(token) = fs::read_to_string(&file)
        && !token.trim().is_empty()
    {
        return Ok(token.trim().to_owned());
    }
    let token = gsi_config::new_token()?;
    fs::create_dir_all(folder)?;
    bsp_store::atomic::write(&file, token.as_bytes())?;
    Ok(token)
}

fn token_file(folder: &Path) -> PathBuf {
    folder.join("key.txt")
}
