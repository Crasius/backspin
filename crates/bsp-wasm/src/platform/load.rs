//! Loading a compiled module.

#![expect(unsafe_code, reason = "a compiled module is machine code; the caller vouches for it")]

use std::path::Path;

use wasmtime::Module;

use crate::instance::prepared;
use crate::{Code, Engine, Unusable};

/// The compiled module in `file`, mapped into memory. A file of another version of the engine is
/// an error, and compiling the module again mends it.
///
/// # Safety
/// The file holds machine code that runs with every right of this process. It must be one that
/// [`Engine::compile`] made, in a folder only this user writes, and stay as it is while the module
/// lives.
pub unsafe fn load(engine: &Engine, file: &Path) -> Result<Code, Unusable> {
    // SAFETY: the caller's promise is the one wasmtime asks for.
    let module = unsafe { Module::deserialize_file(&engine.own, file) };
    prepared(engine, &module?)
}
