//! What the program does with arguments: nothing but say no.

#![expect(clippy::disallowed_methods, reason = "it waits for the program it starts")]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn an_argument_ends_it_before_it_touches_a_folder() {
    // Never the user's own profile, also when it does not refuse.
    let profile = format!("arguments-{}", std::process::id());
    let mut host = Command::new(env!("CARGO_BIN_EXE_backspin-host"));

    let ended = host.arg("--help").env("BACKSPIN_PROFILE", &profile).output().unwrap();

    assert!(!ended.status.success());
    let said = String::from_utf8(ended.stderr).unwrap();
    assert!(said.contains("`--help`") && said.lines().count() == 1, "{said}");
    for root in ["LOCALAPPDATA", "APPDATA"] {
        let folder = PathBuf::from(std::env::var_os(root).unwrap());
        assert!(!folder.join(format!("Backspin-{profile}")).exists(), "{root}");
    }
}
