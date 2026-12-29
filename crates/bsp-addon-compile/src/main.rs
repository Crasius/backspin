//! `Backspin Add-on Compiler.exe`: the one program that links the compiler of add-ons.
//!
//! ```text
//! backspin-addon-compile <addon.wasm> <addon.cwasm>   machine code for the host; the file is whole or not there
//! backspin-addon-compile --setup <addon.wasm>         what the add-on adds, as JSON on standard output
//! ```
//!
//! The host starts it for a module that has no compiled file, or one of another engine; the tool
//! `backspin pack` starts it for both. An error is one line on standard error and exit code 1.
//! `--setup` runs the add-on's `setup` with nobody to answer its questions, as `setup` promises
//! not to depend on them.

use std::error::Error;
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use backspin_contract::clip::Time;
use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, Question};
use backspin_contract::package::Setup;
use bsp_wasm::{Engine, Instance, Limits};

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
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &setup_of(wasm)?)?;
    writeln!(out)?;
    Ok(())
}

fn setup_of(wasm: &Path) -> Result<Setup, Box<dyn Error>> {
    let engine = Engine::new()?;
    let file = std::env::temp_dir().join(format!("backspin-setup-{}.cwasm", std::process::id()));
    std::fs::write(&file, engine.compile(&std::fs::read(wasm)?)?)?;
    let said = say_setup(&engine, &file);
    // The module is unloaded by now; a file left behind lies in the temp folder.
    let _left_behind = std::fs::remove_file(&file);
    said
}

#[expect(unsafe_code, reason = "the compiled file was written by this process a line above")]
fn say_setup(engine: &Engine, file: &Path) -> Result<Setup, Box<dyn Error>> {
    // SAFETY: `setup_of` just compiled it into a file only this process knows.
    let code = unsafe { engine.load(file) }?;
    let mut addon = Instance::new(engine, &code, Limits::default(), nobody)?;
    for said in addon.handle(&ToAddon::Setup)? {
        if let FromAddon::Setup(setup) = said {
            return Ok(*setup);
        }
    }
    Err("the module does not say what it adds; is it built with `backspin::export!`?".into())
}

/// What a question is answered with while a package is made.
fn nobody(question: Question) -> Answer {
    match question {
        Question::Now => Answer::Now(Time(0)),
        Question::Clip(_) => Answer::Clip(None),
        Question::Clips(_) => Answer::Clips(Vec::new()),
        Question::Settings { .. } => Answer::Settings(None),
        Question::Saved(_) => Answer::Saved(None),
        Question::HasSecret(_) => Answer::HasSecret(false),
        Question::Running => Answer::Running(None),
        Question::Words => Answer::Words(None),
        Question::AboutInput(_) => Answer::AboutInput(None),
        Question::Input { .. } => Answer::Input(None),
    }
}
