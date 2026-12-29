//! The first minutes of somebody new, as they are: every kind of add-on is made, its test runs, and
//! it becomes a package. It builds them for real, in a folder of its own below `target`.

use std::path::Path;
use std::process::Command;

/// Runs the tool as an author does; its words.
#[expect(clippy::disallowed_methods, reason = "a test waits for what it starts")]
fn backspin(here: &Path, args: &[&str]) -> String {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_cargo-backspin"));
    tool.args(args).current_dir(here).env_remove("BACKSPIN_CALLED");
    // All of them share what they build.
    tool.env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("built"));
    let done = tool.output().expect("the tool starts");
    let words = [done.stdout, done.stderr].map(|own| String::from_utf8_lossy(&own).into_owned());
    let words = words.concat();
    assert!(done.status.success(), "backspin {}:\n{words}", args.join(" "));
    words
}

#[test]
fn every_kind_of_add_on_is_made_tested_and_packed() {
    let here = Path::new(env!("CARGO_TARGET_TMPDIR")).join("first-minutes");
    let _none = std::fs::remove_dir_all(&here);
    std::fs::create_dir_all(&here).unwrap();
    for (kind, adds) in [("page", "Page"), ("wall", "Wall"), ("command", "Clip menu")] {
        let name = format!("my-{kind}");
        assert!(backspin(&here, &["new", &name, kind]).contains("cargo backspin test"));
        let own = here.join(&name);
        // The versions this repository builds with, so nothing new comes from the internet.
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addons/Cargo.lock");
        std::fs::copy(lock, own.join("Cargo.lock")).unwrap();
        backspin(&own, &["test"]);
        let packed = backspin(&own, &["pack", "--to", "packed"]);
        assert!(packed.to_lowercase().contains(&adds.to_lowercase()), "{packed}");
        for file in ["addon.json", "addon.wasm"] {
            assert!(own.join("packed").join(&name).join(file).is_file(), "{name}: {file}");
        }
    }
    backspin(&here, &["new", "my-colors", "theme"]);
    backspin(&here.join("my-colors"), &["pack", "--to", "packed"]);
    assert!(here.join("my-colors/packed/my-colors/addon.json").is_file());
}
