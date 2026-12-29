//! What stands in an install folder. It must be empty, missing or an install of Backspin (its app's
//! program is there), because uninstall removes the folder: a folder of other files is refused up
//! front ([`check_folder`]).
//!
//! Before Backspin 2 each add-on was a program of its own in `addons\<id>\`, and an add-on the user
//! uninstalled left its folder with a renamed manifest until nobody ran it. Every run takes those
//! folders away ([`old_addons`]): the add-ons that came after them take over what the user had set
//! up (`bsp_host`).

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use backspin_contract::package::is_id;
use bsp_i18n::t;

use crate::layout::{OLD_ADDONS_DIR, RETIRED_DIR, SETUP_EXE, STAGING_DIR};

/// What made a folder in `addons\` an add-on, installed or uninstalled.
const OLD_MANIFESTS: [&str; 2] = ["addon.json", "addon.json.uninstalled"];

/// Why a run cannot start: the folder holds files and no Backspin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignFolder(pub PathBuf);

impl fmt::Display for ForeignFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&t!("refusal.foreign_folder", folder = self.0.display().to_string()))
    }
}

/// The folders of the add-ons from before Backspin 2 in `dir`, relative to it (module doc).
pub fn old_addons(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let listing = match fs::read_dir(dir.join(OLD_ADDONS_DIR)) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in listing {
        let entry = entry?;
        let is_addon = OLD_MANIFESTS.iter().any(|file| entry.path().join(file).is_file());
        if is_addon && entry.file_name().to_str().is_some_and(is_id) {
            found.push(Path::new(OLD_ADDONS_DIR).join(entry.file_name()));
        }
    }
    Ok(found)
}

/// Whether `dir` may be installed into (module doc).
pub fn check_folder(dir: &Path) -> Result<(), ForeignFolder> {
    let Ok(mut read) = fs::read_dir(dir) else { return Ok(()) };
    let is_ours = dir.join(bsp_model::exe::APP).is_file() || dir.join(SETUP_EXE).is_file();
    let only_our_work = |name: &str| name == STAGING_DIR || name == RETIRED_DIR;
    let is_empty = read
        .all(|entry| entry.is_ok_and(|entry| only_our_work(&entry.file_name().to_string_lossy())));
    if is_ours || is_empty { Ok(()) } else { Err(ForeignFolder(dir.to_owned())) }
}
