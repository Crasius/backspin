//! The first minutes of somebody new, as they are: every kind of add-on is made, its test runs, and
//! it becomes a package. It builds them for real, in a folder of its own below `target`.

use std::path::Path;
use std::process::Command;

/// Runs the tool as an author does; its words.
fn backspin(here: &Path, args: &[&str]) -> String {
    let (is_fine, words) = ends(here, args);
    assert!(is_fine, "backspin {}:\n{words}", args.join(" "));
    words
}

/// The same for what is wrong.
fn refused(here: &Path, args: &[&str]) -> String {
    let (is_fine, words) = ends(here, args);
    assert!(!is_fine, "backspin {} found nothing:\n{words}", args.join(" "));
    words
}

/// The names of the files in a package in one file.
fn inside(file: &Path) -> Vec<String> {
    let file = std::fs::File::open(file).expect("the tool wrote it");
    let zip = zip::ZipArchive::new(file).expect("it is a zip");
    zip.file_names().map(|own| own.expect("it has a name").into_owned()).collect()
}

/// Whether it was fine, and its words.
#[expect(clippy::disallowed_methods, reason = "a test waits for what it starts")]
fn ends(here: &Path, args: &[&str]) -> (bool, String) {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_cargo-backspin"));
    tool.args(args).current_dir(here).env_remove("BACKSPIN_CALLED");
    // The add-ons of whoever runs this are not looked at.
    tool.env("BACKSPIN_PROFILE", "first-minutes");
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
    let kinds =
        [("page", "page"), ("wall", "wall"), ("clip", "clip menu"), ("command", "Ctrl+Shift+L")];
    for (kind, adds) in kinds {
        let name = format!("my-{kind}");
        assert!(backspin(&here, &["new", &name, kind]).contains("cargo backspin test"));
        let own = here.join(&name);
        // The versions this repository builds with, so nothing new comes from the internet.
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addons/Cargo.lock");
        std::fs::copy(lock, own.join("Cargo.lock")).unwrap();
        backspin(&own, &["test"]);
        let packed = backspin(&own, &["pack", "--to", "packed"]);
        assert!(packed.contains(adds), "{packed}");
        let files = inside(&own.join("packed").join(format!("{name}-0.1.0.bspaddon")));
        assert_eq!(
            files,
            ["addon.json", "addon.wasm", "locales/de.json", "locales/es.json"],
            "{name}"
        );
    }
    backspin(&here.join("my-wall"), &["pack", "--folders", "--to", "packed"]);
    let folder = here.join("my-wall/packed/my-wall");
    assert!(folder.join("addon.cwasm").is_file(), "for this PC, as the shipped ones have it");
    let package = std::fs::read_to_string(folder.join("addon.json")).unwrap();
    assert!(package.contains(r#"title": "Nach Tag""#), "it says itself in German too:\n{package}");
    let german = here.join("my-wall/locales/de.json");
    let words = std::fs::read_to_string(&german).unwrap().replace("by_day", "by_dya");
    std::fs::write(&german, words).unwrap();
    let said = refused(&here.join("my-wall"), &["test"]);
    assert!(said.contains("error: locales/de.json: `by_day` is missing"), "{said}");

    // What an author does without a thought costs no user their key.
    let own = here.join("my-command");
    let code = std::fs::read_to_string(own.join("src/lib.rs")).unwrap();
    std::fs::write(own.join("src/lib.rs"), code.replace("fn look_back", "fn go_back")).unwrap();
    let said = refused(&own, &["test"]);
    assert!(said.contains("it does not build") && !said.contains("a test failed"), "{said}");
    let setup = "fn setup(app: &mut Setup<Self>) {";
    let with =
        format!("{setup} app.goes_with(\"my-wall\", \"1.0\", \"to show the day around it\");");
    let code = code.replace("look_back(", "go_back(").replace("::look_back", "::go_back");
    std::fs::write(own.join("src/lib.rs"), code.replace(setup, &with)).unwrap();
    let said = backspin(&own, &["pack", "--to", "packed"]);
    assert!(said.contains(r#"with `.id("command-look-back")`"#), "{said}");
    // The other one is in no project of its author and not on this PC.
    assert!(said.contains("  with  my-wall 1.0, to show the day around it"), "{said}");
    assert!(said.contains("nobody here knows what `my-wall` is called"), "{said}");
    backspin(&here, &["new", "my-colors", "theme"]);
    backspin(&here.join("my-colors"), &["pack", "--to", "packed"]);
    assert_eq!(inside(&here.join("my-colors/packed/my-colors-0.1.0.bspaddon")), ["addon.json"]);

    // One with a fault is told, and holds up no other.
    let own = here.join("my-page");
    std::fs::create_dir_all(own.join("bad-colors")).unwrap();
    std::fs::write(own.join("bad-colors/addon.json"), "{").unwrap();
    let (is_fine, words) = ends(&own, &["pack", "--all", "--to", "again"]);
    assert!(!is_fine && words.contains("no package of bad-colors"), "{words}");
    assert!(own.join("again/my-page-0.1.0.bspaddon").is_file());

    let manifest = std::fs::read_to_string(own.join("Cargo.toml")).unwrap();
    let icon = manifest.lines().find(|line| line.starts_with("icon")).unwrap();
    let manifest = manifest.replace(icon, "icon = \"trofy\"");
    std::fs::write(own.join("Cargo.toml"), manifest).unwrap();
    let (is_fine, words) = ends(&own, &["test"]);
    assert!(!is_fine && words.contains("no icon `trofy`; near: trophy"), "{words}");
}
