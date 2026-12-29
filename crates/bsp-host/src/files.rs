//! Files and folders for add-ons: the packages the user puts in ([`install`]), and what an add-on
//! reads of the folders it named (`Permission::Files`).
//!
//! - **A package is put in whole or not at all**: it is copied beside its place first, and only
//!   then takes it. A link inside it is not followed.
//! - **An add-on reads below its folder and nowhere else** ([`below`]): a path that goes up or
//!   leaves through a link is refused.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::{Package, is_id};
use backspin_contract::{Blob, encode};
use bsp_store::AppPaths;
use bsp_store::packages::{self, Found, PACKAGE_FILE};

use crate::library::fault;

/// The largest file an add-on reads at once: it lies in its memory as a whole.
const MOST_BYTES: u64 = 32 << 20;

/// Puts the package at `from` into the user's add-ons; the error is for the user.
pub(crate) fn install(
    from: &Path,
    paths: &AppPaths,
    is_shipped: impl Fn(&str) -> bool,
) -> Result<Found, String> {
    // The picker may name the file inside.
    let from = if from.ends_with(PACKAGE_FILE) { from.parent().unwrap_or(from) } else { from };
    let bytes = fs::read(from.join(PACKAGE_FILE)).map_err(|_| "This is no add-on".to_owned())?;
    let package = serde_json::from_slice::<Package>(&bytes)
        .map_err(|_| "The add-on's description is damaged".to_owned())?;
    let id = package.id;
    if !is_id(&id) {
        return Err("The add-on has no usable id".to_owned());
    }
    if is_shipped(&id) {
        return Err(format!("{} comes with Backspin already", package.name));
    }
    let to = paths.user_packages_dir().join(&id);
    let copied = put(from, &to).map_err(|error| {
        tracing::error!("{id} was not installed: {error}");
        format!("{} could not be copied", package.name)
    });
    copied?;
    let found = packages::read(&to, false).ok_or("This is no add-on")?;
    match found.problem {
        Some(problem) => Err(problem),
        None => Ok(found),
    }
}

/// Copies the folder `from` to `to`, in the place of what is there.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    if fs::canonicalize(from)? == fs::canonicalize(to).unwrap_or_default() {
        return Ok(());
    }
    let new = to.with_extension("new");
    remove(&new)?;
    copy(from, &new)?;
    remove(to)?;
    fs::rename(&new, to)
}

fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for item in fs::read_dir(from)? {
        let item = item?;
        let (kind, to) = (item.file_type()?, to.join(item.file_name()));
        if kind.is_dir() {
            copy(&item.path(), &to)?;
        } else if kind.is_file() {
            fs::copy(item.path(), to)?;
        }
    }
    Ok(())
}

/// The folder a permission names (`Permission::Files`):
///
/// - `appdata:Name`: a program's data of this user (`%APPDATA%`, else `%LOCALAPPDATA%`).
/// - `steam:730/game/csgo`: a folder in the game of that Steam app.
/// - `riot:league_of_legends`: the install folder the Riot Client wrote down for a product.
/// - `backspin:earlier`: what the app kept before an add-on did, one file ([`EARLIER`]).
pub(crate) fn root(name: &str, paths: &AppPaths) -> Result<PathBuf, Fault> {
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
        Some(("backspin", "earlier")) => Ok(paths.config_dir().to_owned()),
        _ => Err(missing()),
    }
}

/// The one file of `backspin:earlier`.
const EARLIER: &str = "collections.json";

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

/// What an add-on may read of a root: all of it, but for the app's own folder.
fn is_open(root: &str, path: &str) -> bool {
    root != "backspin:earlier" || path == EARLIER
}

/// A file of the root `name`.
pub(crate) fn read_in(name: &str, paths: &AppPaths, path: &str) -> Result<Blob, Fault> {
    if !is_open(name, path) {
        return Err(fault(FaultKind::NotAllowed, format!("`{path}` is not for add-ons")));
    }
    read(&root(name, paths)?, path)
}

/// The names in a folder of the root `name`.
pub(crate) fn list_in(name: &str, paths: &AppPaths, path: &str) -> Result<Blob, Fault> {
    if !is_open(name, path) {
        return Ok(Blob(encode(&[EARLIER])));
    }
    list(&root(name, paths)?, path)
}

