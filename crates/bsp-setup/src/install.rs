//! An install, a change of the add-ons and an update of the base are one operation:
//! [`plan`] says what changes, the programs of the folder stop
//! ([`crate::programs`]), the new files are unpacked into the staging folder, the swap renames
//! them in ([`crate::swap`]), and only then do the registry entry and the shortcut follow. An
//! add-on that goes takes the update of it along that lies in the user's folder. A failure before
//! the swap's end leaves the folder as it was; the recorder starts again in every case if it ran.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use bsp_store::packages;
use bsp_store::packages::arriving::put_back;

use crate::host::Host;
use crate::layout::{ADDONS_DIR, OLD_ADDONS_DIR, Places, SETUP_EXE};
use crate::payload::{Contents, Payload, Place};
use crate::plan::{self, Plan};
use crate::programs;
use crate::registry;
use crate::swap::{self, Swap};

/// What an operation is doing, for the progress view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// Closing the running programs.
    Stopping,
    /// Unpacking: the fraction of the bytes done.
    Copying(f32),
    /// Moving the files into place and writing the entries.
    Finishing,
}

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub dir: PathBuf,
    pub addons: BTreeSet<String>,
}

/// Installs or changes the install `request` names from `payload` (whose `contents` were read).
pub fn run(
    payload: &Payload,
    contents: &Contents,
    request: &Request,
    (host, places): (&dyn Host, &Places),
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    // The entry, the shortcut and the next run read the folder back: always a full path.
    let dir = &std::path::absolute(&request.dir)?;
    plan::check_folder(dir).map_err(|refusal| io::Error::other(refusal.to_string()))?;
    let installed = plan::installed_addons(dir)?;
    let plan = plan::plan(dir, contents, &installed, &request.addons)
        .map_err(|refusal| io::Error::other(refusal.to_string()))?;
    let (old, gone) = (plan::old_addons(dir)?, plan::left_over(contents, &plan)?);
    fs::create_dir_all(dir)?;
    progress(Progress::Stopping);
    let stopped = programs::stop(host, dir, &programs_in(dir, &old)?)?;
    let swapped = place(payload, contents, (&plan, &old), progress);
    // Before the host is back: it would take the update for the add-on.
    if let (Ok(()), Some(user)) = (&swapped, &places.user) {
        // The host may have been ended with one of them on its way.
        put_back(user);
        let ids = gone.iter().filter_map(|folder| folder.file_name()?.to_str());
        ids.for_each(|id| packages::remove_update(user, id));
    }
    let restarted = programs::restart(host, dir, stopped);
    swapped?;
    let bytes = folder_bytes(dir)?;
    let version = env!("CARGO_PKG_VERSION");
    registry::write_entry(host.registry(), places, &registry::entry(dir, version, bytes))?;
    if let Some(link) = places.shortcut() {
        host.write_shortcut(&link, &dir.join(bsp_model::exe::APP))?;
    }
    restarted
}

/// Unpacks and swaps in what `plan` places, removes what it removes and the `old` add-ons.
fn place(
    payload: &Payload,
    contents: &Contents,
    (plan, old): (&Plan, &[PathBuf]),
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let mut swap = Swap::begin(&plan.dir)?;
    let result = stage(payload, contents, plan, swap.staging(), progress)
        .and_then(|()| swap_in(&mut swap, contents, (plan, old)));
    progress(Progress::Finishing);
    match result {
        Ok(()) => {
            // The install is complete; a retired file that cannot be deleted yet is removed by
            // the next run (`Swap::begin`), so its failure is not the install's.
            let _leftover_removed_next_run = swap.commit();
            swap::remove_if_empty(&plan.dir.join(OLD_ADDONS_DIR))
        }
        Err(error) => {
            let _kept_in_setup_old = swap.roll_back();
            Err(error)
        }
    }
}

/// Unpacks the base with its add-ons and the placed ones into `staging`, and copies the setup
/// itself there (it never runs from the install folder, `crate::handover`).
fn stage(
    payload: &Payload,
    contents: &Contents,
    plan: &Plan,
    staging: &Path,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let total = contents.base_bytes
        + plan.place.iter().filter_map(|id| contents.addons.get(id)).map(|p| p.bytes).sum::<u64>();
    let mut done = 0_u64;
    let mut entries = payload.entries()?;
    while let Some(header) = entries.next_file()? {
        let place = Place::of(&header.path)?;
        if let Place::Addon { id, .. } = &place
            && !contents.always.contains(id)
            && !plan.place.contains(id)
        {
            continue;
        }
        let target = staging.join(place.relative());
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = BufWriter::new(File::create(&target)?);
        done += entries.copy_body(&mut out)?;
        out.flush()?;
        #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
        let fraction = if total == 0 { 1.0 } else { done as f32 / total as f32 };
        progress(Progress::Copying(fraction.min(1.0)));
    }
    entries.finish()?;
    fs::copy(payload.file(), staging.join(SETUP_EXE))?;
    Ok(())
}

/// Renames the staged items in and the removed add-ons out.
fn swap_in(
    swap: &mut Swap,
    contents: &Contents,
    (plan, old): (&Plan, &[PathBuf]),
) -> io::Result<()> {
    let mut items: Vec<PathBuf> = contents.base.iter().map(PathBuf::from).collect();
    items.push(PathBuf::from(SETUP_EXE));
    let addons = contents.always.iter().chain(&plan.place);
    items.extend(addons.map(|id| Path::new(ADDONS_DIR).join(id)));
    for item in &items {
        swap.retire(item)?;
        swap.bring_in(item)?;
    }
    for folder in plan::left_over(contents, plan)?.iter().chain(old) {
        swap.retire(folder)?;
    }
    Ok(())
}

/// The programs in the `folders` of `dir`: every `.exe` in them.
pub fn programs_in(dir: &Path, folders: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut programs = Vec::new();
    for folder in folders {
        for entry in fs::read_dir(dir.join(folder))? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe")) {
                programs.push(path);
            }
        }
    }
    Ok(programs)
}

/// Whether two paths name the same file (case and form as Windows compares them).
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// The bytes of every file under `dir`, for the entry's estimated size.
fn folder_bytes(dir: &Path) -> io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        total += if kind.is_dir() { folder_bytes(&entry.path())? } else { entry.metadata()?.len() };
    }
    Ok(total)
}
