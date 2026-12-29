//! A Steam game's install folder, found by Valve's recipe: the Steam folder (the caller reads it
//! from `HKCU\Software\Valve\Steam\SteamPath`, `bsp_store::steam::steam_folder`), its
//! `steamapps/libraryfolders.vdf`, the library that lists the game's app id, then every other
//! library, then the Steam folder itself, and in each `steamapps/common/<install folder>`. The
//! push games' config folders (`crate::gsi_config`) and the stats games' folders
//! (`crate::stats_files`) lie below it; each caller tries the folders in this order and takes the
//! first one it finds.

use std::fs::File;
use std::io::{self, Read};
use std::iter;
use std::path::{Path, PathBuf};

use crate::vdf::{self, Vdf};

/// `libraryfolders.vdf` and the GSI config files are a few KB; a larger file is not theirs.
const MAX_SMALL_FILE: u64 = 1024 * 1024;

/// The text of the Steam folder `steam`'s library list; empty when it is missing or unreadable,
/// which still leaves the Steam folder itself to check.
pub(crate) fn read_libraries(steam: &Path) -> String {
    read_small(&steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default()
}

/// The folders `steamapps/common/<install_dir>` of the game of Steam app `app_id` in every
/// library of `libraryfolders` (the list's text) and in the Steam folder `steam`, in the order
/// to try them (module doc). None of them needs to exist.
pub(crate) fn install_dirs(
    libraryfolders: &str,
    steam: &Path,
    app_id: u32,
    install_dir: &str,
) -> Vec<PathBuf> {
    let app_id = app_id.to_string();
    let (mut with_game, mut others) = (Vec::new(), Vec::new());
    let root = vdf::parse(libraryfolders).ok();
    let folders = root.as_ref().and_then(|root| root.get("libraryfolders"));
    for (key, entry) in folders.map(Vdf::entries).unwrap_or_default() {
        match entry {
            // The format before 2021: `"1" "D:\\SteamLibrary"` next to non-library keys.
            Vdf::Text(path) if key.bytes().all(|b| b.is_ascii_digit()) => {
                others.push(PathBuf::from(path));
            }
            Vdf::Text(_) => {}
            Vdf::Block(_) => {
                let Some(path) = entry.get("path").and_then(Vdf::as_text) else { continue };
                let has_game = entry.get("apps").and_then(|apps| apps.get(&app_id)).is_some();
                if has_game {
                    with_game.push(PathBuf::from(path));
                } else {
                    others.push(PathBuf::from(path));
                }
            }
        }
    }
    with_game
        .into_iter()
        .chain(others)
        .chain(iter::once(steam.to_path_buf()))
        .map(|library| library.join("steamapps").join("common").join(install_dir))
        .collect()
}

/// The folder of the installed Steam app `app_id`, whose install folder Steam's own manifest of the
/// app names (`appmanifest_<id>.acf`), in the libraries of the Steam folder `steam`.
pub fn steam_app_folder(steam: &Path, app_id: u32) -> Option<PathBuf> {
    // The folder's name is not known yet; each of these is a library's `steamapps/common/_`.
    let places = install_dirs(&read_libraries(steam), steam, app_id, "_");
    places.iter().filter_map(|place| place.parent()).find_map(|common| {
        let manifest = common.with_file_name(format!("appmanifest_{app_id}.acf"));
        let manifest = vdf::parse(&read_small(&manifest).ok()?).ok()?;
        let name = manifest.get("AppState")?.get("installdir")?.as_text()?.to_owned();
        let folder = common.join(&name);
        // The name is one folder's, and nothing leads out of the library.
        let is_name = Path::new(&name).file_name().is_some_and(|own| own == name.as_str());
        (is_name && folder.is_dir()).then_some(folder)
    })
}

/// A text file of at most [`MAX_SMALL_FILE`] bytes: Steam's library list, a GSI config file.
pub(crate) fn read_small(path: &Path) -> io::Result<String> {
    let file = File::open(path)?;
    let mut text = String::new();
    file.take(MAX_SMALL_FILE).read_to_string(&mut text)?;
    Ok(text)
}
