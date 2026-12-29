//! The door to an add-on's module (`backspin::wasm` is its other side).
//!
//! - [`Engine`]: one configuration for whoever compiles a module and whoever runs it; wasmtime
//!   refuses a compiled file whose settings differ. A compiled file is machine code of ours, so
//!   only a file [`Engine::compile`] made is ever loaded ([`Engine::load`], Safety).
//! - [`Instance`]: a module at work on the thread that made it: [`Instance::handle`] gives it a
//!   message and takes everything that came of it; its questions go to a function of the host.
//! - `wasi`: the few system functions Rust's library calls: randomness, the clock, a line to
//!   standard error, which lands in the log. No file, no environment, no socket. A function that
//!   is not there ends the call that needed it.
//!
//! # What an instance can cost
//! - **Memory**: at most [`Limits::memory`], and tables of a fixed size beside it; a module that
//!   asks for more gets none and usually ends itself. A system function works inside that memory:
//!   no number a module names makes the host set aside memory of its own.
//! - **Time**: a call that worked for [`Limits::work`] of *processor* time ends. The wall clock
//!   would end innocent calls on a busy PC \[measured: 50 ms of it passed while a call only waited
//!   for a core\]. A clock thread counts [`TICK`] while a call runs and sleeps for good while none
//!   does, so an idle host costs nothing.
//! - **Stack**: [`STACK`] for its own code; a module that goes deeper ends with a trap, never the
//!   process.

mod clock;
mod instance;
#[cfg(windows)]
mod platform;
#[cfg(feature = "compile")]
mod setup;
mod wasi;

use std::path::Path;
use std::time::Duration;

#[cfg(feature = "compile")]
use backspin_contract::package::Setup;
use wasmtime::{Config, Module};

pub use instance::{Instance, Limits, Trap};
#[cfg(windows)]
pub use platform::thread_time;

/// How often a running call is looked at.
pub const TICK: Duration = Duration::from_millis(50);
/// The stack a module's code may use. The thread it runs on needs this and room for the host's
/// own calls: [`THREAD_STACK`].
pub const STACK: usize = 512 * 1024;
/// The stack of a thread that runs an instance.
pub const THREAD_STACK: usize = STACK + 512 * 1024;

/// Compiles, loads and runs modules; cheap to clone.
#[derive(Clone)]
pub struct Engine {
    own: wasmtime::Engine,
    clock: clock::Clock,
}

/// A module ready to run.
#[derive(Clone)]
pub struct Code(Module);

/// A module that does not load or compile.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Unusable(String);

impl From<wasmtime::Error> for Unusable {
    fn from(error: wasmtime::Error) -> Self {
        Self(format!("{error:#}"))
    }
}

/// Only the tool that packs add-ons runs on another system, and it bounds nothing by this.
#[cfg(not(windows))]
pub fn thread_time() -> std::time::Duration {
    std::time::Duration::ZERO
}

impl Engine {
    pub fn new() -> Result<Self, Unusable> {
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.max_wasm_stack(STACK);
        // A memory grows in place inside address space alone; nothing is committed ahead.
        config.memory_reservation(1 << 32);
        #[cfg(feature = "compile")]
        config.cranelift_opt_level(wasmtime::OptLevel::Speed);
        let own = wasmtime::Engine::new(&config)?;
        let ticking = own.clone();
        let clock = clock::Clock::new(move || ticking.increment_epoch());
        Ok(Self { own, clock })
    }

    /// The module as machine code of this PC, for [`Engine::load`].
    #[cfg(feature = "compile")]
    pub fn compile(&self, wasm: &[u8]) -> Result<Vec<u8>, Unusable> {
        Ok(self.own.precompile_module(wasm)?)
    }

    /// The module compiled in place, for a program that has the compiler.
    #[cfg(feature = "compile")]
    pub fn module(&self, wasm: &[u8]) -> Result<Code, Unusable> {
        Ok(Code(Module::new(&self.own, wasm)?))
    }

    /// What the add-on `wasm` adds: runs its `setup` on two PCs that have nothing in common, and
    /// refuses one that does not say the same on both, or something the app cannot use.
    #[cfg(feature = "compile")]
    pub fn setup_of(&self, wasm: &[u8]) -> Result<Setup, Unusable> {
        setup::ask(self, &self.module(wasm)?)
    }

    /// [`Engine::setup_of`] for a package that is being made: shows every place once too, and
    /// refuses a view that stops, or that writes where it may only read. Behind it stands the same
    /// `setup` for a user of each of `languages`.
    #[cfg(feature = "compile")]
    pub fn try_out(
        &self,
        wasm: &[u8],
        languages: &[backspin_contract::op::Words],
    ) -> Result<(Setup, Vec<Setup>), Unusable> {
        let code = self.module(wasm)?;
        let setup = setup::ask(self, &code)?;
        setup::try_places(self, &code, &setup)?;
        let theirs = languages.iter().map(|words| setup::ask_in(self, &code, words));
        Ok((setup, theirs.collect::<Result<_, _>>()?))
    }

    /// The compiled module in `file`, mapped into memory. A file of another version of the
    /// engine is an error, and compiling the module again mends it.
    ///
    /// # Safety
    /// The file holds machine code that runs with every right of this process. It must be one
    /// that [`Engine::compile`] made, in a folder only this user writes, and stay as it is while
    /// the module lives.
    #[expect(unsafe_code, reason = "a compiled module is machine code; the caller vouches for it")]
    pub unsafe fn load(&self, file: &Path) -> Result<Code, Unusable> {
        // SAFETY: the caller's promise is the one wasmtime asks for.
        let module = unsafe { Module::deserialize_file(&self.own, file) };
        Ok(Code(module?))
    }
}
