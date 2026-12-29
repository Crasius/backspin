//! The add-ons in reach: crates with `[package.metadata.backspin]`, and folders that are a package
//! already because they have no code (a theme).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use backspin_contract::CONTRACT;
use backspin_contract::package::{Package, is_id};
use bsp_store::packages::PACKAGE_FILE;
use serde_json::Value;

use crate::Result;
use crate::locales::{self, Home};

/// An add-on as its author has it.
#[derive(Clone, Debug)]
pub(crate) struct Project {
    /// What is known of it without its code: everything but the setup.
    pub(crate) package: Package,
    pub(crate) folder: PathBuf,
    /// Its crate; `None` without code.
    pub(crate) code: Option<Code>,
    /// The languages its workspace asks of it, besides English.
    pub(crate) languages: Vec<String>,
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

pub(crate) fn in_reach(here: &Path) -> Result<Vec<Project>> {
    // A folder that is a package already, on its own.
    if let Some(folder) = here.ancestors().find(|own| own.join(PACKAGE_FILE).is_file())
        && !folder.join("Cargo.toml").exists()
    {
        return Ok(vec![without_code(folder, Vec::new())?]);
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
        own.extend(with_code(package, &about)?);
    }
    for folder in std::fs::read_dir(&root).into_iter().flatten().flatten().map(|own| own.path()) {
        if folder.join(PACKAGE_FILE).is_file() && !folder.join("Cargo.toml").exists() {
            own.push(without_code(&folder, languages(&about))?);
        }
    }
    own.sort_by(|a, b| a.package.id.cmp(&b.package.id));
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
fn with_code(package: &Value, about: &Value) -> Result<Option<Project>> {
    let own = &package["metadata"]["backspin"];
    if own.is_null() {
        return Ok(None);
    }
    let manifest = PathBuf::from(text(package, "manifest_path"));
    let folder = manifest.parent().unwrap_or(&manifest).to_owned();
    let id = text(package, "name");
    if !is_id(&id) {
        return Err(format!(
            "{}: `{id}` is no name for an add-on: small letters and digits, with `-` between words",
            manifest.display()
        ));
    }
    let author = [&own["author"], &package["authors"][0], &about["metadata"]["backspin"]["author"]];
    let author = author.iter().find_map(|own| own.as_str()).unwrap_or_default().to_owned();
    let icon = own["icon"].as_str().map(|name| {
        let known = backspin_contract::icons::ALL.iter().find(|icon| icon.0 == name);
        known.cloned().ok_or_else(|| format!("{}: there is no icon `{name}`", manifest.display()))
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
        icon: icon.transpose()?,
        has_code: true,
        id,
        ..Package::default()
    };
    let root = PathBuf::from(text(about, "workspace_root"));
    let target = PathBuf::from(text(about, "target_directory"));
    let homes = homes(&package.id, about);
    let code = Some(Code { manifest, root, target, homes });
    Ok(Some(Project { package, folder, code, languages: languages(about) }))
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

/// A package without code is written by hand; the contract is the tool's to say.
fn without_code(folder: &Path, languages: Vec<String>) -> Result<Project> {
    let file = folder.join(PACKAGE_FILE);
    let place = |error: String| format!("{}: {error}", file.display());
    let bytes = std::fs::read(&file).map_err(|error| place(error.to_string()))?;
    let package: Package =
        serde_json::from_slice(&bytes).map_err(|error| place(error.to_string()))?;
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    if !is_id(&package.id) || package.id != name {
        return Err(place(format!("its `id` is the name of its folder, `{name}`")));
    }
    let package = Package { contract: CONTRACT, has_code: false, ..package };
    Ok(Project { package, folder: folder.to_owned(), code: None, languages })
}

fn text(of: &Value, name: &str) -> String {
    of[name].as_str().unwrap_or_default().to_owned()
}
