//! The paths a run is limited to (`repo-lint [PATH...]`); none means the whole repository.
//!
//! Pass the files a change touched, deleted ones included. A finding on a
//! file is in scope when the file is ([`Scope::covers`]). A folder's finding (RL008) is in scope
//! when the change touched a file directly in that folder ([`Scope::covers_folder`]): adding,
//! removing or moving a file is what changes the folder's count, and the folder itself is never a
//! changed path. Why: a change added the 13th module file to three folders, and a scoped check that
//! kept only findings whose own path was a changed file dropped the folder's finding.

use crate::repo;

pub struct Scope {
    prefixes: Vec<String>,
}

impl Scope {
    /// The scope of `paths`, absolute or relative to `root`, in either slash style.
    pub fn new(root: &str, paths: &[String]) -> Scope {
        let prefixes = paths
            .iter()
            .map(|path| {
                let path = path.replace('\\', "/");
                let path = repo::relative(&path, root).unwrap_or(path);
                path.trim_start_matches("./").trim_end_matches('/').to_owned()
            })
            .filter(|path| !path.is_empty() && path != ".")
            .collect();
        Scope { prefixes }
    }

    /// Whether `path` is one of the scope's paths or lies under one.
    pub fn covers(&self, path: &str) -> bool {
        self.prefixes.is_empty()
            || self.prefixes.iter().any(|prefix| {
                path == prefix
                    || path.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.starts_with('/'))
            })
    }

    /// Whether `dir` is covered, or one of the scope's paths is a file directly in it.
    pub fn covers_folder(&self, dir: &str) -> bool {
        self.covers(dir)
            || self
                .prefixes
                .iter()
                .any(|prefix| prefix.rsplit_once('/').is_some_and(|(parent, _)| parent == dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(paths: &[&str]) -> Scope {
        let paths: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
        Scope::new("D:/repo", &paths)
    }

    #[test]
    fn covers_paths_under_its_prefixes_in_either_slash_style() {
        let scope = scope(&["D:\\repo\\crates\\a\\", "./crates/b/src/x.rs"]);
        assert!(scope.covers("crates/a/src/lib.rs"));
        assert!(scope.covers("crates/b/src/x.rs"));
        assert!(!scope.covers("crates/ab/src/lib.rs"));
        assert!(!scope.covers("crates/b/src"));
        assert!(Scope::new("D:/repo", &[]).covers("anything"));
    }

    #[test]
    fn a_file_added_or_removed_in_a_folder_covers_that_folder_only() {
        // The 13th file a change adds, and a file a move removed (the check passes deleted paths).
        let scope = scope(&["crates/a/src/logic/thirteenth.rs", "crates/b/src/ui/gone.rs"]);
        assert!(scope.covers_folder("crates/a/src/logic"));
        assert!(scope.covers_folder("crates/b/src/ui"));
        assert!(!scope.covers_folder("crates/a/src"), "not the folders above it");
        assert!(!scope.covers_folder("crates/a/src/logic/deeper"));
        assert!(!scope.covers_folder("crates/c/src"));
    }
}
