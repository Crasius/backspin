//! What a run changes, as plain data: the base is always placed (the setup's version
//! replaces what is there), every add-on the user wants that the payload carries is placed, an
//! installed add-on the user no longer wants is removed, and an installed add-on this payload
//! does not carry stays as it is when wanted.
//!
//! The add-ons that are part of Backspin (`crate::payload`) are no choice: they are always placed, and
//! one this version lacks goes ([`left_over`]).
//!
//! Before Backspin 2 each add-on was a program of its own in `addons\<id>\`. One that is installed
//! there counts as its successor being installed ([`package_of`]), so an update keeps the user's
//! add-ons, and every run takes the old folders away ([`old_addons`]). The add-ons take over what the
//! user had set up (`bsp_host`).
//!
//! The install folder must be empty, missing or an install of Backspin (its app's program is
//! there), because uninstall removes the folder: a folder of other files is refused up front.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use backspin_contract::package::{PACKAGE_FILE, is_id};
use bsp_i18n::t;
use bsp_store::packages;

use crate::layout::{ADDONS_DIR, OLD_ADDONS_DIR, RETIRED_DIR, SETUP_EXE, STAGING_DIR};
use crate::payload::Contents;

/// What says that an add-on from before Backspin 2 was uninstalled in the app.
const OLD_UNINSTALLED: &str = "addon.json.uninstalled";

/// The changes of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub dir: PathBuf,
    /// Add-ons placed from the payload, new or replaced.
    pub place: Vec<String>,
    /// Installed add-ons removed.
    pub remove: Vec<String>,
    /// Installed add-ons the payload does not carry, which stay as they are.
    pub keep: Vec<String>,
}

/// Why a run cannot start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The user asked for an add-on that is neither in the payload nor installed.
    UnknownAddon(String),
    /// The folder holds files and no Backspin.
    ForeignFolder(PathBuf),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAddon(id) => f.write_str(&t!("refusal.unknown_addon", id)),
            Self::ForeignFolder(dir) => {
                f.write_str(&t!("refusal.foreign_folder", folder = dir.display().to_string()))
            }
        }
    }
}

/// The plan for `dir` with `installed` add-ons, to end with exactly the `wanted` ones.
pub fn plan(
    dir: &Path,
    contents: &Contents,
    installed: &BTreeSet<String>,
    wanted: &BTreeSet<String>,
) -> Result<Plan, Refusal> {
    if let Some(unknown) =
        wanted.iter().find(|id| !contents.addons.contains_key(*id) && !installed.contains(*id))
    {
        return Err(Refusal::UnknownAddon(unknown.clone()));
    }
    let place = wanted.iter().filter(|id| contents.addons.contains_key(*id)).cloned().collect();
    let remove = installed.difference(wanted).cloned().collect();
    let keep = wanted.iter().filter(|id| !contents.addons.contains_key(*id)).cloned().collect();
    Ok(Plan { dir: dir.to_owned(), place, remove, keep })
}

/// The add-on that came after the one called `id` before Backspin 2; every other keeps its name.
pub fn package_of(id: &str) -> String {
    packages::with_name_in_sidecars(id).to_owned()
}

/// The add-ons the user picked that are installed in `dir`, those from before Backspin 2 among them
/// (module doc).
pub fn installed_addons(dir: &Path) -> io::Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    let own = dir.join(ADDONS_DIR);
    for id in folders(&own)?.into_iter().filter(|id| is_id(id)) {
        let found = packages::described(&own.join(&id));
        if found.is_some_and(|read| read.is_ok_and(|package| package.setup.is_storage())) {
            ids.insert(id);
        }
    }
    let old = dir.join(OLD_ADDONS_DIR);
    let is_installed = |id: &String| is_id(id) && old.join(id).join(PACKAGE_FILE).is_file();
    ids.extend(folders(&old)?.iter().filter(|id| is_installed(id)).map(|id| package_of(id)));
    Ok(ids)
}

/// The add-ons' folders in `dir` that `plan` neither places nor keeps, relative to `dir`.
pub fn left_over(contents: &Contents, plan: &Plan) -> io::Result<Vec<PathBuf>> {
    let stays = |id: &String| {
        contents.always.contains(id) || plan.place.contains(id) || plan.keep.contains(id)
    };
    let found = folders(&plan.dir.join(ADDONS_DIR))?;
    Ok(found.iter().filter(|id| !stays(id)).map(|id| Path::new(ADDONS_DIR).join(id)).collect())
}

/// The folders of the add-ons from before Backspin 2 in `dir`, relative to it (module doc).
pub fn old_addons(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let is_addon = |own: &PathBuf| {
        [PACKAGE_FILE, OLD_UNINSTALLED].iter().any(|file| dir.join(own).join(file).is_file())
    };
    let ids = folders(&dir.join(OLD_ADDONS_DIR))?.into_iter().filter(|id| is_id(id));
    Ok(ids.map(|id| Path::new(OLD_ADDONS_DIR).join(id)).filter(is_addon).collect())
}

/// The names of the folders in `folder`; a missing one holds none.
fn folders(folder: &Path) -> io::Result<Vec<String>> {
    let read = match fs::read_dir(folder) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in read {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            names.push(name);
        }
    }
    Ok(names)
}

/// Whether `dir` may be installed into (module doc).
pub fn check_folder(dir: &Path) -> Result<(), Refusal> {
    let Ok(mut read) = fs::read_dir(dir) else { return Ok(()) };
    let is_ours = dir.join(bsp_model::exe::APP).is_file() || dir.join(SETUP_EXE).is_file();
    let only_our_work = |name: &str| name == STAGING_DIR || name == RETIRED_DIR;
    let is_empty = read
        .all(|entry| entry.is_ok_and(|entry| only_our_work(&entry.file_name().to_string_lossy())));
    if is_ours || is_empty { Ok(()) } else { Err(Refusal::ForeignFolder(dir.to_owned())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::AddonPackage;

    fn contents(ids: &[&str]) -> Contents {
        let addons = ids
            .iter()
            .map(|id| {
                let package = AddonPackage {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    line: String::new(),
                    version: "1".to_owned(),
                    bytes: 1,
                };
                ((*id).to_owned(), package)
            })
            .collect();
        let base = vec!["Backspin.exe".into()];
        Contents { base, base_bytes: 1, addons, ..Contents::default() }
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn a_rerun_places_the_wanted_and_removes_the_unwanted_add_ons() {
        let dir = Path::new("x");
        let plan = plan(dir, &contents(&["a", "b", "c"]), &set(&["a", "b"]), &set(&["b", "c"]));
        let plan = plan.unwrap();
        assert_eq!(plan.place, vec!["b".to_owned(), "c".to_owned()]);
        assert_eq!(plan.remove, vec!["a".to_owned()]);
    }

    #[test]
    fn an_installed_add_on_the_payload_lacks_stays_when_wanted_and_an_unknown_one_is_refused() {
        let dir = Path::new("x");
        let kept = plan(dir, &contents(&["a"]), &set(&["old"]), &set(&["old", "a"])).unwrap();
        assert_eq!((kept.place, kept.remove), (vec!["a".to_owned()], Vec::new()));
        assert_eq!(kept.keep, vec!["old".to_owned()]);
        let unknown = plan(dir, &contents(&["a"]), &set(&[]), &set(&["zzz"]));
        assert_eq!(unknown, Err(Refusal::UnknownAddon("zzz".into())));
    }
}