fn read(root: &Path, path: &str) -> Result<Blob, Fault> {
    let file = below(root, path)?;
    let failed = |error: io::Error| unread(path, &error);
    if fs::metadata(&file).map_err(failed)?.len() > MOST_BYTES {
        return Err(fault(FaultKind::Failed, format!("`{path}` is larger than 32 MB")));
    }
    fs::read(&file).map(Blob).map_err(failed)
}

/// Why `path` was not read. What is not there is no failure: an add-on asks for a file that not
/// every user has.
fn unread(path: &str, error: &io::Error) -> Fault {
    let is_missing = error.kind() == io::ErrorKind::NotFound;
    let kind = if is_missing { FaultKind::Missing } else { FaultKind::Failed };
    fault(kind, format!("`{path}`: {error}"))
}

fn list(root: &Path, path: &str) -> Result<Blob, Fault> {
    let folder = below(root, path)?;
    let listing = fs::read_dir(folder).map_err(|error| unread(path, &error))?;
    let names = listing.flatten().map(|item| item.file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> = names.collect();
    names.sort();
    Ok(Blob(encode(&names)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn package(folder: &Path, id: &str, version: &str) {
        fs::create_dir_all(folder.join("pictures")).unwrap();
        let contract = backspin_contract::CONTRACT;
        let json = format!(
            r#"{{"id":"{id}","name":"Tags","version":"{version}","contract":{contract},"contributions":[]}}"#,
        );
        fs::write(folder.join(PACKAGE_FILE), json).unwrap();
        fs::write(folder.join("pictures").join(format!("{version}.png")), "x").unwrap();
    }

    fn put_in(from: &Path, paths: &AppPaths) -> Result<Found, String> {
        install(from, paths, |id| id == "discord")
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one_and_never_of_a_shipped_add_on() {
        let scratch = Scratch::new("install");
        let from = scratch.paths.local_dir().join("from");
        package(&from, "tags", "1");
        put_in(&from, &scratch.paths).unwrap();
        fs::remove_dir_all(&from).unwrap();
        package(&from, "tags", "2");

        let found = put_in(&from.join(PACKAGE_FILE), &scratch.paths).unwrap();

        assert_eq!(found.package.version, "2");
        assert_eq!(fs::read_dir(found.folder.join("pictures")).unwrap().count(), 1);
        // Its own folder is a place to install from: a developer builds right into it.
        assert!(put_in(&found.folder, &scratch.paths).is_ok());

        package(&from, "discord", "1");
        assert!(put_in(&from, &scratch.paths).is_err());
        package(&from, "../tags", "1");
        assert!(put_in(&from, &scratch.paths).is_err());
    }

    #[test]
    fn of_the_folder_of_the_app_an_add_on_reads_the_old_collections_alone() {
        let scratch = Scratch::new("earlier");
        let config = scratch.paths.config_dir();
        fs::write(config.join(EARLIER), "[]").unwrap();
        fs::write(config.join("settings.json"), "{}").unwrap();
        let own = |path: &str| read_in("backspin:earlier", &scratch.paths, path);

        assert_eq!(own(EARLIER).unwrap(), Blob(b"[]".to_vec()));
        assert_eq!(own("settings.json").unwrap_err().kind, FaultKind::NotAllowed);
        let names = list_in("backspin:earlier", &scratch.paths, "").unwrap();
        assert_eq!(names, Blob(encode(&[EARLIER])));
        assert!(root("backspin:else", &scratch.paths).is_err());
    }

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

        assert_eq!(read(&root, "cfg/own.cfg").unwrap(), Blob(b"bind".to_vec()));
        assert_eq!(list(&root, "cfg").unwrap(), Blob(encode(&["own.cfg"])));
        assert_eq!(read(&root, "cfg/none.cfg").unwrap_err().kind, FaultKind::Missing);
        assert_eq!(list(&root, "none").unwrap_err().kind, FaultKind::Missing);
        assert_eq!(read(&root, "../other").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, r"C:\Windows\win.ini").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, "none").unwrap_err().kind, FaultKind::Missing);
    }
}
