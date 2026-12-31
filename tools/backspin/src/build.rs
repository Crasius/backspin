//! Cargo's part: a module from the code, and the tests.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::project::{Code, Project};
use crate::{Result, complain, say};

const TARGET: &str = "wasm32-wasip1";
pub(crate) const NO_BUILD: &str = "it does not build; it says above where";

/// The stack is memory an add-on holds from its start, a megabyte by default for each one that
/// runs. An eighth is far more than any of ours uses; one that overflows it stops with a trap.
const STACK: &str = "target.wasm32-wasip1.rustflags=[\"-Clink-arg=-zstack-size=131072\"]";

/// How a module is built.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speed {
    /// Small and fast to load, for a package.
    Small,
    /// Built soon, for `dev`.
    Soon,
}

impl Speed {
    /// What cargo calls the folder it builds into.
    fn folder(self) -> &'static str {
        match self {
            Self::Small => "release",
            Self::Soon => "debug",
        }
    }
}

/// Builds the modules of `projects`. All of them lie in one workspace, so cargo builds what they
/// share once.
pub(crate) fn modules(projects: &[&Project], speed: Speed) -> Result {
    let with_code: Vec<_> = projects.iter().filter(|own| own.code.is_some()).collect();
    let Some(first) = with_code.first().and_then(|own| own.code.as_ref()) else { return Ok(()) };
    let mut cargo = cargo(first, "build");
    cargo.args(["--lib", "--target", TARGET, "--config", STACK]);
    match speed {
        Speed::Small => cargo.arg("--release"),
        // Without them a module is ten times the size and takes longer to load than to build.
        Speed::Soon => {
            let quick = ["profile.dev.opt-level=1", "profile.dev.debug=false"];
            cargo.args(quick.iter().flat_map(|own| ["--config", own]))
        }
    };
    for own in &with_code {
        cargo.args(["-p", &own.package.id]);
    }
    if succeeds(&mut cargo)? {
        return Ok(());
    }
    Err(if has_target() {
        NO_BUILD.to_owned()
    } else {
        format!("add-ons are built for {TARGET}; get it once: rustup target add {TARGET}")
    })
}

/// The module cargo built for `own`; `None` without code.
pub(crate) fn module_of(own: &Project, speed: Speed) -> Result<Option<PathBuf>> {
    let Some(code) = &own.code else { return Ok(None) };
    let file = format!("{}.wasm", own.package.id.replace('-', "_"));
    let file = own.target.join(TARGET).join(speed.folder()).join(file);
    if file.is_file() {
        return Ok(Some(file));
    }
    let manifest = code.manifest.display();
    Err(format!("{manifest}: `[lib]` needs crate-type = [\"cdylib\", \"rlib\"]"))
}

/// Whether the target is installed; asked only when something failed.
#[expect(clippy::disallowed_methods, reason = "a tool in a terminal has nothing else to do")]
fn has_target() -> bool {
    let listed = Command::new("rustup").args(["target", "list", "--installed"]).output();
    // Without rustup the compiler's own words have to do.
    listed.map_or(true, |own| String::from_utf8_lossy(&own.stdout).contains(TARGET))
}

/// Runs the tests of `projects`. What would stop a package is said first.
pub(crate) fn test(projects: &[Project]) -> Result {
    let faults: Vec<_> = projects.iter().filter_map(|own| own.fault.as_ref()).collect();
    faults.iter().for_each(complain);
    let Some(first) = projects.iter().find_map(|own| own.code.as_ref()) else {
        if faults.is_empty() {
            say("Nothing to test: it has no code.");
        }
        return match faults.len() {
            0 => Ok(()),
            _ => Err("there is no package before the above is right".to_owned()),
        };
    };
    let names = projects.iter().filter(|own| own.code.is_some()).map(|own| &*own.package.id);
    run_tests(first, &names.collect::<Vec<_>>(), None)?;
    match faults.len() {
        0 => Ok(()),
        _ => Err("there is no package before the above is right".to_owned()),
    }
}

/// Builds the tests of `names`, then runs them: a line that does not compile is no failed test.
fn run_tests(code: &Code, names: &[&str], shots: Option<&Path>) -> Result {
    let test = || {
        let mut cargo = cargo(code, "test");
        cargo.args(names.iter().flat_map(|name| ["-p", name]));
        cargo
    };
    if !succeeds(test().arg("--no-run"))? {
        return Err(NO_BUILD.to_owned());
    }
    let mut cargo = test();
    if let Some(folder) = shots {
        cargo.env(backspin::test::SHOTS, folder);
    }
    if succeeds(&mut cargo)? {
        return Ok(());
    }
    Err("a test failed; it says above which".to_owned())
}

