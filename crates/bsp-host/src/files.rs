//! What an add-on reads of the folders it named (`Permission::Files`): below its folder and nowhere
//! else ([`below`]). A path that goes up or leaves through a link is refused.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::{Blob, answer};

use crate::library::fault;

/// The largest file an add-on reads at once: it lies in its memory as a whole.
const MOST_BYTES: u64 = 32 << 20;

/// The folder a permission names (`Permission::Files`):
///
/// - `appdata:Name`: a program's data of this user (`%APPDATA%`, else `%LOCALAPPDATA%`).
/// - `steam:730/game/csgo`: a folder in the game of that Steam app.
/// - `riot:league_of_legends`: the install folder the Riot Client wrote down for a product.
pub(crate) fn root(name: &str) -> Result<PathBuf, Fault> {
    let missing = || fault(FaultKind::Missing, format!("There is no `{name}` on this PC"));
    match name.split_once(':') {
        Some(("appdata", folder)) => {
            let own = ["APPDATA", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os);
            let mut own = own.filter_map(|data| below(Path::new(&data), folder).ok());
            own.next().ok_or_else(missing)
        }
        Some(("steam", place)) => {
            let (app, folder) = place.split_once('/').unwrap_or((place, ""));
            let app = app.parse().map_err(|_| missing())?;
            let steam = bsp_store::steam::steam_folder().ok_or_else(missing)?;
            let game = bsp_events::steam_app_folder(&steam, app).ok_or_else(missing)?;
            below(&game, folder)
        }
        Some(("riot", product)) => riot_folder(product).ok_or_else(missing),
        _ => Err(missing()),
    }
}

/// Where a product of Riot is installed: the Riot Client writes it into a settings file per
/// product \[measured: `league_of_legends`, `valorant`\].
fn riot_folder(product: &str) -> Option<PathBuf> {
    let is_name = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    if product.is_empty() || !product.bytes().all(is_name) {
        return None;
    }
    let data = PathBuf::from(std::env::var_os("ProgramData")?);
    let own = format!("{product}.live");
    let file = data.join("Riot Games/Metadata").join(&own);
    let text = fs::read_to_string(file.join(format!("{own}.product_settings.yaml"))).ok()?;
    installed_at(&text)
}

/// The path of the line `product_install_full_path: "C:/Riot Games/League of Legends"`; only one
/// on a drive of this PC.
fn installed_at(settings: &str) -> Option<PathBuf> {
    let line = settings.lines().find_map(|line| line.strip_prefix("product_install_full_path:"))?;
    let path = PathBuf::from(line.trim().trim_matches('"'));
    let is_on_a_drive = matches!(
        path.components().next(),
        Some(Component::Prefix(own)) if matches!(own.kind(), std::path::Prefix::Disk(_))
    );
    (is_on_a_drive && path.is_absolute()).then_some(path)
}

/// `path` below the folder `root`, both as they really lie on the disk.
fn below(root: &Path, path: &str) -> Result<PathBuf, Fault> {
    let own = Path::new(path);
    if !own.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
        return Err(fault(FaultKind::NotAllowed, format!("`{path}` leaves its folder")));
    }
    let missing = |_| fault(FaultKind::Missing, format!("There is no `{path}`"));
    let root = fs::canonicalize(root).map_err(missing)?;
    let file = fs::canonicalize(root.join(own)).map_err(missing)?;
    if !file.starts_with(&root) {
        return Err(fault(FaultKind::NotAllowed, format!("`{path}` leaves its folder")));
    }
    Ok(file)
}

/// A file of the root `name`.
pub(crate) fn read_in(name: &str, path: &str) -> Result<Blob, Fault> {
    read(&root(name)?, path)
}

/// The names in a folder of the root `name`.
pub(crate) fn list_in(name: &str, path: &str) -> Result<Blob, Fault> {
    list(&root(name)?, path)
}

fn read(root: &Path, path: &str) -> Result<Blob, Fault> {
    let file = below(root, path)?;
    let failed = |error: io::Error| fault(FaultKind::Failed, format!("`{path}`: {error}"));
    if fs::metadata(&file).map_err(failed)?.len() > MOST_BYTES {
        return Err(fault(FaultKind::Failed, format!("`{path}` is larger than 32 MB")));
    }
    fs::read(&file).map(|bytes| answer::FILE.write(&Blob(bytes))).map_err(failed)
}

fn list(root: &Path, path: &str) -> Result<Blob, Fault> {
    let folder = below(root, path)?;
    let listing = fs::read_dir(folder)
        .map_err(|error| fault(FaultKind::Failed, format!("`{path}`: {error}")))?;
    let names = listing.flatten().map(|item| item.file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> = names.collect();
    names.sort();
    Ok(answer::NAMES.write(&names))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_riot_game_lies_where_its_settings_say_when_that_is_a_drive() {
        let own =
            |path: &str| installed_at(&format!("a: 1\nproduct_install_full_path: \"{path}\"\n"));
        assert_eq!(own("D:/Riot Games/LoL"), Some(PathBuf::from("D:/Riot Games/LoL")));
        assert_eq!(own("//server/share"), None);
        assert_eq!(own("LoL"), None);
        assert_eq!(installed_at("a: 1"), None);
        assert_eq!(riot_folder("../x"), None);
    }

    #[test]
    fn an_add_on_reads_below_its_folder_only() {
        let scratch = Scratch::new("files");
        let root = scratch.paths.local_dir().join("game");
        fs::create_dir_all(root.join("cfg")).unwrap();
        fs::write(root.join("cfg").join("own.cfg"), "bind").unwrap();
        fs::write(scratch.paths.local_dir().join("other"), "secret").unwrap();

        let own = read(&root, "cfg/own.cfg").unwrap();
        assert_eq!(answer::FILE.read(&own).unwrap().0, b"bind");
        let names = list(&root, "cfg").unwrap();
        assert_eq!(answer::NAMES.read(&names).unwrap(), ["own.cfg"]);
        assert_eq!(read(&root, "../other").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, r"C:\Windows\win.ini").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, "none").unwrap_err().kind, FaultKind::Missing);
    }
}
