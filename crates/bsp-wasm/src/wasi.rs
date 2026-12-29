//! The system functions Rust's library calls on `wasm32-wasip1` (crate doc): each reads and
//! writes the module's own memory, checked, and answers with an error number of WASI's. The bytes
//! a module names are looked up in its memory before anything is done with their number.

use std::time::{SystemTime, UNIX_EPOCH};

use ring::rand::{SecureRandom as _, SystemRandom};
use wasmtime::{Caller, Extern, Linker, Result};

use crate::instance::State;

/// WASI's numbers for "fine", "no such file" and "a bad address".
const FINE: i32 = 0;
const NO_FILE: i32 = 8;
const BAD_ADDRESS: i32 = 21;
/// "Input or output failed".
const FAILED: i32 = 29;

/// The most one `fd_write` takes. It says how much it took, and whoever writes goes on from there.
const MOST_SAID: usize = 8 << 10;

const WASI: &str = "wasi_snapshot_preview1";

fn write(caller: &mut Caller<'_, State>, at: u32, bytes: &[u8]) -> i32 {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else { return BAD_ADDRESS };
    match memory.write(caller, at as usize, bytes) {
        Ok(()) => FINE,
        Err(_) => BAD_ADDRESS,
    }
}

fn number(memory: &[u8], at: usize) -> Option<usize> {
    let bytes = memory.get(at..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_le_bytes(*bytes)).ok()
}

/// The start of the pieces of text a `fd_write` names, as one ([`MOST_SAID`]).
fn gathered(memory: &[u8], pieces: u32, count: u32) -> Option<Vec<u8>> {
    let mut text = Vec::new();
    for piece in 0..count as usize {
        let at = pieces as usize + piece * 8;
        let (start, len) = (number(memory, at)?, number(memory, at + 4)?);
        let own = memory.get(start..)?.get(..len)?;
        let left = MOST_SAID - text.len();
        text.extend_from_slice(own.get(..left).unwrap_or(own));
        if own.len() >= left {
            break;
        }
    }
    Some(text)
}

pub(crate) fn link(linker: &mut Linker<State>) -> Result<()> {
    linker.func_wrap(WASI, "random_get", |mut caller: Caller<'_, State>, at: u32, len: u32| {
        let Some(Extern::Memory(memory)) = caller.get_export("memory") else { return BAD_ADDRESS };
        let own = memory.data_mut(&mut caller).get_mut(at as usize..);
        let Some(own) = own.and_then(|own| own.get_mut(..len as usize)) else {
            return BAD_ADDRESS;
        };
        if SystemRandom::new().fill(own).is_ok() { FINE } else { FAILED }
    })?;
    linker.func_wrap(
        WASI,
        "clock_time_get",
        |mut caller: Caller<'_, State>, _clock: u32, _precision: u64, at: u32| {
            #[expect(
                clippy::disallowed_methods,
                reason = "this is the clock an add-on's own library asks"
            )]
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let nanos = u64::try_from(since.as_nanos()).unwrap_or(u64::MAX);
            write(&mut caller, at, &nanos.to_le_bytes())
        },
    )?;
    linker.func_wrap(WASI, "environ_get", |_: u32, _: u32| FINE)?;
    linker.func_wrap(
        WASI,
        "environ_sizes_get",
        |mut caller: Caller<'_, State>, count: u32, size: u32| match write(
            &mut caller,
            count,
            &[0; 4],
        ) {
            FINE => write(&mut caller, size, &[0; 4]),
            error => error,
        },
    )?;
    linker.func_wrap(
        WASI,
        "fd_write",
        |mut caller: Caller<'_, State>, file: u32, pieces: u32, count: u32, written: u32| {
            if !matches!(file, 1 | 2) {
                return NO_FILE;
            }
            let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
                return BAD_ADDRESS;
            };
            let Some(text) = gathered(memory.data(&caller), pieces, count) else {
                return BAD_ADDRESS;
            };
            let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
            caller.data_mut().said(&text);
            write(&mut caller, written, &len.to_le_bytes())
        },
    )?;
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> Result<()> {
        Err(wasmtime::Error::msg(format!("it ended itself with code {code}")))
    })?;
    Ok(())
}

