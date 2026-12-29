//! Files and folders for add-ons: the packages the user puts in ([`install`]), and what an add-on
//! reads of the folders it named (`Permission::Files`).
//!
//! - **A package is judged before it takes its place** ([`install`]): it is copied beside the
//!   others, read there as everybody will read it, and only then swapped in, so the version that is
//!   there works on when the new one does not. A link inside it is not followed.
//! - **An add-on reads below its folder and nowhere else** ([`below`]): a path that goes up or
//!   leaves through a link is refused.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::is_id;
use backspin_contract::{Blob, answer};
use bsp_i18n::t;
use bsp_store::AppPaths;
use bsp_store::packages::{self, Found, PACKAGE_FILE};

use crate::library::fault;

/// The largest file an add-on reads at once: it lies in its memory as a whole.
const MOST_BYTES: u64 = 32 << 20;

/// The most a package holds, files and folders together, and their bytes (ours).
const MOST_FILES: usize = 500;
const MOST_IN_ALL: u64 = 64 << 20;

/// Puts the package at `from` into the user's add-ons; the error is for the user. It copies files,
/// so it is work for a thread of its own.
pub(crate) fn install(
    from: &Path,
    paths: &AppPaths,
    is_shipped: impl Fn(&str) -> bool,
) -> Result<Found, String> {
    // One after another: two of the same id would meet on their way.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // The picker may name the file inside.
    let from = if from.ends_with(PACKAGE_FILE) { from.parent().unwrap_or(from) } else { from };
    let package = packages::described(from).ok_or_else(|| t!("install.none").to_owned())??;
    let id = package.id;
    if !is_id(&id) {
        return Err(t!("install.no_id").to_owned());
    }
    if is_shipped(&id) || packages::is_reserved(&id) {
        return Err(t!("install.shipped", name = package.name.as_str()));
    }
    let to = paths.user_packages_dir().join(&id);
    let failed = |error: io::Error| {
        tracing::error!("{id} was not installed: {error}");
        match error.kind() {
            io::ErrorKind::FileTooLarge => t!("install.too_large", name = package.name.as_str()),
            _ => t!("install.not_copied", name = package.name.as_str()),
        }
    };
    let judged = |folder: &Path| {
        let found = packages::read(folder, false).ok_or_else(|| t!("install.none").to_owned())?;
        found.problem.clone().map_or(Ok(found), Err)
    };
    // A developer builds right into its place; what is in it has the same bounds.
    let is_there =
        fs::canonicalize(&to).is_ok_and(|to| fs::canonicalize(from).is_ok_and(|own| own == to));
    let mut room = Room { files: MOST_FILES, bytes: MOST_IN_ALL };
    if is_there {
        walk(from, None, &mut room).map_err(failed)?;
        return judged(&to);
    }
    let on_its_way = OnItsWay::new(paths).map_err(failed)?;
    let new = on_its_way.0.join(&id);
    walk(from, Some(&new), &mut room).map_err(failed)?;
    let found = judged(&new)?;
    swap(&new, &to, &on_its_way.0.join("before")).map_err(failed)?;
    Ok(Found { folder: to, ..found })
}

/// The folder of a package that is not judged yet, beside the user's add-ons so that a move is
/// enough. What is in it goes with this.
struct OnItsWay(PathBuf);

impl OnItsWay {
    fn new(paths: &AppPaths) -> io::Result<Self> {
        let folder = paths.user_packages_dir().with_extension("new");
        remove(&folder)?;
        fs::create_dir_all(paths.user_packages_dir())?;
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        if let Err(error) = remove(&self.0) {
            tracing::warn!("what was left of an installation stays: {error}");
        }
    }
}

/// Puts the folder `new` in the place of `to`, which goes to `before`, or leaves `to` as it is.
fn swap(new: &Path, to: &Path, before: &Path) -> io::Result<()> {
    let had_one = to.exists();
    if had_one {
        fs::rename(to, before)?;
    }
    fs::rename(new, to).inspect_err(|_| {
        if had_one && let Err(error) = fs::rename(before, to) {
            tracing::error!("the version before did not come back: {error}");
        }
    })
}

fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What a package may still hold.
struct Room {
    files: usize,
    bytes: u64,
}

