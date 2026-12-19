//! The repository as the rules see it: its root, its Rust files (tracked plus untracked and not
//! ignored, so new files count before they are committed), the workspace crates from
//! `cargo metadata`, what the base binaries and the add-ons' programs link from `cargo tree`
//! (module `links`), and files at
//! a base revision for the shrink-only checks. Third-party code
//! vendored under a `vendor/` folder keeps its upstream style, so the rules skip it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::boundary::base::BASE_ROOTS;
use crate::boundary::decoders::addon_roots;
use crate::boundary::links::{Links, TREE_ARGS};

/// A failure to read the repository; the tool exits with 2.
#[derive(Debug)]
pub struct RepoError(pub String);

impl From<std::io::Error> for RepoError {
    fn from(error: std::io::Error) -> RepoError {
        RepoError(format!("cannot write: {error}"))
    }
}

/// One direct dependency of a member, merged over its kinds and targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDependency {
    /// The package name (a `package = "..."` rename resolved).
    pub name: String,
    /// Every declaration is a dev-dependency (none is normal or build).
    pub dev_only: bool,
}

#[cfg(test)]
impl CrateDependency {
    pub fn new(name: &str, dev_only: bool) -> CrateDependency {
        CrateDependency { name: name.to_owned(), dev_only }
    }
}

/// One workspace member from `cargo metadata`.
pub struct Crate {
    pub name: String,
    /// Repo-relative directory, forward slashes.
    pub dir: String,
    /// Direct dependencies by package name, any kind (normal, dev, build) and any target, sorted.
    pub dependencies: Vec<CrateDependency>,
    /// Target root files (repo-relative) and whether they are test or bench targets.
    pub roots: Vec<(String, bool)>,
}

pub struct Repo {
    pub root: PathBuf,
    /// Repo-relative paths of every `.rs` file, forward slashes, sorted.
    pub rust_files: Vec<String>,
    /// Repo-relative folders that hold a `.module-budget` file.
    pub budget_folders: Vec<String>,
    /// Repo-relative `crates/<name>/Cargo.toml` files git knows, members or not.
    pub crate_manifests: Vec<String>,
    pub crates: Vec<Crate>,
    /// What the base binaries link, external crates included (module `links`).
    pub links: Links,
    /// What the add-ons' programs link, all of them in one resolve: their features unify there,
    /// which can only add packages, so a ban on a package misses none (RL020).
    pub addon_links: Links,
}

impl Repo {
    pub fn open() -> Result<Repo, RepoError> {
        let top = run("git", &["rev-parse", "--show-toplevel"], None)?;
        let root = PathBuf::from(top.trim());
        let listing = run(
            "git",
            &["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            Some(&root),
        )?;
        let present: Vec<&str> = listing
            .split('\0')
            .filter(|path| !is_vendored(path) && root.join(path).is_file())
            .collect();
        let mut rust_files: Vec<String> = present
            .iter()
            .filter(|path| Path::new(path).extension().is_some_and(|ext| ext == "rs"))
            .map(|path| (*path).to_owned())
            .collect();
        rust_files.sort();
        rust_files.dedup();
        let mut budget_folders: Vec<String> = present
            .iter()
            .filter_map(|path| path.strip_suffix("/.module-budget"))
            .map(str::to_owned)
            .collect();
        budget_folders.sort();
        budget_folders.dedup();
        let mut crate_manifests: Vec<String> = present
            .iter()
            .filter(|path| is_crate_manifest(path))
            .map(|path| (*path).to_owned())
            .collect();
        crate_manifests.sort();
        let metadata =
            run("cargo", &["metadata", "--format-version", "1", "--no-deps"], Some(&root))?;
        let crates = parse_metadata(&metadata, &slashed(&root))?;
        let base: Vec<&str> = BASE_ROOTS
            .iter()
            .copied()
            .filter(|name| crates.iter().any(|c| c.name == *name))
            .collect();
        let links = tree_of(&base, &root)?;
        let addon_links = tree_of(&addon_roots(&crates), &root)?;
        Ok(Repo { root, rust_files, budget_folders, crate_manifests, crates, links, addon_links })
    }

    pub fn read(&self, path: &str) -> Result<String, RepoError> {
        std::fs::read_to_string(self.root.join(path))
            .map_err(|error| RepoError(format!("{path}: {error}")))
    }

    /// The working-tree file, or `None` when it does not exist.
    pub fn read_optional(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.root.join(path)).ok()
    }

