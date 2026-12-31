//! The add-ons in reach: crates with `[package.metadata.backspin]`, and folders that are a package
//! already because they have no code (a theme).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use backspin_contract::CONTRACT;
use backspin_contract::icons;
use backspin_contract::package::{PACKAGE_FILE, Package, is_id};
use serde_json::Value;

use crate::Result;
use crate::locales::{self, Home};
use crate::others::Names;
#[cfg(windows)]
use crate::saves::Watched;
#[cfg(windows)]
use crate::stand::Author;

/// An add-on as its author has it.
#[derive(Clone, Debug)]
pub(crate) struct Project {
    /// What is known of it without its code: everything but the setup.
    pub(crate) package: Package,
    pub(crate) folder: PathBuf,
    /// Its crate; `None` without code.
    pub(crate) code: Option<Code>,
    /// The add-ons in reach, itself among them.
    pub(crate) beside: Arc<Names>,
    /// The languages its workspace asks of it, besides English.
    pub(crate) languages: Vec<String>,
    /// What its author has to put right first. The others in reach are not held up by it.
    pub(crate) fault: Option<String>,
}

impl Project {
    pub(crate) fn sound(&self) -> Result<&Self> {
        self.fault.clone().map_or(Ok(self), Err)
    }

    /// Whose views they are, for the one who draws them.
    #[cfg(windows)]
    pub(crate) fn author(&self) -> Author {
        let Package { id, name, .. } = &self.package;
        Author { id: id.clone(), name: name.clone(), folder: self.folder.clone() }
    }

    /// What its author changes: all of its workspace, for what several add-ons share counts too.
    #[cfg(windows)]
    pub(crate) fn watched(&self) -> Watched {
        match &self.code {
            Some(code) => Watched { root: code.root.clone(), target: code.target.clone() },
            None => Watched { root: self.folder.clone(), target: self.folder.join("target") },
        }
    }