/// Goes through all of a package while there is room for it, and copies it to `to`, if anywhere.
fn walk(from: &Path, to: Option<&Path>, room: &mut Room) -> io::Result<()> {
    let full = || io::Error::from(io::ErrorKind::FileTooLarge);
    to.map_or(Ok(()), fs::create_dir_all)?;
    for item in fs::read_dir(from)? {
        let item = item?;
        room.files = room.files.checked_sub(1).ok_or_else(full)?;
        let (kind, to) = (item.file_type()?, to.map(|to| to.join(item.file_name())));
        if kind.is_dir() {
            walk(&item.path(), to.as_deref(), room)?;
        } else if kind.is_file() {
            room.bytes = room.bytes.checked_sub(item.metadata()?.len()).ok_or_else(full)?;
            to.map_or(Ok(0), |to| fs::copy(item.path(), to))?;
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
        return Ok(answer::NAMES.write(&vec![EARLIER.to_owned()]));
    }
    list(&root(name, paths)?, path)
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

        for shipped in ["discord", "cloud-s3", "share"] {
            package(&from, shipped, "1");
            assert!(put_in(&from, &scratch.paths).is_err(), "{shipped}");
        }
        package(&from, "../tags", "1");
        assert!(put_in(&from, &scratch.paths).is_err());
    }

    #[test]
    fn a_package_that_cannot_be_used_leaves_the_version_that_works() {
        let scratch = Scratch::new("judged");
        let from = scratch.paths.local_dir().join("from");
        package(&from, "tags", "1");
        let works = put_in(&from, &scratch.paths).unwrap();
        let refused = |change: &dyn Fn(), why: &str| {
            fs::remove_dir_all(&from).unwrap();
            package(&from, "tags", "2");
            change();
            let said = put_in(&from, &scratch.paths).unwrap_err();
            assert!(said.contains(why), "{said}");
            let there = packages::read(&works.folder, false).unwrap();
            assert_eq!((there.package.version.as_str(), &there.problem), ("1", &None));
            assert!(!scratch.paths.user_packages_dir().with_extension("new").exists());
        };

        let description = from.join(PACKAGE_FILE);
        refused(&|| fs::write(&description, "{").unwrap(), "damaged");
        let of_tomorrow = || {
            let own = r#"{"id":"tags","contract":99,"contributions":[]}"#;
            fs::write(&description, own).unwrap();
        };
        refused(&of_tomorrow, "newer Backspin");
        let too_wide = || {
            let own = fs::read_to_string(&description).unwrap();
            let wide = r#""permissions":[{"permission":{"Files":"appdata:."},"reason":"x"}]}"#;
            fs::write(&description, own.replace('}', &format!(",{wide}"))).unwrap();
        };
        refused(&too_wide, "appdata:.");
        let large = || {
            let file = fs::File::create(from.join("film.bin")).unwrap();
            file.set_len(MOST_IN_ALL + 1).unwrap();
        };
        refused(&large, "too large");
        let many = || {
            for own in 0..=MOST_FILES {
                fs::write(from.join("pictures").join(own.to_string()), "").unwrap();
            }
        };
        refused(&many, "too large");

        // The same where a developer builds: right in its place.
        many();
        for own in fs::read_dir(from.join("pictures")).unwrap() {
            let own = own.unwrap();
            fs::copy(own.path(), works.folder.join("pictures").join(own.file_name())).unwrap();
        }
        let said = put_in(&works.folder, &scratch.paths).unwrap_err();
        assert!(said.contains("too large"), "{said}");
    }

    #[test]
    fn of_the_folder_of_the_app_an_add_on_reads_the_old_collections_alone() {
        let scratch = Scratch::new("earlier");
        let config = scratch.paths.config_dir();
        fs::write(config.join(EARLIER), "[]").unwrap();
        fs::write(config.join("settings.json"), "{}").unwrap();
        let own = |path: &str| read_in("backspin:earlier", &scratch.paths, path);

        assert_eq!(answer::FILE.read(&own(EARLIER).unwrap()).unwrap().0, b"[]");
        assert_eq!(own("settings.json").unwrap_err().kind, FaultKind::NotAllowed);
        let names = list_in("backspin:earlier", &scratch.paths, "").unwrap();
        assert_eq!(answer::NAMES.read(&names).unwrap(), [EARLIER]);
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

        let own = read(&root, "cfg/own.cfg").unwrap();
        assert_eq!(answer::FILE.read(&own).unwrap().0, b"bind");
        let names = list(&root, "cfg").unwrap();
        assert_eq!(answer::NAMES.read(&names).unwrap(), ["own.cfg"]);
        assert_eq!(read(&root, "../other").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, r"C:\Windows\win.ini").unwrap_err().kind, FaultKind::NotAllowed);
        assert_eq!(read(&root, "none").unwrap_err().kind, FaultKind::Missing);
    }
}
