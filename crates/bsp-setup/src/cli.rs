//! The setup's command line. Without arguments it opens its window; `--uninstall` opens
//! it on the question to uninstall (Apps & Features' Uninstall). `--quiet` runs without a window,
//! for tests and scripted installs, and reports through its exit code and a line on stderr:
//!
//! ```text
//! "Backspin Setup.exe" [--install-dir <dir>] [--addons <id,...>] --quiet
//! "Backspin Setup.exe" --uninstall [--install-dir <dir>] --quiet
//! ```
//!
//! `--background` opens the window without the focus, for a script that operates it, as the app's does.
//!
//! Without `--install-dir` the setup uses the folder of the existing install, else the default
//! folder; without `--addons` a first install has all add-ons, and a rerun keeps the installed ones and
//! adds the new ones (`crate::plan`). `--addons` names exactly the ones that are there afterwards, so
//! `--addons ""` removes every one of them. An add-on is also known by the id it had before
//! Backspin 2 (`cloud-s3`, `share`).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;

use backspin_contract::package::is_id;

use crate::plan::package_of;

/// What a start of the setup asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub dir: Option<PathBuf>,
    pub addons: Option<BTreeSet<String>>,
    pub is_uninstall: bool,
    pub is_quiet: bool,
    pub is_background: bool,
    /// The setup this copy was handed over from (`crate::handover`).
    pub handed_over_from: Option<PathBuf>,
}

/// Parses the arguments after the program's name.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--install-dir") => {
                let dir = args.next().ok_or("--install-dir needs a folder")?;
                parsed.dir = Some(PathBuf::from(dir));
            }
            Some("--addons") => {
                let list = args.next().ok_or("--addons needs a list of ids")?;
                let list = list.to_str().ok_or("--addons: the list is not Unicode")?.to_owned();
                parsed.addons = Some(ids(&list)?);
            }
            Some(crate::handover::FROM_ARG) => {
                let from = args.next().ok_or("--handed-over-from needs a program")?;
                parsed.handed_over_from = Some(PathBuf::from(from));
            }
            Some("--uninstall") => parsed.is_uninstall = true,
            Some("--quiet") => parsed.is_quiet = true,
            Some("--background") => parsed.is_background = true,
            _ => return Err(format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    Ok(parsed)
}

fn ids(list: &str) -> Result<BTreeSet<String>, String> {
    let ids: BTreeSet<String> =
        list.split(',').map(str::trim).filter(|id| !id.is_empty()).map(package_of).collect();
    match ids.iter().find(|id| !is_id(id)) {
        Some(bad) => Err(format!("--addons: \"{bad}\" is not an add-on id")),
        None => Ok(ids),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Result<Args, String> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn the_headless_forms_parse_and_an_empty_add_on_list_means_none() {
        let install = args(&["--install-dir", r"C:\x", "--addons", "share, cloud-s3", "--quiet"]);
        let install = install.unwrap();
        assert_eq!(install.dir, Some(PathBuf::from(r"C:\x")));
        assert_eq!(
            install.addons.unwrap().into_iter().collect::<Vec<_>>(),
            ["network-share", "s3-storage"]
        );
        assert!(install.is_quiet && !install.is_uninstall);
        assert_eq!(args(&["--addons", ""]).unwrap().addons, Some(BTreeSet::new()));
        let uninstall = args(&["--uninstall", "--quiet"]).unwrap();
        assert!(uninstall.is_uninstall && uninstall.is_quiet && uninstall.addons.is_none());
        assert!(!uninstall.is_background && args(&["--background"]).unwrap().is_background);
    }

    #[test]
    fn unknown_arguments_and_bad_ids_are_refused() {
        assert!(args(&["--frobnicate"]).is_err());
        assert!(args(&["--install-dir"]).is_err());
        assert!(args(&["--addons", "../evil"]).is_err());
    }
}