    /// Whether it lies in a folder `examples`: `--all` leaves it out, by its name it is made.
    fn is_example(&self) -> bool {
        self.folder.parent().is_some_and(|parent| parent.ends_with("examples"))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Code {
    pub(crate) manifest: PathBuf,
    /// The folder its workspace lies in.
    pub(crate) root: PathBuf,
    /// Cargo's folder for what it builds.
    pub(crate) target: PathBuf,
    /// Itself and the crates it shares code with, for their words.
    pub(crate) homes: Vec<Home>,
}

/// The manifest of the SDK, where the workspace we stand in uses it as a folder and not as a
/// release: then whoever saves here may be the one who works on it.
#[cfg(windows)]
pub(crate) fn sdk() -> Option<PathBuf> {
    let here = std::env::current_dir().ok()?;
    if !here.ancestors().any(|own| own.join("Cargo.toml").is_file()) {
        return None;
    }
    let about = metadata(&here).ok()?;
    let is_sdk = |own: &&Value| own["name"] == "backspin" && own["source"].is_null();
    let own = about["packages"].as_array()?.iter().find(is_sdk)?;
    Some(PathBuf::from(text(own, "manifest_path")))
}

/// The add-ons that are meant: the ones named, all of them but the examples, or the one we stand
/// in.
pub(crate) fn find(names: &[String], all: bool) -> Result<Vec<Project>> {
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut own = in_reach(&here)?;
    if own.is_empty() {
        return Err("there is no add-on here; `backspin new <name>` makes one".to_owned());
    }
    if all {
        own.retain(|own| !own.is_example());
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

pub(crate) fn in_reach(here: &Path) -> Result<Vec<Project>> {
    // A folder that is a package already, on its own.
    if let Some(folder) = here.ancestors().find(|own| own.join(PACKAGE_FILE).is_file())
        && !folder.join("Cargo.toml").exists()
    {
        return Ok(vec![without_code(folder, Vec::new())]);
    }
    if !here.ancestors().any(|own| own.join("Cargo.toml").is_file()) {
        return Ok(Vec::new());
    }
    let about = metadata(here)?;
    let root = PathBuf::from(text(&about, "workspace_root"));
    let mut own = Vec::new();
    let members = about["workspace_members"].as_array().cloned().unwrap_or_default();
    let packages = about["packages"].as_array().into_iter().flatten();
    for package in packages.filter(|own| members.contains(&own["id"])) {
        own.extend(with_code(package, &about));
    }
    for folder in std::fs::read_dir(&root).into_iter().flatten().flatten().map(|own| own.path()) {
        if folder.join(PACKAGE_FILE).is_file() && !folder.join("Cargo.toml").exists() {
            own.push(without_code(&folder, languages(&about)));
        }
    }
    own.sort_by(|a, b| a.package.id.cmp(&b.package.id));
    let names = own.iter().map(|own| (own.package.id.clone(), own.package.name.clone()));
    let names = Arc::new(names.collect::<Names>());
    for own in &mut own {
        own.beside = Arc::clone(&names);
    }
    Ok(own)
}

#[expect(clippy::disallowed_methods, reason = "a tool in a terminal has nothing else to do")]
fn metadata(here: &Path) -> Result<Value> {
    let mut cargo = Command::new("cargo");
    cargo.args(["metadata", "--format-version", "1"]).current_dir(here);
    let done = cargo.stderr(Stdio::inherit()).output();
    let done = done.map_err(|error| format!("cargo does not start: {error}"))?;
    if !done.status.success() {
        return Err("cargo cannot read this project".to_owned());
    }
    serde_json::from_slice(&done.stdout).map_err(|error| error.to_string())
}

/// `languages` under `[workspace.metadata.backspin]`.
fn languages(about: &Value) -> Vec<String> {
    let asked = about["metadata"]["backspin"]["languages"].as_array();
    asked.into_iter().flatten().filter_map(|own| own.as_str().map(str::to_owned)).collect()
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
    let (name, description) = locales::about(&folder, "en");
    let package = Package {
        name: name
            .or_else(|| own["name"].as_str().map(str::to_owned))
            .unwrap_or_else(|| id.clone()),
        version: text(package, "version"),
        contract: CONTRACT,
        description: description.unwrap_or_else(|| text(package, "description")),
        author,
        icon,
        has_code: true,
        id,
        ..Package::default()
    };
    let root = PathBuf::from(text(about, "workspace_root"));
    let target = PathBuf::from(text(about, "target_directory"));
    let homes = homes(&package.id, about);
    let code = Some(Code { manifest, root, target, homes });
    let (beside, languages) = (Arc::default(), languages(about));
    Some(Project { package, folder, code, beside, languages, fault })
}

/// The crate `name` of the workspace and every crate it is built from that brings words.
fn homes(name: &str, about: &Value) -> Vec<Home> {
    let packages: Vec<&Value> = about["packages"].as_array().into_iter().flatten().collect();
    let nodes = about["resolve"]["nodes"].as_array();
    let mut next: Vec<&Value> =
        packages.iter().filter(|own| own["name"] == name).map(|own| &own["id"]).collect();
    let mut met = Vec::new();
    while let Some(id) = next.pop() {
        if met.contains(&id) {
            continue;
        }
        met.push(id);
        let node = nodes.into_iter().flatten().find(|node| node["id"] == *id);
        next.extend(node.and_then(|node| node["dependencies"].as_array()).into_iter().flatten());
    }
    let homes = packages.iter().filter(|own| met.contains(&&own["id"])).map(|own| {
        let manifest = PathBuf::from(text(own, "manifest_path"));
        Home { name: text(own, "name"), folder: manifest.parent().unwrap_or(&manifest).to_owned() }
    });
    homes.filter(|own| own.folder.join(locales::FOLDER).is_dir()).collect()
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
fn without_code(folder: &Path, languages: Vec<String>) -> Project {
    let file = folder.join(PACKAGE_FILE);
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let (package, fault) = match by_hand(&file) {
        Ok(own) if is_id(&own.id) && own.id == name => (own, None),
        Ok(own) => (own, Some(format!("its `id` is the name of its folder, `{name}`"))),
        Err(error) => (Package::default(), Some(error)),
    };
    let fault = fault.map(|fault| format!("{}: {fault}", file.display()));
    let package = Package { id: name.into(), contract: CONTRACT, has_code: false, ..package };
    let (folder, beside) = (folder.to_owned(), Arc::default());
    Project { package, folder, code: None, beside, languages, fault }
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