/// Runs the tests of `own`, which leave the views they show in `folder`.
pub(crate) fn test_with_shots(own: &Project, folder: &Path) -> Result {
    let Some(code) = &own.code else { return Ok(()) };
    run_tests(code, &[&own.package.id], Some(folder))
}

/// Runs the tests of the crate at `manifest`, all of them or those called like `only`, and has them
/// leave the views they show in `folder`. What went wrong comes back in place of being printed: a
/// view is there all the same when a test failed behind it.
#[cfg(windows)]
#[expect(clippy::disallowed_methods, reason = "the thread that builds has nothing else to do")]
pub(crate) fn hand_over(manifest: &Path, only: Option<&str>, folder: &Path) -> Result {
    let mut cargo = Command::new("cargo");
    // Without the examples in its docs, which show nothing and take the longest.
    cargo.args(["test", "--quiet", "--no-fail-fast", "--lib", "--tests", "--manifest-path"]);
    cargo.arg(manifest).args(only).env(backspin::test::SHOTS, folder);
    cargo.current_dir(manifest.parent().unwrap_or(manifest));
    let done = cargo.output().map_err(|error| format!("cargo does not start: {error}"))?;
    if done.status.success() {
        return Ok(());
    }
    let [errors, tests] = [&done.stderr, &done.stdout].map(|own| String::from_utf8_lossy(own));
    Err(what_failed(&errors, &tests))
}

/// What of cargo's words says why: the compiler's errors without its warnings, or what the tests
/// that failed said.
#[cfg(windows)]
fn what_failed(errors: &str, tests: &str) -> String {
    let (errors, tests) = (errors.replace("\r\n", "\n"), tests.replace("\r\n", "\n"));
    if let Some((_, said)) = tests.split_once("\nfailures:\n") {
        // The list of names that follows says nothing new.
        let said = said.split("\nfailures:\n").next().unwrap_or(said);
        return said.trim().to_owned();
    }
    let blocks = errors.split("\n\n").map(str::trim_end);
    let own: Vec<&str> = blocks.filter(|own| own.trim_start().starts_with("error")).collect();
    if own.is_empty() { errors.trim().to_owned() } else { own.join("\n\n") }
}

/// `cargo <verb>` in the workspace of `code`, where its settings hold.
fn cargo(code: &Code, verb: &str) -> Command {
    let mut cargo = Command::new("cargo");
    cargo.arg(verb).current_dir(&code.root);
    cargo.arg("--manifest-path").arg(&code.manifest);
    cargo
}

#[expect(clippy::disallowed_methods, reason = "a tool in a terminal has nothing else to do")]
fn succeeds(cargo: &mut Command) -> Result<bool> {
    let done = cargo.status().map_err(|error| format!("cargo does not start: {error}"))?;
    Ok(done.success())
}

#[cfg(all(test, windows))]
mod tests {
    use super::what_failed;

    #[test]
    fn an_error_is_told_without_the_warnings_around_it() {
        let words = "warning: unused variable: `a`\r\n --> src\\lib.rs:3:9\r\n\r\n\
                     error[E0425]: cannot find value `b`\r\n --> src\\lib.rs:4:5\r\n\r\n\
                     error: could not compile `clip-goal`";
        let told = what_failed(words, "");
        assert!(told.starts_with("error[E0425]") && told.contains("lib.rs:4:5"), "{told}");
        assert!(told.ends_with("could not compile `clip-goal`") && !told.contains("unused"));
        assert_eq!(what_failed("cargo has no words for it\n", ""), "cargo has no words for it");
    }

    #[test]
    fn a_test_that_failed_is_told_in_its_own_words() {
        let tests = "running 2 tests\n.F\nfailures:\n\n---- tests::more stdout ----\n\
                     nothing is called `More`\n\n\nfailures:\n    tests::more\n\ntest result: FAILED.";
        let told = what_failed("error: test failed, to rerun pass `--lib`", tests);
        assert_eq!(told, "---- tests::more stdout ----\nnothing is called `More`");
    }
}
