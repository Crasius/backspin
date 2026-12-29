//! Cargo's part: a module from the code, and the tests.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::project::{Code, Project};
use crate::{Result, complain, say};

const TARGET: &str = "wasm32-wasip1";
const NO_BUILD: &str = "it does not build; it says above where";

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
    let file = code.target.join(TARGET).join(speed.folder()).join(file);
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
