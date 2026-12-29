//! Uninstall: the programs stop, every file the setup placed is renamed out of the
//! install folder in one swap ([`crate::swap`]) and then deleted, the folder goes when nothing
//! else is left in it, and the Uninstall entry, the recorder's autostart value and the Start menu
//! shortcut go. The user's settings, library data and clips live in their data folders and the
//! clips folder (rule `desktop`), never here, and are not touched.
//!
//! Only names the setup knows are removed: the base's files, the setup's copy, the folder of the
//! add-ons that came with Backspin and the add-ons from before Backspin 2 (`crate::plan`). A file
//! someone put into the folder keeps it, and the folder, alive.
//!
//! The running setup is never the copy in the folder: a start of that copy hands over to a copy in
//! the temp folder first ([`crate::handover`]), so every file here can go.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_store::packages::SHIPPED_FOLDER;

use crate::host::Host;
use crate::install::programs_in;
use crate::layout::{OLD_ADDONS_DIR, Places, SETUP_EXE};
use crate::plan;
use crate::programs;
use crate::registry;
use crate::swap::{Swap, remove_if_empty};

/// The base's files every version of the setup placed.
const KNOWN_BASE: &[&str] =
    &[bsp_model::exe::APP, bsp_model::exe::RECORDER, "THIRD-PARTY-NOTICES.txt"];

/// Removes the install in `dir`; `base` names the base's files of the running setup's payload.
pub fn run(dir: &Path, base: &[String], (host, places): (&dyn Host, &Places)) -> io::Result<()> {
    let dir = &std::path::absolute(dir)?;
    let old = plan::old_addons(dir)?;
    programs::stop(host, dir, &programs_in(dir, &old)?)?;
    let mut swap = Swap::begin(dir)?;
    // A file in use leaves the install whole; the entries go before the folder does, so whoever
    // waits for the folder to vanish finds them gone too.
    let removed = retire_all(&mut swap, base, &old)
        .and_then(|()| registry::remove(host.registry(), places, dir))
        .and_then(|()| places.shortcut().map_or(Ok(()), |link| remove_file(&link)));
    if let Err(error) = removed {
        let _kept_in_setup_old = swap.roll_back();
        return Err(error);
    }
    swap.commit()?;
    remove_if_empty(&dir.join(OLD_ADDONS_DIR))?;
    remove_if_empty(dir)
}

/// Deletes `file`; a missing one is no error.
fn remove_file(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn retire_all(swap: &mut Swap, base: &[String], old: &[PathBuf]) -> io::Result<()> {
    let mut names: Vec<&str> = KNOWN_BASE.to_vec();
    names.extend(base.iter().map(String::as_str).filter(|name| !KNOWN_BASE.contains(name)));
    names.extend([SETUP_EXE, SHIPPED_FOLDER]);
    for name in names {
        swap.retire(Path::new(name))?;
    }
    for folder in old {
        swap.retire(folder)?;
    }
    Ok(())
}
