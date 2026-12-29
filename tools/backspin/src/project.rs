//! The add-ons in reach: crates with `[package.metadata.backspin]`, and folders that are a package
//! already because they have no code (a theme).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use backspin_contract::CONTRACT;
use backspin_contract::icons;
use backspin_contract::package::{Package, is_id};
use bsp_store::packages::PACKAGE_FILE;
use serde_json::Value;

use crate::Result;

/// An add-on as its author has it.
#[derive(Clone, Debug)]
pub(crate) struct Project {
    /// What is known of it without its code: everything but the setup.
    pub(crate) package: Package,
    pub(crate) folder: PathBuf,
    /// Its crate; `None` without code.
    pub(crate) code: Option<Code>,
    /// What its author has to put right first. The others in reach are not held up by it.
    pub(crate) fault: Option<String>,
}

impl Project {
    pub(crate) fn sound(&self) -> Result<&Self> {
        self.fault.clone().map_or(Ok(self), Err)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Code {
    pub(crate) manifest: PathBuf,
    /// The folder its workspace lies in.
    pub(crate) root: PathBuf,
    /// Cargo's folder for what it builds.
    pub(crate) target: PathBuf,
}

/// The add-ons that are meant: the ones named, all of them, or the one we stand in.
pub(crate) fn find(names: &[String], all: bool) -> Result<Vec<Project>> {
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut own = in_reach(&here)?;
    if own.is_empty() {
        return Err("there is no add-on here; `backspin new <name>` makes one".to_owned());
    }
    if all {
        return Ok(own);
    }
    if !names.is_empty() {
        let known = list(&own);
        let found = names.iter().map(|name| {
            let place = own.iter().position(|own| own.package.id == *name);
            place
                .map(|at| own.swap_remove(at))
                .ok_or(format!("there is no add-on `{name}`; there is {known}"))
        });
        return found.collect();
    }
    if let Some(at) = own.iter().position(|own| here.starts_with(&own.folder)) {
        return Ok(vec![own.swap_remove(at)]);
    }
    if own.len() == 1 {
        return Ok(own);
    }
    Err(format!("say which one, or `--all`: there is {}", list(&own)))
}

fn list(own: &[Project]) -> String {
    own.iter().map(|own| own.package.id.as_str()).collect::<Vec<_>>().join(", ")
}

fn in_reach(here: &Path) -> Result<Vec<Project>> {
    // A folder that is a package already, on its own.
    if let Some(folder) = here.ancestors().find(|own| own.join(PACKAGE_FILE).is_file())
        && !folder.join("Cargo.toml").exists()
    {
        return Ok(vec![without_code(folder)]);
    }
    if !here.ancestors().any(|own| own.join("Cargo.toml").is_file()) {
        return Ok(Vec::new());
    }
    let about = metadata(here)?;
    let root = PathBuf::from(text(&about, "workspace_root"));
    let mut own = Vec::new();
    for package in about["packages"].as_array().into_iter().flatten() {
        own.extend(with_code(package, &about));
    }
    for folder in std::fs::read_dir(&root).into_iter().flatten().flatten().map(|own| own.path()) {
        if folder.join(PACKAGE_FILE).is_file() && !folder.join("Cargo.toml").exists() {
            own.push(without_code(&folder));
        }
    }
    own.sort_by(|a, b| a.package.id.cmp(&b.package.id));
    Ok(own)
}

#[expect(clippy::disallowed_methods, reason = "a tool in a terminal has nothing else to do")]
fn metadata(here: &Path) -> Result<Value> {
    let mut cargo = Command::new("cargo");
    cargo.args(["metadata", "--no-deps", "--format-version", "1"]).current_dir(here);
    let done = cargo.stderr(Stdio::inherit()).output();
    let done = done.map_err(|error| format!("cargo does not start: {error}"))?;
    if !done.status.success() {
        return Err("cargo cannot read this project".to_owned());
    }
    serde_json::from_slice(&done.stdout).map_err(|error| error.to_string())
}

/// `None` for a crate that is no add-on, like one that several share.
fn with_code(package: &Value, about: &Value) -> Option<Project> {
    let own = &package["metadata"]["backspin"];
    if own.is_null() {
        return None;
    }
    let manifest = PathBuf::from(text(package, "manifest_path"));
    let folder = manifest.parent().unwrap_or(&manifest).to_owned();
    let id = text(package, "name");
    let mut fault = (!is_id(&id)).then(|| {
        format!(
            "{}: `{id}` is no name for an add-on: small letters and digits, with `-` between words",
            manifest.display()
        )
    });
    let author = [&own["author"], &package["authors"][0], &about["metadata"]["backspin"]["author"]];
    let author = author.iter().find_map(|own| own.as_str()).unwrap_or_default().to_owned();
    let icon = own["icon"].as_str().and_then(|name| {
        let known = icons::ALL.iter().find(|icon| icon.0 == name).cloned();
        if known.is_none() {
            let near = near(name).join(", ");
            fault = Some(format!("{}: no icon `{name}`; near: {near}", manifest.display()));
        }
        known
    });
    let package = Package {
        name: own["name"].as_str().unwrap_or(&id).to_owned(),
        version: text(package, "version"),
        contract: CONTRACT,
        description: text(package, "description"),
        author,
        icon,
        has_code: true,
        id,
        ..Package::default()
    };
    let root = PathBuf::from(text(about, "workspace_root"));
    let target = PathBuf::from(text(about, "target_directory"));
    Some(Project { package, folder, code: Some(Code { manifest, root, target }), fault })
}

/// The icons whose names are the most like `name`.
fn near(name: &str) -> Vec<&'static str> {
    let name = &name.replace('-', "_");
    let mut all: Vec<_> =
        icons::ALL.iter().map(|icon| (distance(name, &icon.0), &*icon.0)).collect();
    all.sort_unstable();
    all.into_iter().take(4).map(|(_, icon)| icon).collect()
}

/// How far two names are apart: by the nearest word of `icon`, then by the whole.
fn distance(name: &str, icon: &str) -> (usize, usize) {
    let words = icon.split('_').map(|word| edits(name, word));
    let whole = edits(name, icon);
    (words.min().unwrap_or(whole).min(whole), whole)
}

/// The letters to add, drop or change that make `b` of `a`.
fn edits(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (line, from) in a.chars().enumerate() {
        let mut before = std::mem::replace(&mut row[0], line + 1);
        for (at, to) in b.chars().enumerate() {
            let changed = before + usize::from(from != to);
            before = row[at + 1];
            row[at + 1] = changed.min(before + 1).min(row[at] + 1);
        }
    }
    row[b.chars().count()]
}

/// A package without code is written by hand; the contract is the tool's to say.
fn without_code(folder: &Path) -> Project {
    let file = folder.join(PACKAGE_FILE);
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let (package, fault) = match by_hand(&file) {
        Ok(own) if is_id(&own.id) && own.id == name => (own, None),
        Ok(own) => (own, Some(format!("its `id` is the name of its folder, `{name}`"))),
        Err(error) => (Package::default(), Some(error)),
    };
    let fault = fault.map(|fault| format!("{}: {fault}", file.display()));
    let package = Package { id: name.into(), contract: CONTRACT, has_code: false, ..package };
    Project { package, folder: folder.to_owned(), code: None, fault }
}

fn by_hand(file: &Path) -> Result<Package> {
    let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn text(of: &Value, name: &str) -> String {
    of[name].as_str().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_icon_is_told_with_the_ones_near_it() {
        assert_eq!(near("trofy")[0], "trophy");
        assert!(near("arrow-dwn").contains(&"arrow_down"));
    }
}
