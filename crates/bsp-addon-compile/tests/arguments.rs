//! What the program does with arguments it does not know.

#![expect(clippy::disallowed_methods, reason = "it waits for the program it starts")]

use std::process::Command;

#[test]
fn an_argument_it_does_not_know_ends_it_with_a_line() {
    for args in [&["--help"][..], &[], &["--setup", "a.wasm", "more"]] {
        let mut compiler = Command::new(env!("CARGO_BIN_EXE_backspin-addon-compile"));

        let ended = compiler.args(args).output().unwrap();

        assert!(!ended.status.success(), "{args:?}");
        let said = String::from_utf8(ended.stderr).unwrap();
        assert!(said.starts_with("usage: ") && said.lines().count() == 1, "{args:?}: {said}");
    }
}
