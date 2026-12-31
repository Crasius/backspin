//! One start of the setup: its payload read, the existing install found (the Uninstall entry's
//! folder, if it still holds Backspin), and the headless run ([`run_quiet`]) that the window's
//! buttons also end in.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::cli::Args;
use crate::host::Host;
use crate::install::{self, Progress, Request};
use crate::layout::Places;
use crate::payload::{Contents, Payload};
use crate::plan;
use crate::registry;
use crate::uninstall;

/// An install the setup found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Existing {
    pub dir: PathBuf,
    pub version: Option<String>,
    pub addons: BTreeSet<String>,
    /// The add-ons setups offered before (`registry::offered`).
    pub offered: Option<BTreeSet<String>>,
}

/// The install the Uninstall entry names, if its folder still holds Backspin.
pub fn existing(
    contents: &Contents,
    host: &dyn Host,
    places: &Places,
) -> io::Result<Option<Existing>> {
    let Some(dir) = registry::installed_dir(host.registry(), places)? else { return Ok(None) };
    if !dir.join(bsp_model::exe::APP).is_file() {
        return Ok(None);
    }
    let version = registry::installed_version(host.registry(), places)?;
    let addons = plan::installed_addons(&dir, contents)?;
    let offered = registry::offered(host.registry(), places)?;
    Ok(Some(Existing { dir, version, addons, offered }))
}

/// Reads the payload of the setup file `exe`.
pub fn read_payload(exe: &Path) -> io::Result<(Payload, Contents)> {
    let payload = Payload::of_file(exe)?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "this setup holds no programs (no payload)")
    })?;
    let contents = payload.contents()?;
    Ok((payload, contents))
}

/// Runs what `args` ask without a window; the line to report.
pub fn run_quiet(args: &Args, exe: &Path, host: &dyn Host, places: &Places) -> io::Result<String> {
    let (payload, contents) = read_payload(exe)?;
    let found = existing(&contents, host, places)?;
    if args.is_uninstall {
        let dir =
            args.dir.clone().or_else(|| found.map(|found| found.dir)).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Backspin is not installed")
            })?;
        uninstall::run(&dir, &contents.base, (host, places))?;
        return Ok(format!("uninstalled {}", dir.display()));
    }
    let request = request_for(args, &contents, found.as_ref())?;
    install::run(&payload, &contents, &request, (host, places), &mut |_: Progress| {})?;
    let addons: Vec<&str> = request.addons.iter().map(String::as_str).collect();
    Ok(format!("installed {} addons={}", request.dir.display(), addons.join(",")))
}

/// The folder and the add-ons of a headless install (module `cli`).
fn request_for(args: &Args, contents: &Contents, found: Option<&Existing>) -> io::Result<Request> {
    let dir = match (&args.dir, found) {
        (Some(dir), _) => dir.clone(),
        (None, Some(found)) => found.dir.clone(),
        (None, None) => bsp_store::default_install_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no LOCALAPPDATA folder"))?,
    };
    let addons = match (&args.addons, found) {
        (Some(addons), _) => addons.clone(),
        (None, Some(found)) if install::same_file(&found.dir, &dir) => {
            plan::usual(contents, Some(&found.addons), found.offered.as_ref())
        }
        // A copy no entry names.
        (None, _) if dir.join(bsp_model::exe::APP).is_file() => {
            plan::usual(contents, Some(&plan::installed_addons(&dir, contents)?), None)
        }
        (None, _) => plan::usual(contents, None, None),
    };
    Ok(Request { dir, addons })
}
