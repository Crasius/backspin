//! From a package to a module that runs ([`Codes`]).
//!
//! A compiled module is machine code with every right of this process, so only our own compiler's
//! work is loaded: the shipped add-ons' file from the program folder, where it lies beside the
//! programs themselves, and for everybody else the file this host had made from `addon.wasm`, in
//! its own cache. An `addon.cwasm` in a stranger's package is never looked at.
//!
//! The cache names a file by the module's digest and the engine, so a new version of an add-on or
//! of Backspin makes a new file and never writes over one that runs; the add-on's older ones go.
//! The compiler is a program of its own (`bsp-addon-compile`): it is large, nobody else needs it,
//! and it runs for a moment.
//!
//! **What was loaded once stays** ([`Kept`]) while the host lives, one per add-on, so the next
//! start neither reads nor looks up anything: the code is a view of its file, which takes no memory
//! of its own beyond what ran. Another file in its place, by its length and time, is loaded anew.

use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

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
    /// Compiles `wasm` into `code`, which is whole or not there; the error is for the log.
    fn compile(&self, wasm: &Path, code: &Path) -> Result<(), String>;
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
    #[expect(clippy::disallowed_methods, reason = "a thread of its own waits for the compiler")]
    fn compile(&self, wasm: &Path, code: &Path) -> Result<(), String> {
        let mut command = Command::new(&self.0);
        command.arg(wasm).arg(code).creation_flags(NO_WINDOW);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let done = command.output().map_err(|error| format!("{}: {error}", self.0.display()))?;
        if done.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        // Its own bounds ended it.
        let silent = || format!("its code is too much work to compile ({})", done.status);
        Err(if said.is_empty() { silent() } else { said })
    }
}

/// The code of an add-on, and the file it was made of as it was then.
struct Kept {
    made_of: (PathBuf, Stamp),
    code: Code,
}

/// The length of a file and when it was written.
type Stamp = (u64, SystemTime);

fn stamp(file: &Path) -> Option<Stamp> {
    let about = fs::metadata(file).ok()?;
    Some((about.len(), about.modified().ok()?))
}

/// Loads modules, and has them compiled when it must (module doc).
pub(crate) struct Codes {
    pub(crate) engine: Engine,
    cache: PathBuf,
    compiler: Box<dyn Compile>,
    /// By the add-on; [`Codes::let_go`] when its package goes.
    kept: Mutex<HashMap<String, Kept>>,
}

impl Codes {
    pub(crate) fn new(engine: Engine, cache: PathBuf, compiler: Box<dyn Compile>) -> Self {
        Self { engine, cache, compiler, kept: Mutex::default() }
    }

    /// The module of the package `id` in `folder`; the error is for the log.
    pub(crate) fn load(&self, id: &str, folder: &Path, is_ours: bool) -> Result<Code, String> {
        if let Some(code) = self.still(id, folder) {
            return Ok(code);
        }
        if is_ours {
            let file = folder.join(COMPILED_FILE);
            let made_of = stamp(&file);
            match self.open(&file) {
                Ok(code) => return Ok(self.keep(id, (file, made_of), code)),
                Err(error) => tracing::info!("{id} is compiled on this PC: {error}"),
            }
        }
        let wasm = folder.join(CODE_FILE);
        // Before it is read: who writes it meanwhile leaves another time.
        let made_of = stamp(&wasm);
        let code = self.compiled(id, &wasm)?;
        Ok(self.keep(id, (wasm, made_of), code))
    }

    /// The code that was loaded before, while the package in `folder` is as it was.
    fn still(&self, id: &str, folder: &Path) -> Option<Code> {
        let mut all = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let (file, then) = &all.get(id)?.made_of;
        if file.parent() == Some(folder) && stamp(file) == Some(*then) {
            return all.get(id).map(|kept| kept.code.clone());
        }
        all.remove(id);
        None
    }

    fn keep(&self, id: &str, (file, stamp): (PathBuf, Option<Stamp>), code: Code) -> Code {
        if let Some(stamp) = stamp {
            let kept = Kept { made_of: (file, stamp), code: code.clone() };
            self.kept.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_owned(), kept);
        }
        code
    }

    /// Forgets the code of `id`, whose package is another one now or goes: a file nobody can
    /// delete while its code is there.
    pub(crate) fn let_go(&self, id: &str) {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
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
        self.compiler.compile(wasm, &file)?;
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
        self.let_go(id);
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
    #[cfg(feature = "test-support")]
    Native(crate::testing::Native),
}

impl Works {
    /// The code of `run`, whose questions `answers` answers; the error is for the log.
    pub(crate) fn load(
        run: &Run,
        answers: impl Fn(Question) -> Answer + Send + 'static,
    ) -> Result<Self, String> {
        let shared = &run.shared;
        #[cfg(feature = "test-support")]
        if let Some(natives) = &shared.native {
            return Ok(Self::Native(natives(&run.package.id, Box::new(answers))));
        }
        let code = shared.codes.load(&run.package.id, &run.folder, run.is_ours)?;
        let instance = Instance::new(&shared.codes.engine, &code, shared.limits, answers);
        instance.map(Self::Module).map_err(|error| error.to_string())
    }

    pub(crate) fn handle(&mut self, message: &ToAddon) -> Result<Vec<FromAddon>, Trap> {
        match self {
            Self::Module(own) => own.handle(message),
            #[cfg(feature = "test-support")]
            Self::Native(own) => crate::testing::handle(own, message).map_err(Trap),
        }
    }

    /// The memory it has.
    pub(crate) fn memory(&self) -> usize {
        match self {
            Self::Module(own) => own.memory(),
            #[cfg(feature = "test-support")]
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
