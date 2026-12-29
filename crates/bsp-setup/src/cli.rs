//! The setup's command line. Without arguments it opens its window; `--uninstall` opens
//! it on the question to uninstall (Apps & Features' Uninstall). `--quiet` runs without a window,
//! for tests and scripted installs, and reports through its exit code and a line on stderr:
//!
//! ```text
//! "Backspin Setup.exe" [--install-dir <dir>] --quiet
//! "Backspin Setup.exe" --uninstall [--install-dir <dir>] --quiet
//! ```
//!
//! Without `--install-dir` the setup uses the folder of the existing install, else the default
//! folder.

use std::ffi::OsString;
use std::path::PathBuf;

/// What a start of the setup asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub dir: Option<PathBuf>,
    pub is_uninstall: bool,
    pub is_quiet: bool,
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
            Some(crate::handover::FROM_ARG) => {
                let from = args.next().ok_or("--handed-over-from needs a program")?;
                parsed.handed_over_from = Some(PathBuf::from(from));
            }
            Some("--uninstall") => parsed.is_uninstall = true,
            Some("--quiet") => parsed.is_quiet = true,
            _ => return Err(format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Result<Args, String> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn the_headless_forms_parse_and_an_unknown_argument_is_refused() {
        let install = args(&["--install-dir", r"C:\x", "--quiet"]).unwrap();
        assert_eq!(install.dir, Some(PathBuf::from(r"C:\x")));
        assert!(install.is_quiet && !install.is_uninstall);
        let uninstall = args(&["--uninstall", "--quiet"]).unwrap();
        assert!(uninstall.is_uninstall && uninstall.is_quiet);
        assert!(args(&["--frobnicate"]).is_err());
        assert!(args(&["--install-dir"]).is_err());
    }
}
