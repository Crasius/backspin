//! The first minutes of somebody new, as they are: every kind of add-on is made, its test runs, and
//! it becomes a package. It builds them for real, in a folder of its own below `target`.

use std::path::Path;
use std::process::Command;

/// Runs the tool as an author does; its words.
fn backspin(here: &Path, args: &[&str]) -> String {
    let (is_well, words) = said(here, args);
    assert!(is_well, "backspin {}:\n{words}", args.join(" "));
    words
}

/// The same for what is wrong.
fn refused(here: &Path, args: &[&str]) -> String {
    let (is_well, words) = said(here, args);
    assert!(!is_well, "backspin {} found nothing:\n{words}", args.join(" "));
    words
}

#[expect(clippy::disallowed_methods, reason = "a test waits for what it starts")]
fn said(here: &Path, args: &[&str]) -> (bool, String) {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_cargo-backspin"));
    tool.args(args).current_dir(here).env_remove("BACKSPIN_CALLED");
    // All of them share what they build.
    tool.env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("built"));
    let done = tool.output().expect("the tool starts");
    let words = [done.stdout, done.stderr].map(|own| String::from_utf8_lossy(&own).into_owned());
    (done.status.success(), words.concat())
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
        for file in ["addon.json", "addon.wasm", "locales/de.json"] {
            assert!(own.join("packed").join(&name).join(file).is_file(), "{name}: {file}");
        }
    }
    let package = std::fs::read_to_string(here.join("my-wall/packed/my-wall/addon.json")).unwrap();
    assert!(package.contains(r#"title": "Nach Tag""#), "it says itself in German too:\n{package}");
    let german = here.join("my-wall/locales/de.json");
    let words = std::fs::read_to_string(&german).unwrap().replace("by_day", "by_dya");
    std::fs::write(&german, words).unwrap();
    let said = refused(&here.join("my-wall"), &["test"]);
    assert!(said.contains("my-wall: locales: de: `by_day` is missing"), "{said}");
    backspin(&here, &["new", "my-colors", "theme"]);
    backspin(&here.join("my-colors"), &["pack", "--to", "packed"]);
    assert!(here.join("my-colors/packed/my-colors/addon.json").is_file());
}
