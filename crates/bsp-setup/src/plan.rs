//! What a run changes, as plain data: the base is always placed (the setup's version
//! replaces what is there), every add-on the user wants that the payload carries is placed, an
//! installed add-on the user no longer wants is removed, and an installed add-on this payload
//! does not carry stays as it is when wanted.
//!
//! The install folder must be empty, missing or an install of Backspin (its app's program is
//! there), because uninstall removes the folder: a folder of other files is refused up front.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_addon::manifest::MANIFEST_FILE;

use crate::layout::{ADDONS_DIR, RETIRED_DIR, SETUP_EXE, STAGING_DIR};
use crate::payload::Contents;

/// The changes of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub dir: PathBuf,
    /// Add-ons placed from the payload, new or replaced.
    pub place: Vec<String>,
    /// Installed add-ons removed.
    pub remove: Vec<String>,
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
            Self::UnknownAddon(id) => write!(f, "this setup holds no add-on \"{id}\""),
            Self::ForeignFolder(dir) => write!(
                f,
                "{} already holds other files; pick an empty folder or the folder of Backspin",
                dir.display()
            ),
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
    Ok(Plan { dir: dir.to_owned(), place, remove })
}

/// The add-ons installed in `dir`: the folders of `addons\` with a manifest.
pub fn installed_addons(dir: &Path) -> io::Result<BTreeSet<String>> {
    let folder = dir.join(ADDONS_DIR);
    let read = match fs::read_dir(&folder) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error),
    };
    let mut ids = BTreeSet::new();
    for entry in read {
        let entry = entry?;
        let Ok(id) = entry.file_name().into_string() else { continue };
        if bsp_addon::is_id(&id) && entry.path().join(MANIFEST_FILE).is_file() {
            ids.insert(id);
        }
    }
    Ok(ids)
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
        Contents { base: vec!["Backspin.exe".into()], base_bytes: 1, addons }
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
        let unknown = plan(dir, &contents(&["a"]), &set(&[]), &set(&["zzz"]));
        assert_eq!(unknown, Err(Refusal::UnknownAddon("zzz".into())));
    }
}
