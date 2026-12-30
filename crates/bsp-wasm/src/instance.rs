//! A module at work ([`Instance`]).

use std::time::Duration;

use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, Question};
use backspin_contract::{decode, encode};
use wasmtime::{
    Caller, Error, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc, UpdateDeadline,
};

use crate::{Code, Engine, Unusable, stack, thread_time, wasi};

/// The largest message that crosses in either direction.
const MOST_BYTES: usize = 64 << 20;
/// The tables a module may have, and the entries of each (our own): Rust's modules have one with an
/// entry per function that is called through a pointer.
const TABLES: usize = 4;
const TABLE_ENTRIES: usize = 1 << 16;
/// How much of what an add-on wrote to standard error is kept for the words of its end.
const KEPT_WORDS: usize = 2048;

/// What an instance may cost (crate doc).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub memory: usize,
    /// The processor time of one call.
    pub work: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { memory: 256 << 20, work: Duration::from_secs(5) }
    }
}

/// An instance ended itself or was ended: why, in words for the log. The instance is gone.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Trap(pub String);

/// Answers an add-on's questions.
type Answers = Box<dyn FnMut(Question) -> Answer + Send>;

pub(crate) struct State {
    limits: StoreLimits,
    answers: Answers,
    /// What it last wrote to standard error: a panic says there where it happened.
    words: Vec<u8>,
    /// The processor time of the thread when the running call began, and what it may use.
    began: Duration,
    work: Duration,
}

impl State {
    pub(crate) fn said(&mut self, text: &[u8]) {
        self.words.extend_from_slice(text);
        if let Some(over) = self.words.len().checked_sub(KEPT_WORDS) {
            self.words.drain(..over);
        }
    }
}

/// A module at work. It belongs to the thread that made it.
pub struct Instance {
    store: Store<State>,
    memory: Memory,
    room: TypedFunc<u32, u32>,
    handle: TypedFunc<u32, u64>,
    clock: crate::clock::Clock,
}

impl Instance {
    /// Makes an instance of `code`; its questions go to `answers`. It has said nothing by
    /// then.
    pub fn new(
        engine: &Engine,
        code: &Code,
        limits: Limits,
        answers: impl FnMut(Question) -> Answer + Send + 'static,
    ) -> Result<Self, Unusable> {
        let state = State {
            limits: StoreLimitsBuilder::new()
                .instances(1)
                .memories(1)
                .memory_size(limits.memory)
                .tables(TABLES)
                .table_elements(TABLE_ENTRIES)
                .build(),
            answers: Box::new(answers),
            words: Vec::new(),
            began: thread_time(),
            work: limits.work,
        };
        let mut store = Store::new(&engine.own, state);
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|store| {
            let state = store.data();
            let worked = thread_time().saturating_sub(state.began);
            if worked < state.work {
                return Ok(UpdateDeadline::Continue(1));
            }
            Err(Error::msg(format!("it worked for {} s without an end", worked.as_secs())))
        });
        // A module may run code of its own while it is made.
        let running = engine.clock.enter();
        let instance = code.0.instantiate(&mut store)?;
        drop(running);
        let memory = instance.get_memory(&mut store, "memory");
        let memory = memory.ok_or_else(|| Unusable("it has no memory".to_owned()))?;
        let room = instance.get_typed_func(&mut store, "backspin_room")?;
        let handle = instance.get_typed_func(&mut store, "backspin_handle")?;
        Ok(Self { store, memory, room, handle, clock: engine.clock.clone() })
    }

    /// Gives it a message and takes everything that came of it. After an error the instance is
    /// of no use any more.
    pub fn handle(&mut self, message: &ToAddon) -> Result<Vec<FromAddon>, Trap> {
        let answers = self.call(&encode(message)).map_err(|error| self.words_of(&error))?;
        decode(&answers).map_err(|error| Trap(error.to_string()))
    }

    fn call(&mut self, message: &[u8]) -> wasmtime::Result<Vec<u8>> {
        let _running = self.clock.enter();
        self.store.data_mut().began = thread_time();
        self.store.set_epoch_deadline(1);
        let len = length(message.len())?;
        let at = self.room.call(&mut self.store, len)?;
        self.memory.write(&mut self.store, at as usize, message)?;
        let answer = self.handle.call(&mut self.store, len)?;
        let (at, len) = ((answer >> 32) as usize, (answer & 0xFFFF_FFFF) as usize);
        let own = self.memory.data(&self.store);
        let bytes = own.get(at..).and_then(|own| own.get(..len)).filter(|_| len <= MOST_BYTES);
        bytes.map(<[u8]>::to_vec).ok_or_else(|| Error::msg("its answer lies outside its memory"))
    }

    /// Why a call ended, with what the add-on itself said about it: a panic's own line names the
    /// place in its code.
    fn words_of(&mut self, error: &Error) -> Trap {
        let said = std::mem::take(&mut self.store.data_mut().words);
        let said = String::from_utf8_lossy(&said).trim().to_owned();
        // A panic said where and why, and then ends in an instruction that says neither.
        let is_panic = matches!(error.downcast_ref(), Some(wasmtime::Trap::UnreachableCodeReached));
        let cause = stack::is_full(error).unwrap_or_else(|| error.root_cause().to_string());
        Trap(match (said.is_empty(), is_panic) {
            (true, _) => cause,
            (false, true) => said,
            (false, false) => format!("{said} ({cause})"),
        })
    }

    /// The memory it holds.
    pub fn memory(&self) -> usize {
        self.memory.data_size(&self.store)
    }
}

/// `module` with the functions of the host it asks for, which every instance of it shares.
pub(crate) fn prepared(engine: &Engine, module: &Module) -> Result<Code, Unusable> {
    let mut linker = Linker::new(&engine.own);
    wasi::link(&mut linker)?;
    linker.func_wrap("backspin", "ask", ask)?;
    linker.define_unknown_imports_as_traps(module)?;
    Ok(Code(linker.instantiate_pre(module)?))
}

fn length(len: usize) -> wasmtime::Result<u32> {
    let fits = u32::try_from(len).ok().filter(|_| len <= MOST_BYTES);
    fits.ok_or_else(|| Error::msg(format!("a message of {len} bytes is too large")))
}

/// The import `backspin.ask`: reads the question, and leaves the answer in room it asks the
/// add-on for.
fn ask(mut caller: Caller<'_, State>, at: u32, len: u32) -> wasmtime::Result<u32> {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return Err(Error::msg("it has no memory"));
    };
    let own = memory.data(&caller);
    let bytes = own.get(at as usize..).and_then(|own| own.get(..len as usize));
    let bytes = bytes.ok_or_else(|| Error::msg("its question lies outside its memory"))?;
    let question = decode::<Question>(bytes).map_err(|error| Error::msg(error.to_string()))?;
    let answer = encode(&(caller.data_mut().answers)(question));
    let len = length(answer.len())?;
    let Some(Extern::Func(room)) = caller.get_export("backspin_room") else {
        return Err(Error::msg("it has no room for an answer"));
    };
    let at = room.typed::<u32, u32>(&caller)?.call(&mut caller, len)?;
    memory.write(&mut caller, at as usize, &answer)?;
    Ok(len)
}
