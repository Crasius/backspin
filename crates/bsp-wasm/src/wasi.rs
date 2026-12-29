//! The system functions Rust's library calls on `wasm32-wasip1` (crate doc): each reads and
//! writes the module's own memory, checked, and answers with an error number of WASI's.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

use wasmtime::{Caller, Extern, Linker, Result};

use crate::instance::State;

/// WASI's numbers for "fine", "no such file" and "a bad address".
const FINE: i32 = 0;
const NO_FILE: i32 = 8;
const BAD_ADDRESS: i32 = 21;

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

/// The pieces of text a `fd_write` names, as one.
fn gathered(memory: &[u8], pieces: u32, count: u32) -> Option<Vec<u8>> {
    let mut text = Vec::new();
    for piece in 0..count as usize {
        let at = pieces as usize + piece * 8;
        let (start, len) = (number(memory, at)?, number(memory, at + 4)?);
        text.extend_from_slice(memory.get(start..)?.get(..len)?);
    }
    Some(text)
}

pub(crate) fn link(linker: &mut Linker<State>) -> Result<()> {
    linker.func_wrap(WASI, "random_get", |mut caller: Caller<'_, State>, at: u32, len: u32| {
        // For the keys of hash maps; an add-on has nothing that needs more.
        let mut bytes = Vec::with_capacity(len as usize);
        while bytes.len() < len as usize {
            let random = RandomState::new().build_hasher().finish();
            bytes.extend_from_slice(&random.to_le_bytes());
        }
        bytes.truncate(len as usize);
        write(&mut caller, at, &bytes)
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
