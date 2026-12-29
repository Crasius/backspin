//! Cargo's part: a module from the code, and the tests.

use std::path::PathBuf;
use std::process::Command;

use crate::project::{Code, Project};
use crate::{Result, say};

const TARGET: &str = "wasm32-wasip1";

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

/// Builds the modules of `projects`, each with its file. All of them lie in one workspace, so
/// cargo builds what they share once.
pub(crate) fn modules<'a>(
    projects: &[&'a Project],
    speed: Speed,
) -> Result<Vec<(&'a Project, PathBuf)>> {
    let with_code = projects.iter().filter_map(|own| Some((*own, own.code.as_ref()?)));
    let with_code: Vec<_> = with_code.collect();
    let Some((_, first)) = with_code.first() else { return Ok(Vec::new()) };
    let mut cargo = cargo(first, "build");
    cargo.args(["--lib", "--target", TARGET, "--config", STACK]);
    let folder = match speed {
        Speed::Small => {
            cargo.arg("--release");
            "release"
        }
        Speed::Soon => {
            // Without them a module is ten times the size and takes longer to load than to build.
            cargo.args([
                "--config",
                "profile.dev.opt-level=1",
                "--config",
                "profile.dev.debug=false",
            ]);
            "debug"
        }
    };
    for (own, _) in &with_code {
        cargo.args(["-p", &own.package.id]);
    }
    if !succeeds(&mut cargo)? {
        return Err(if has_target() {
            "it does not build; the compiler says above where".to_owned()
        } else {
            format!("add-ons are built for {TARGET}; get it once: rustup target add {TARGET}")
        });
    }
    let built = first.target.join(TARGET).join(folder);
    let modules = with_code.iter().map(|(own, _)| {
        let file = built.join(format!("{}.wasm", own.package.id.replace('-', "_")));
        if file.is_file() {
            return Ok((*own, file));
        }
        let manifest = own.folder.join("Cargo.toml");
        Err(format!("{}: `[lib]` needs crate-type = [\"cdylib\", \"rlib\"]", manifest.display()))
    });
    modules.collect()
}

/// Whether the target is installed; asked only when something failed.
#[expect(clippy::disallowed_methods, reason = "a tool in a terminal has nothing else to do")]
fn has_target() -> bool {
    let listed = Command::new("rustup").args(["target", "list", "--installed"]).output();
    // Without rustup the compiler's own words have to do.
    listed.map_or(true, |own| String::from_utf8_lossy(&own.stdout).contains(TARGET))
}

/// Runs the tests of `projects`.
pub(crate) fn test(projects: &[Project]) -> Result {
    let Some(first) = projects.iter().find_map(|own| own.code.as_ref()) else {
        say("Nothing to test: it has no code.");
        return Ok(());
    };
    let mut cargo = cargo(first, "test");
    for own in projects.iter().filter(|own| own.code.is_some()) {
        cargo.args(["-p", &own.package.id]);
    }
    if succeeds(&mut cargo)? {
        Ok(())
    } else {
        Err("a test failed; it says above which".to_owned())
    }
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
