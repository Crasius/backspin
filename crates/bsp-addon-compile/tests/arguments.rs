//! What the program does with its arguments.

#![expect(clippy::disallowed_methods, reason = "it waits for the program it starts")]

use std::fs;
use std::io::Write as _;
use std::process::{Command, Stdio};

/// The host gives it the bytes whose digest names the result, for the file may be another by then.
#[test]
fn a_module_on_standard_input_becomes_the_same_code_as_one_in_a_file() {
    let folder = std::env::temp_dir().join(format!("bsp-addon-compile-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let [module, of_file, of_input] =
        ["a.wasm", "file.cwasm", "input.cwasm"].map(|own| folder.join(own));
    // The smallest module there is: its header.
    let bytes = b"\0asm\x01\0\0\0";
    fs::write(&module, bytes).unwrap();
    let compiler = || Command::new(env!("CARGO_BIN_EXE_backspin-addon-compile"));

    assert!(compiler().arg(&module).arg(&of_file).status().unwrap().success());
    let mut started = compiler().arg("-").arg(&of_input).stdin(Stdio::piped()).spawn().unwrap();
    started.stdin.take().unwrap().write_all(bytes).unwrap();
    assert!(started.wait().unwrap().success());

    let [of_file, of_input] = [of_file, of_input].map(|own| fs::read(own).unwrap());
    fs::remove_dir_all(&folder).unwrap();
    let is_same = of_input == of_file;
    assert!(is_same, "{} and {} bytes", of_input.len(), of_file.len());
}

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