    /// The file at `revision`, or `None` when it does not exist there.
    pub fn read_at(&self, revision: &str, path: &str) -> Option<String> {
        run("git", &["show", &format!("{revision}:{path}")], Some(&self.root)).ok()
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "CLI tool: its only thread waits for git and cargo by design; there is no UI to block"
)]
fn run(program: &str, args: &[&str], dir: Option<&Path>) -> Result<String, RepoError> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let output =
        command.output().map_err(|error| RepoError(format!("cannot run {program}: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(RepoError(format!("{program} {} failed: {}", args.join(" "), stderr.trim())));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| RepoError(format!("{program} printed non-UTF-8 output")))
}

/// Whether `path` is the manifest of a crate folder directly under `crates/`.
fn is_crate_manifest(path: &str) -> bool {
    path.strip_prefix("crates/")
        .and_then(|rest| rest.strip_suffix("/Cargo.toml"))
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// Whether `path` (repo-relative, forward slashes) lies under a `vendor/` folder.
fn is_vendored(path: &str) -> bool {
    path.split('/').rev().skip(1).any(|folder| folder == "vendor")
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// What the members `roots` link, built together ([`TREE_ARGS`]); empty for no roots.
fn tree_of(roots: &[&str], root: &Path) -> Result<Links, RepoError> {
    if roots.is_empty() {
        return Ok(Links::default());
    }
    let mut tree = vec!["tree"];
    for member in roots {
        tree.extend(["-p", member]);
    }
    tree.extend(TREE_ARGS);
    Links::parse(&run("cargo", &tree, Some(root))?)
}

/// Turns an absolute path from cargo into a repo-relative one with forward slashes.
pub fn relative(path: &str, root: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let root = root.trim_end_matches('/');
    let head = path.get(..root.len())?;
    let rest = path.get(root.len()..)?;
    (head.eq_ignore_ascii_case(root) && rest.starts_with('/'))
        .then(|| rest.trim_start_matches('/').to_owned())
}

/// The workspace members of a `cargo metadata` document.
pub fn parse_metadata(json: &str, root: &str) -> Result<Vec<Crate>, RepoError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| RepoError(format!("cargo metadata: bad JSON: {error}")))?;
    let packages = value["packages"]
        .as_array()
        .ok_or_else(|| RepoError("cargo metadata: no packages".into()))?;
    let members: Vec<&str> = value["workspace_members"]
        .as_array()
        .ok_or_else(|| RepoError("cargo metadata: no workspace_members".into()))?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut crates = Vec::new();
    for package in packages {
        if !package["id"].as_str().is_some_and(|id| members.contains(&id)) {
            continue;
        }
        let name = package["name"].as_str().unwrap_or_default().to_owned();
        let manifest = package["manifest_path"].as_str().unwrap_or_default();
        let manifest = relative(manifest, root).ok_or_else(|| {
            RepoError(format!("cargo metadata: {name} lives outside the repository"))
        })?;
        let dir = manifest.trim_end_matches("Cargo.toml").trim_end_matches('/').to_owned();
        let dependencies = package["dependencies"]
            .as_array()
            .map(|deps| merge_dependencies(deps))
            .unwrap_or_default();
        let roots = package["targets"]
            .as_array()
            .map(|targets| target_roots(targets, root))
            .unwrap_or_default();
        crates.push(Crate { name, dir, dependencies, roots });
    }
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(crates)
}

/// Merges the declarations of one package (normal, dev, build, per target) into one entry each.
fn merge_dependencies(deps: &[Value]) -> Vec<CrateDependency> {
    let mut merged: BTreeMap<String, CrateDependency> = BTreeMap::new();
    for dep in deps {
        let Some(name) = dep["name"].as_str() else { continue };
        let is_dev = dep["kind"].as_str() == Some("dev");
        let entry = merged
            .entry(name.to_owned())
            .or_insert_with(|| CrateDependency { name: name.to_owned(), dev_only: true });
        entry.dev_only &= is_dev;
    }
    merged.into_values().collect()
}

fn target_roots(targets: &[Value], root: &str) -> Vec<(String, bool)> {
    targets
        .iter()
        .filter_map(|target| {
            let path = relative(target["src_path"].as_str()?, root)?;
            let kinds = target["kind"].as_array()?;
            let is_test = kinds.iter().any(|kind| matches!(kind.as_str(), Some("test" | "bench")));
            Some((path, is_test))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_ignore_slash_style_and_drive_case() {
        assert_eq!(
            relative("D:\\Dev\\Repo\\crates\\a\\Cargo.toml", "d:/Dev/Repo").as_deref(),
            Some("crates/a/Cargo.toml")
        );
        assert_eq!(relative("/home/me/repo-other/x.rs", "/home/me/repo"), None);
    }

    #[test]
    fn skips_vendored_paths_only() {
        assert!(is_vendored("crates/bsp-media/vendor/mp4/src/lib.rs"));
        assert!(is_vendored("vendor/x/lib.rs"));
        assert!(!is_vendored("crates/bsp-app/src/vendor.rs"));
        assert!(!is_vendored("crates/vendors/src/lib.rs"));
    }

    #[test]
    fn crate_manifests_sit_directly_under_crates() {
        assert!(is_crate_manifest("crates/bsp-model/Cargo.toml"));
        assert!(!is_crate_manifest("crates/bsp-model/fuzz/Cargo.toml"));
        assert!(!is_crate_manifest("tools/repo-lint/Cargo.toml"));
        assert!(!is_crate_manifest("crates/Cargo.toml"));
    }

    #[test]
    fn reads_members_dependencies_and_target_roots() {
        let json = r#"{"workspace_members":["b#0.1.0"],
            "packages":[{"id":"b#0.1.0","name":"b","manifest_path":"/r/crates/b/Cargo.toml",
            "dependencies":[{"name":"serde","kind":null,"features":["derive"]},{"name":"a","kind":"dev","features":[]},
                            {"name":"serde","kind":"build","features":["rc"]}],
            "targets":[{"kind":["lib"],"src_path":"/r/crates/b/src/lib.rs"},
                       {"kind":["test"],"src_path":"/r/crates/b/tests/flow.rs"}]},
            {"id":"serde#1.0.0","name":"serde","manifest_path":"/home/.cargo/serde/Cargo.toml",
             "dependencies":[],"targets":[]}]}"#;
        let crates = parse_metadata(json, "/r").expect("valid metadata");
        assert_eq!(crates.len(), 1, "an external package is no member");
        let only = crates.first().expect("one crate");
        assert_eq!((only.name.as_str(), only.dir.as_str()), ("b", "crates/b"));
        assert_eq!(
            only.dependencies,
            [CrateDependency::new("a", true), CrateDependency::new("serde", false)]
        );
        assert_eq!(
            only.roots,
            [
                ("crates/b/src/lib.rs".to_owned(), false),
                ("crates/b/tests/flow.rs".to_owned(), true)
            ]
        );
    }
}
