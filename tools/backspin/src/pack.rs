//! A package on the disk: what others install and what ships in `addons2`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use backspin_contract::package::{Package, Permission, SettingKind, Setup};
use backspin_contract::place::{Contribution, Place};
use bsp_store::packages::{CODE_FILE, COMPILED_FILE, PACKAGE_FILE};
use bsp_wasm::Engine;

use crate::build::{self, Speed};
use crate::project::Project;
use crate::{Result, complain, say};

/// What a package takes along as it lies in the add-on's folder.
const FOLDERS: &[&str] = &["pictures", "words", "game"];

/// Builds `projects` and writes a package for each: into `to`, or beside what cargo builds.
pub(crate) fn pack(projects: &[Project], to: Option<&Path>) -> Result {
    let all: Vec<_> = projects.iter().collect();
    let engine = Engine::new().map_err(|error| error.to_string())?;
    let mut left = Vec::new();
    // Together, what they share is built once. When one does not build, the others still can.
    let together = build::modules(&all, Speed::Small);
    if together.is_err() && projects.len() == 1 {
        return together.map(|_| ());
    }
    for own in projects {
        let alone = if together.is_ok() {
            Ok(())
        } else {
            build::modules(&[own], Speed::Small).map(|_| ())
        };
        if let Err(error) = alone.and_then(|()| pack_one(&engine, own, to)) {
            complain(format!("{}: {error}", own.package.id));
            left.push(own.package.id.as_str());
        }
    }
    if left.is_empty() { Ok(()) } else { Err(format!("no package of {}", left.join(", "))) }
}

/// The package of one add-on whose module is built.
fn pack_one(engine: &Engine, own: &Project, to: Option<&Path>) -> Result {
    let made = make(engine, own, build::module_of(own, Speed::Small)?.as_deref())?;
    let to = to.map_or_else(|| beside(own), Path::to_owned).join(&own.package.id);
    let compiled = made.module.as_ref().map(|wasm| engine.compile(wasm)).transpose();
    let compiled = compiled.map_err(|error| error.to_string())?;
    made.write_whole(&to, compiled.as_deref())?;
    say(made.told(&to));
    Ok(())
}

/// `target/packages`, or the folder itself for a package without code.
fn beside(own: &Project) -> PathBuf {
    let target = own.code.as_ref().map(|code| code.target.clone());
    target.unwrap_or_else(|| own.folder.join("target")).join("packages")
}

/// A package before it is written.
pub(crate) struct Made {
    pub(crate) package: Package,
    module: Option<Vec<u8>>,
    folder: PathBuf,
}

/// Asks the module what it adds and puts the package together.
pub(crate) fn make(engine: &Engine, own: &Project, module: Option<&Path>) -> Result<Made> {
    let mut package = own.package.clone();
    let mut wasm = None;
    if let Some(file) = module {
        let read = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
        package.setup = engine.setup_of(&read).map_err(|error| error.to_string())?;
        wasm = Some(read);
    } else {
        let problems = package.setup.problems();
        if !problems.is_empty() {
            return Err(problems.join("\n       "));
        }
    }
    Ok(Made { package, module: wasm, folder: own.folder.clone() })
}

