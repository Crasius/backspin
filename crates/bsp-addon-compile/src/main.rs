//! `Backspin Add-on Compiler.exe`: the one program that links the compiler of add-ons.
//!
//! ```text
//! backspin-addon-compile <addon.wasm> <addon.cwasm>   machine code for the host; the file is whole or not there
//! backspin-addon-compile --setup <addon.wasm>         what the add-on adds, as JSON on standard output
//! ```
//!
//! The host starts it for a module that has no compiled file, or one of another engine; the tool
//! `backspin pack` starts it for both. An error is one line on standard error and exit code 1.

use std::error::Error;
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use bsp_wasm::Engine;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let done = match args.as_slice() {
        [flag, wasm] if flag == "--setup" => print_setup(Path::new(wasm)),
        [wasm, code] => compile(Path::new(wasm), Path::new(code)),
        _ => Err("usage: <addon.wasm> <addon.cwasm> | --setup <addon.wasm>".into()),
    };
    let Err(error) = done else { return ExitCode::SUCCESS };
    // Without a console there is nobody to read it; the exit code says enough then.
    let _unread = writeln!(std::io::stderr(), "{error}");
    ExitCode::FAILURE
}

/// Writes beside the target and renames, so the host never maps half a file.
fn compile(wasm: &Path, code: &Path) -> Result<(), Box<dyn Error>> {
    let made = Engine::new()?.compile(&std::fs::read(wasm)?)?;
    let whole = code.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&whole, made)?;
    std::fs::rename(&whole, code).inspect_err(|_| {
        let _left_behind = std::fs::remove_file(&whole);
    })?;
    Ok(())
}

fn print_setup(wasm: &Path) -> Result<(), Box<dyn Error>> {
    let setup = Engine::new()?.setup_of(&std::fs::read(wasm)?)?;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &setup)?;
    writeln!(out)?;
    Ok(())
}
