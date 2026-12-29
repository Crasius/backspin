//! One start of the setup: its payload read, the existing install found (the Uninstall entry's
//! folder, if it still holds Backspin), and the headless run ([`run_quiet`]) that the window's
//! buttons also end in.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::t;

use crate::cli::Args;
use crate::host::Host;
use crate::install::{self, Progress};
use crate::layout::{self, Places};
use crate::payload::{Contents, Payload};
use crate::registry;
use crate::uninstall;

/// An install the setup found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Existing {
    pub dir: PathBuf,
    pub version: Option<String>,
}

/// The install the Uninstall entry names, if its folder still holds Backspin.
pub fn existing(host: &dyn Host, places: &Places) -> io::Result<Option<Existing>> {
    let Some(dir) = registry::installed_dir(host.registry(), places)? else { return Ok(None) };
    if !dir.join(bsp_model::exe::APP).is_file() {
        return Ok(None);
    }
    let version = registry::installed_version(host.registry(), places)?;
    Ok(Some(Existing { dir, version }))
}

/// Reads the payload of the setup file `exe`.
pub fn read_payload(exe: &Path) -> io::Result<(Payload, Contents)> {
    let payload = Payload::of_file(exe)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, t!("setup.no_payload")))?;
    let contents = payload.contents()?;
    Ok((payload, contents))
}

/// Runs what `args` ask without a window; the line to report.
pub fn run_quiet(args: &Args, exe: &Path, host: &dyn Host, places: &Places) -> io::Result<String> {
    let (payload, contents) = read_payload(exe)?;
    let found = existing(host, places)?;
    if args.is_uninstall {
        let dir =
            args.dir.clone().or_else(|| found.map(|found| found.dir)).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Backspin is not installed")
            })?;
        uninstall::run(&dir, &contents.base, (host, places))?;
        return Ok(format!("uninstalled {}", dir.display()));
    }
    let dir = args.dir.clone().or_else(|| found.map(|found| found.dir));
    let dir = dir
        .or_else(layout::default_install_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no LOCALAPPDATA folder"))?;
    install::run(&payload, &contents, &dir, (host, places), &mut |_: Progress| {})?;
    Ok(format!("installed {}", dir.display()))
}