#[cfg(all(test, feature = "compile"))]
mod tests {
    use std::time::Duration;

    use backspin_contract::message::ToAddon;

    use crate::{Engine, Instance, Limits, Trap, Unusable};

    /// A module with 32 MB that runs `code` at every message and answers with nothing.
    #[expect(clippy::unwrap_in_result, reason = "the module of the test is sound")]
    fn module(table: &str, code: &str) -> Result<Instance, Unusable> {
        let wasi = r#"(import "wasi_snapshot_preview1""#;
        let module = wat::parse_str(format!(
            r#"(module
              {wasi} "random_get" (func $random (param i32 i32) (result i32)))
              {wasi} "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 512)
              {table}
              (data (i32.const 8) "\90")
              (func (export "backspin_room") (param i32) (result i32) (i32.const 1024))
              (func (export "backspin_handle") (param i32) (result i64)
                {code}
                (i64.or (i64.shl (i64.const 8) (i64.const 32)) (i64.const 1))))"#
        ))
        .expect("the module is written right");
        let engine = Engine::new()?;
        // What a call may work is far less than filling 4 GB takes.
        let limits = Limits { work: Duration::from_millis(200), ..Limits::default() };
        let code = engine.module(&module)?;
        Instance::new(&engine, &code, limits, |question| question.unanswered())
    }

    #[expect(clippy::unwrap_in_result, reason = "the module of the test is sound")]
    fn run(code: &str) -> Result<(), Trap> {
        module("", code).expect("it can start").handle(&ToAddon::Setup).map(drop)
    }

    #[test]
    fn random_bytes_go_into_the_memory_of_the_module_and_no_number_makes_more_of_them() {
        // More than there is, by its length and by its place: a bad address, and no work.
        run("(if (i32.ne (call $random (i32.const 0) (i32.const -1)) (i32.const 21))
               (then unreachable))
             (if (i32.ne (call $random (i32.const -1) (i32.const 8)) (i32.const 21))
               (then unreachable))")
        .unwrap();
        run("(if (call $random (i32.const 64) (i32.const 32)) (then unreachable))
             (if (i64.eq (i64.load (i32.const 64)) (i64.load (i32.const 72))) (then unreachable))
             (if (i64.eqz (i64.load (i32.const 88))) (then unreachable))")
        .unwrap();
    }

    #[test]
    fn a_long_text_is_taken_in_part_and_the_module_hears_how_much() {
        // Two pieces of 16 MB: the call takes 8 KB of the first.
        run("(i32.store (i32.const 68) (i32.const 0x1000000))
             (i32.store (i32.const 76) (i32.const 0x1000000))
             (if (call $write (i32.const 2) (i32.const 64) (i32.const 2) (i32.const 80))
               (then unreachable))
             (if (i32.ne (i32.load (i32.const 80)) (i32.const 8192)) (then unreachable))")
        .unwrap();
        // Two short ones are taken whole.
        run("(i32.store (i32.const 68) (i32.const 5))
             (i32.store (i32.const 76) (i32.const 7))
             (if (call $write (i32.const 2) (i32.const 64) (i32.const 2) (i32.const 80))
               (then unreachable))
             (if (i32.ne (i32.load (i32.const 80)) (i32.const 12)) (then unreachable))")
        .unwrap();
    }

    #[test]
    fn a_table_does_not_grow_past_its_limit() {
        assert!(module("(table 50000000 funcref)", "").is_err());
        let grow = "(if (i32.ne (table.grow $own (ref.null func) (i32.const 50000000))
                                (i32.const -1)) (then unreachable))";
        module("(table $own 1 funcref)", grow).unwrap().handle(&ToAddon::Setup).unwrap();
        assert!(module("(memory 1)", "").is_err(), "a second memory");
    }
}
