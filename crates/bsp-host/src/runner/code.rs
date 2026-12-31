//! From a package to a module that runs ([`Codes`]).
//!
//! A compiled module is machine code with every right of this process, so only our own compiler's
//! work is loaded: the shipped add-ons' file from the program folder, where it lies beside the
//! programs themselves, and for everybody else the file this host had made from `addon.wasm`, in
//! its own cache. An `addon.cwasm` in a stranger's package is never looked at, nor in an update of
//! ours: our signature gives it the rights of an add-on and no more.
//!
//! The cache names a file by the module's digest and the engine, so a new version of an add-on or
//! of Backspin makes a new file and never writes over one that runs; the add-on's older ones go.
//! The compiler is a program of its own (`bsp-addon-compile`): it is large, nobody else needs it,
//! and it runs for a moment. It gets the very bytes the digest is of, for the package's file may be
//! another one by the time it reads.
//!
//! **What was loaded once stays** ([`Kept`]) while the package it is from is there and switched on,
//! so the next start neither reads nor looks up anything: the code is a view of its file, which
//! takes no memory of its own beyond what ran. Each start has the place of its package's code; a
//! package that is read anew has a new place, so a start of the one before puts nothing there,
//! however late its code comes.

use std::fs;
use std::io::Write as _;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, Question};
use bsp_store::packages::{CODE_FILE, COMPILED_FILE};
use bsp_wasm::{Code, Engine, Instance, Trap};
use ring::digest;

use crate::platform;
use crate::runner::Run;

/// The engine whose files the cache holds; a new one gets a new word.
const ENGINE: &str = "wasmtime48";
/// `CREATE_NO_WINDOW`: the compiler never flashes a console.
const NO_WINDOW: u32 = 0x0800_0000;

/// Turns a module into machine code.
pub trait Compile: Send + Sync {
    /// Compiles `module` into `code`, which is whole or not there; the error is for the log.
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String>;
}

/// The compiler beside the host.
pub struct Compiler(PathBuf);

impl Compiler {
    /// The compiler in the folder `programs`, under its shipped name or cargo's.
    pub fn beside(programs: &Path) -> Self {
        let shipped = programs.join(bsp_model::exe::ADDON_COMPILER);
        let built = programs.join("backspin-addon-compile.exe");
        Self(if shipped.exists() || !built.exists() { shipped } else { built })
    }
}

impl Compile for Compiler {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let named = |error| format!("{}: {error}", self.0.display());
        let mut command = Command::new(&self.0);
        command.arg("-").arg(code).creation_flags(NO_WINDOW);
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut compiler = command.spawn().map_err(named)?;
        // It reads all of it before it says a word. One that ends before that says why.
        let _ended = compiler.stdin.take().map(|mut stdin| stdin.write_all(module));
        let done = compiler.wait_with_output().map_err(named)?;
        if done.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        // Its own bounds ended it.
        let silent = || format!("its code is too much work to compile ({})", done.status);
        Err(if said.is_empty() { silent() } else { said })
    }
}

/// The place of the code of one package, empty until its first start loaded it (module doc).
pub(crate) type Kept = OnceLock<Code>;

/// Loads modules, and has them compiled when it must (module doc).
pub(crate) struct Codes {
    pub(crate) engine: Engine,
    cache: PathBuf,
    compiler: Box<dyn Compile>,
}

impl Codes {
    pub(crate) fn new(engine: Engine, cache: PathBuf, compiler: Box<dyn Compile>) -> Self {
        Self { engine, cache, compiler }
    }

    /// The module of the package `id` in `folder`, which has its place in `kept`; the error is for
    /// the log.
    pub(crate) fn load(
        &self,
        kept: &Kept,
        (id, folder, is_shipped): (&str, &Path, bool),
    ) -> Result<Code, String> {
        if let Some(code) = kept.get() {
            return Ok(code.clone());
        }
        let code = self.found(id, folder, is_shipped)?;
        Ok(kept.get_or_init(|| code).clone())
    }

    fn found(&self, id: &str, folder: &Path, is_shipped: bool) -> Result<Code, String> {
        if is_shipped {
            match self.open(&folder.join(COMPILED_FILE)) {
                Ok(code) => return Ok(code),
                Err(error) => tracing::info!("{id} is compiled on this PC: {error}"),
            }
        }
        self.compiled(id, &folder.join(CODE_FILE))
    }

    /// The module in the file `wasm`, compiled now or on an earlier day.
    fn compiled(&self, id: &str, wasm: &Path) -> Result<Code, String> {
        let module = fs::read(wasm).map_err(|error| format!("{CODE_FILE}: {error}"))?;
        let digest = digest::digest(&digest::SHA256, &module);
        let name = hex(digest.as_ref().get(..12).unwrap_or_default());
        let file = self.cache.join(format!("{id}.{name}.{ENGINE}.cwasm"));
        if let Ok(code) = self.open(&file) {
            return Ok(code);
        }
        fs::create_dir_all(&self.cache).map_err(|error| error.to_string())?;
        self.compiler.compile(&module, &file)?;
        self.forget_but(id, Some(&file));
        self.open(&file)
    }

    fn open(&self, file: &Path) -> Result<Code, String> {
        if !file.exists() {
            return Err("no compiled file".to_owned());
        }
        platform::load(&self.engine, file)
    }

    /// Removes the compiled files of an add-on that is gone.
    pub(crate) fn forget(&self, id: &str) {
        self.forget_but(id, None);
    }

    /// Removes the compiled files of `id` but `file`; one that still runs stays until the next
    /// time.
    fn forget_but(&self, id: &str, file: Option<&Path>) {
        let Ok(files) = fs::read_dir(&self.cache) else { return };
        let files = files.flatten().map(|item| item.path());
        for old in files.filter(|old| Some(old.as_path()) != file) {
            let name = old.file_name().map(|name| name.to_string_lossy().into_owned());
            if name.is_some_and(|name| name.split('.').next() == Some(id)) {
                let _in_use = fs::remove_file(&old);
            }
        }
    }
}

/// An add-on's code at work.
pub(crate) enum Works {
    Module(Instance),
    /// In this process, which a test asks for.
    #[cfg(any(test, feature = "test-support"))]
    Native(crate::testing::Native),
}

impl Works {
    /// The code of `run`, whose questions `answers` answers; the error is for the log.
    pub(crate) fn load(
        run: &Run,
        answers: impl Fn(Question) -> Answer + Send + 'static,
    ) -> Result<Self, String> {
        let shared = &run.shared;
        #[cfg(any(test, feature = "test-support"))]
        if let Some(natives) = &shared.native {
            return Ok(Self::Native(natives(&run.package.id, Box::new(answers))));
        }
        let code = shared.codes.load(&run.code, (&run.package.id, &run.folder, run.is_shipped))?;
        let instance = Instance::new(&shared.codes.engine, &code, shared.limits, answers);
        instance.map(Self::Module).map_err(|error| error.to_string())
    }

    pub(crate) fn handle(&mut self, message: &ToAddon) -> Result<Vec<FromAddon>, Trap> {
        match self {
            Self::Module(own) => own.handle(message),
            #[cfg(any(test, feature = "test-support"))]
            Self::Native(own) => crate::testing::handle(own, message).map_err(Trap),
        }
    }

    /// The memory it has.
    pub(crate) fn memory(&self) -> usize {
        match self {
            Self::Module(own) => own.memory(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Native(_) => 0,
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String cannot fail.
        let _written = write!(text, "{byte:02x}");
        text
    })
}
