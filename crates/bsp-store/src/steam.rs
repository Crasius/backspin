//! The Steam client's folder and its own pictures of a game, for the library's game tiles.
//!
//! - **Where Steam is** ([`steam_folder`]): `HKCU\Software\Valve\Steam\SteamPath`, the location
//!   Valve's GSI page names; the GSI install finds a game's folder from it too
//!   (`bsp_events::gsi_config::find_config_dir`).
//! - **The pictures** ([`art_in`], by a game's Steam app id, `bsp_games::steam_app_id`): the files
//!   the Steam client keeps of each game it showed in its library, under
//!   `<Steam>\appcache\librarycache\`. Read only, from the disk, never fetched: the cloud module
//!   connects only to the user's targets (rule `desktop`, Network), and the files belong to the
//!   Steam client, not to a game, so reading them touches no game (rule `anticheat`;
//!   `docs/games.md`, Steam artwork). Two layouts \[seen on a real install\]: today's folder per
//!   app id, `<id>\library_hero.jpg` or `<id>\<hash>\library_hero.jpg` (the client puts newer
//!   versions in folders named by a hash), and the older flat files `<id>_library_hero.jpg`. The
//!   names differ by age too: CS2 has `<hash>\header.jpg`, THE FINALS and Dota 2
//!   `<hash>\library_header.jpg`. So each kind has its names in order, and each name is looked for
//!   at the top first, then in the hash folders (the newest file wins), then flat. A game Steam
//!   never showed has no folder: no picture, and the tile shows the name.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::platform;

/// The kinds of picture the Steam client keeps of a game (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SteamArt {
    /// The wide banner behind the game's library page, 1920×620 \[docs: Steamworks, Library
    /// Assets\].
    Hero,
    /// The store's header, 460×215.
    Header,
    /// The portrait capsule, 600×900.
    Portrait,
    /// The game's logo with transparency, for over the hero.
    Logo,
}

impl SteamArt {
    pub const ALL: [Self; 4] = [Self::Hero, Self::Header, Self::Portrait, Self::Logo];

    /// The file names of this kind, the preferred one first (module doc).
    const fn names(self) -> &'static [&'static str] {
        match self {
            Self::Hero => &["library_hero.jpg"],
            Self::Header => &["header.jpg", "library_header.jpg"],
            Self::Portrait => &["library_600x900.jpg", "library_capsule.jpg"],
            Self::Logo => &["logo.png"],
        }
    }
}

/// The Steam client's folder, or `None` when Steam never ran for this user (module doc).
pub fn steam_folder() -> Option<PathBuf> {
    platform::steam_path()
}

/// The picture of kind `art` of the app `app_id` in the Steam folder `steam` (module doc).
pub fn art_in(steam: &Path, app_id: u32, art: SteamArt) -> Option<PathBuf> {
    let cache = steam.join("appcache").join("librarycache");
    let folder = cache.join(app_id.to_string());
    let hashed = hash_folders(&folder);
    art.names().iter().find_map(|name| {
        let top = folder.join(name);
        if top.is_file() {
            return Some(top);
        }
        let newest = hashed
            .iter()
            .map(|dir| dir.join(name))
            .filter_map(|file| Some((fs::metadata(&file).ok()?.modified().ok()?, file)))
            .max_by_key(|(modified, _): &(SystemTime, PathBuf)| *modified);
        if let Some((_, file)) = newest {
            return Some(file);
        }
        let flat = cache.join(format!("{app_id}_{name}"));
        flat.is_file().then_some(flat)
    })
}

/// The folders inside an app's cache folder; none when it does not exist.
fn hash_folders(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Duration;

    use super::*;
    use crate::scratch::Scratch;

    fn touch(path: &Path, age: Duration) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = File::create(path).unwrap();
        // A fixed day in 2026; only the order of the times matters.
        let base = SystemTime::UNIX_EPOCH + Duration::from_mins(29_900_000);
        file.set_modified(base - age).unwrap();
    }

    /// The three layouts of `docs/games.md`, Steam artwork, as found on a real install.
    #[test]
    fn each_picture_is_found_at_the_top_in_the_newest_hash_folder_or_flat_and_none_is_made_up() {
        let scratch = Scratch::new("steam-art");
        let steam = scratch.path().join("Steam");
        let cache = steam.join("appcache").join("librarycache");
        let hour = Duration::from_secs(3600);
        // CS2: the hero at the top, the header only in a hash folder.
        touch(&cache.join("730").join("library_hero.jpg"), hour);
        touch(&cache.join("730").join("1626").join("header.jpg"), hour);
        // THE FINALS: an old and a new version of its header in two hash folders.
        touch(&cache.join("2073850").join("old").join("library_header.jpg"), hour * 48);
        touch(&cache.join("2073850").join("new").join("library_header.jpg"), hour);
        // The layout before the folders, and a top-level file that wins over a hash folder.
        touch(&cache.join("570_library_hero.jpg"), hour);
        touch(&cache.join("570").join("logo.png"), hour);
        touch(&cache.join("570").join("a").join("logo.png"), Duration::ZERO);

        let found =
            |app, art| art_in(&steam, app, art).map(|p| p.strip_prefix(&cache).unwrap().to_owned());
        let path = |parts: &[&str]| Some(parts.iter().collect::<PathBuf>());
        assert_eq!(found(730, SteamArt::Hero), path(&["730", "library_hero.jpg"]));
        assert_eq!(found(730, SteamArt::Header), path(&["730", "1626", "header.jpg"]));
        let finals = found(2_073_850, SteamArt::Header);
        assert_eq!(finals, path(&["2073850", "new", "library_header.jpg"]), "the newest");
        assert_eq!(found(570, SteamArt::Hero), path(&["570_library_hero.jpg"]), "flat");
        assert_eq!(found(570, SteamArt::Logo), path(&["570", "logo.png"]), "the top first");
        assert_eq!(found(730, SteamArt::Portrait), None, "a kind Steam did not keep");
        assert_eq!(found(359_550, SteamArt::Hero), None, "a game Steam never showed");
        assert_eq!(art_in(&scratch.path().join("none"), 730, SteamArt::Hero), None);
    }
}