impl Made {
    /// Writes it beside `to` and puts it there when it is whole. `compiled` is the module for this
    /// kind of PC; a host makes it itself where there is none.
    pub(crate) fn write_whole(&self, to: &Path, compiled: Option<&[u8]>) -> Result {
        let new = to.with_extension("new");
        let write = || {
            remove(&new)?;
            fs::create_dir_all(&new)?;
            self.write_into(&new)?;
            if let Some(compiled) = compiled {
                fs::write(new.join(COMPILED_FILE), compiled)?;
            }
            remove(to)?;
            fs::rename(&new, to)
        };
        write().map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => {
                format!("{} is in use; close the Backspin that runs from there", to.display())
            }
            _ => format!("{}: {error}", to.display()),
        })
    }

    /// Everything but the compiled module, over what is there.
    pub(crate) fn write_into(&self, to: &Path) -> io::Result<()> {
        for name in FOLDERS {
            let from = self.folder.join(name);
            if from.is_dir() {
                remove(&to.join(name))?;
                copy(&from, &to.join(name))?;
            }
        }
        if let Some(wasm) = &self.module {
            fs::write(to.join(CODE_FILE), wasm)?;
        }
        let mut json = serde_json::to_vec_pretty(&self.package)?;
        json.push(b'\n');
        fs::write(to.join(PACKAGE_FILE), json)
    }

    /// Tells one package from the next: the files it takes along by size and time.
    pub(crate) fn print(&self) -> Vec<u8> {
        let mut print = serde_json::to_vec(&self.package).unwrap_or_default();
        print.extend(self.module.iter().flatten());
        let mut folders: Vec<_> = FOLDERS.iter().map(|name| self.folder.join(name)).collect();
        while let Some(folder) = folders.pop() {
            for item in fs::read_dir(folder).into_iter().flatten().flatten() {
                match item.metadata() {
                    Ok(about) if about.is_dir() => folders.push(item.path()),
                    about => {
                        print.extend(format!("{about:?}{}", item.path().display()).into_bytes())
                    }
                }
            }
        }
        print
    }

    /// What the author reads: the size, what it adds and what it may.
    fn told(&self, to: &Path) -> String {
        let own = &self.package;
        let size = self
            .module
            .as_ref()
            .map_or("no code".to_owned(), |wasm| format!("{} KB", wasm.len().div_ceil(1024)));
        let adds = adds(&own.setup).into_iter().map(|line| format!("  adds  {line}"));
        let wishes = own.setup.permissions.iter();
        let may = wishes.map(|wish| format!("  may   {}, {}", may(&wish.permission), wish.reason));
        let head = format!("\n{} {}  ({size})", own.name, own.version);
        let to = format!("  in    {}", to.display());
        let lines: Vec<_> =
            std::iter::once(head).chain(adds).chain(may).chain(std::iter::once(to)).collect();
        lines.join("\n")
    }
}

fn adds(setup: &Setup) -> Vec<String> {
    let mut lines: Vec<_> = setup.contributions.iter().map(added).collect();
    if !setup.settings.is_empty() {
        let secrets = setup.settings.iter();
        let secrets = secrets.filter(|own| matches!(own.kind, SettingKind::Secret { .. })).count();
        let kept = if secrets == 0 { "" } else { ", secrets kept by Windows" };
        lines.push(format!("settings ({}{kept})", setup.settings.len()));
    }
    lines.extend(setup.provides.iter().map(|name| format!("the interface {name}, for others")));
    lines
}

fn added(own: &Contribution) -> String {
    let place = match &own.place {
        Place::Page => "a page",
        Place::Sheet => "a sheet",
        Place::Status => "a word in the head of the window",
        Place::Command => "a command",
        Place::FirstStart => "a step of the first start",
        Place::Wall => "a way to group the wall",
        Place::WallHead | Place::ShownHead => "a head above the wall",
        Place::Card => "something on a clip's card",
        Place::Rail => "a section beside the wall",
        Place::WallTool => "a button above the wall",
        Place::ClipMenu => "an entry in a clip's menu",
        Place::Details => "a part of a clip's details",
        Place::GroupMenu => "an entry in a group's menu",
        Place::PlayerPanel => "a panel beside the player",
        Place::Moments => "moments on the timeline",
        Place::Lane => "a lane under the timeline",
        Place::Overlay => "a layer over the picture",
        Place::Settings => "a page of settings",
        Place::GameSettings => "a part of a game's settings",
        Place::Quick => "a row of the quick settings",
        Place::Tray => "an entry in the tray's menu",
        Place::Storage => "a storage for clips",
        Place::Region(name) => return format!("{} in the region {name}", own.title),
    };
    let title = if own.title.is_empty() { String::new() } else { format!(": {}", own.title) };
    let game = own.game.as_ref().map(|game| format!(" (for {game})")).unwrap_or_default();
    format!("{place}{title}{game}")
}

fn may(own: &Permission) -> String {
    match own {
        Permission::Internet(host) => format!("reach {host}"),
        Permission::SendClips => "send clips".to_owned(),
        Permission::Files(root) => format!("read {root}"),
        Permission::HomeNetwork => "offer a clip in the home network".to_owned(),
        Permission::ChangeClips => "change clips".to_owned(),
        Permission::MakeClips => "make clips".to_owned(),
        Permission::DeleteClips => "delete clips".to_owned(),
        Permission::Record => "record".to_owned(),
        Permission::Sound => "hear the sound of a clip, the microphone too".to_owned(),
        Permission::Input => "see the keys and the mouse of a clip".to_owned(),
        Permission::Game => "say what happens in the game".to_owned(),
        Permission::Storage => "keep clips elsewhere".to_owned(),
    }
}

/// Removes a folder of ours; one that is not there is fine.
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
        let target = to.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy(&item.path(), &target)?;
        } else {
            fs::copy(item.path(), target)?;
        }
    }
    Ok(())
}
