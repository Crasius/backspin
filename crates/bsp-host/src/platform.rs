//! Loading an add-on's machine code.

#![expect(unsafe_code, reason = "a compiled module is machine code of this PC")]

use std::path::Path;

use bsp_wasm::{Code, Engine};

/// The compiled module in `file`, which must be the work of our own compiler: from the program
/// folder or from the cache of the host (`code`, which alone calls this).
pub(crate) fn load(engine: &Engine, file: &Path) -> Result<Code, String> {
    // SAFETY: only this user writes to either folder, and a new version of a file gets a new name.
    unsafe { bsp_wasm::load(engine, file) }.map_err(|error| error.to_string())
}
