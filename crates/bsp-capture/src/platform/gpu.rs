//! The `GPU Engine` counters of one process through the `PerfLib` V2 consumer API in `advapi32`
//! (`crate::evidence` module doc, What it reads): the raw `Running Time` of every engine
//! instance of the pid, summed per kind. The kernel's graphics scheduler publishes these numbers
//! for every process; reading them opens no process and needs no right over it (rule
//! `anticheat`, AC-02; `tools/ac-proof` counts the calls). PDH is not used: its name tables cost
//! a quarter of a second and 7 MB at the first open, `PerfLib` V2 5.5 ms and 1 MB
//! (measured).
//!
//! - **One query per pid** (`PerfOpenQueryHandle`, `PerfAddCounters`): the counter set
//!   `{978C167D-4764-4D9C-9824-14747351DC81}` ("GPU Engine"), counter 1 ("Running Time"), the
//!   instance name `pid_<pid>_*`, a prefix wildcard the provider accepts and answers with that
//!   pid's instances only (measured). The names are checked once more in code
//!   ([`engine_of`]), so a block that holds more still sums only the pid's own engines. A read
//!   that finds no instance closes the pid's query, so the next read opens it afresh and sees a
//!   device the process made meanwhile.
//! - **The block** ([`parse`]): a `PERF_DATA_HEADER`, then per counter a `PERF_COUNTER_HEADER`;
//!   one of type `PERF_MULTIPLE_INSTANCES` holds a `PERF_MULTI_INSTANCES` and per instance a
//!   `PERF_INSTANCE_HEADER` with its NUL-terminated name and a `PERF_COUNTER_DATA` with the
//!   value. Every offset is checked against the block; a block that does not parse is
//!   [`Unavailable`]. A counter of another type is skipped: for a pid without an instance the
//!   block holds its counter as an error return, not as zero instances (this crate's
//!   platform test shows it).
//! - **Raw values.** `Running Time` is a running total in 100 ns, so one read gives it; deltas
//!   are the caller's.
//! - **Engine kinds** ([`engine_of`]): the type after `engtype_`, which the driver names: `3D` and
//!   `High Priority 3D` are 3D, any type that contains `decode` (without case) decodes video.
//! - **Buffers.** The block and the name buffer are reused from read to read.
//! - **No instance versus unavailable.** A block without an instance of the pid is `Ok(None)`.
//!   A refused open or counter, a failed read and a block that does not parse are
//!   [`Unavailable`], which the evidence treats as its module doc says.
#![warn(clippy::indexing_slicing)]

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_ENOUGH_MEMORY, HANDLE};
use windows::Win32::System::Performance::{
    PERF_COUNTER_IDENTIFIER, PERF_DATA_HEADER, PERF_MULTIPLE_INSTANCES, PerfAddCounters,
    PerfCloseQueryHandle, PerfOpenQueryHandle, PerfQueryCounterData,
};
use windows::core::{GUID, PCWSTR};

use crate::evidence::{EngineTimes, GpuCounters, Unavailable};

/// The counter set "GPU Engine" (System Informer, `plugins/ExtendedTools/counters.c`; read here
/// equal to PDH's values, `docs/games.md`).
const GPU_ENGINE: GUID = GUID::from_u128(0x978c_167d_4764_4d9c_9824_1474_7351_dc81);
/// Its counter "Running Time".
const RUNNING_TIME: u32 = 1;
/// `ERROR_SUCCESS` as the `PerfLib` calls return it.
const DONE: u32 = 0;
/// The block buffer a query starts with, in bytes (a pid's 17 instances took 2.8 kB).
const START_BYTES: usize = 8 * 1024;

/// What an engine instance is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engine {
    ThreeD,
    Decode,
    Other,
}

/// The engine kind of the instance `name` when it belongs to `pid`; `None` for an instance of
/// another process or a name that is not `pid_<pid>_luid_..._engtype_<type>`.
pub(crate) fn engine_of(name: &str, pid: u32) -> Option<Engine> {
    let rest = name.strip_prefix("pid_")?;
    let (owner, rest) = rest.split_once('_')?;
    if owner.parse::<u32>().ok()? != pid || !rest.starts_with("luid_0x") {
        return None;
    }
    let (_, kind) = rest.split_once("engtype_")?;
    Some(if kind.starts_with("3D") || kind.starts_with("High Priority 3D") {
        Engine::ThreeD
    } else if kind.to_ascii_lowercase().contains("decode") {
        Engine::Decode
    } else {
        Engine::Other
    })
}

/// The little-endian `u32` at `at` in `bytes`; [`Unavailable`] past its end.
fn word(bytes: &[u8], at: usize) -> Result<usize, Unavailable> {
    let end = at.checked_add(4).ok_or(Unavailable)?;
    let raw: [u8; 4] = bytes.get(at..end).and_then(|b| b.try_into().ok()).ok_or(Unavailable)?;
    usize::try_from(u32::from_le_bytes(raw)).map_err(|_| Unavailable)
}

/// The little-endian `u64` at `at` in `bytes`; [`Unavailable`] past its end.
fn quad(bytes: &[u8], at: usize) -> Result<u64, Unavailable> {
    let end = at.checked_add(8).ok_or(Unavailable)?;
    let raw: [u8; 8] = bytes.get(at..end).and_then(|b| b.try_into().ok()).ok_or(Unavailable)?;
    Ok(u64::from_le_bytes(raw))
}

/// `a + b`, [`Unavailable`] on overflow.
fn plus(a: usize, b: usize) -> Result<usize, Unavailable> {
    a.checked_add(b).ok_or(Unavailable)
}

/// The running times of `pid`'s engines in a `PerfQueryCounterData` block (module doc, The
/// block); `name` is a reused buffer. `Ok(None)` when no instance of the pid is in it.
pub(crate) fn parse(
    block: &[u8],
    pid: u32,
    name: &mut String,
) -> Result<Option<EngineTimes>, Unavailable> {
    let counters = word(block, 4)?;
    let mut at = size_of::<PERF_DATA_HEADER>();
    let mut times = EngineTimes::default();
    let mut found = false;
    for _ in 0..counters {
        let kind = i32::try_from(word(block, plus(at, 4)?)?).map_err(|_| Unavailable)?;
        let size = word(block, plus(at, 8)?)?;
        let end = plus(at, size)?;
        if size < 16 || end > block.len() {
            return Err(Unavailable);
        }
        if kind != PERF_MULTIPLE_INSTANCES.0 {
            at = end;
            continue;
        }
        if size < 24 {
            return Err(Unavailable);
        }
        let instances = word(block, plus(at, 20)?)?;
        let mut p = plus(at, 24)?;
        for _ in 0..instances {
            let instance = word(block, p)?;
            let text = block.get(plus(p, 8)?..plus(p, instance)?).ok_or(Unavailable)?;
            name.clear();
            let units = text.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair));
            let units = units.take_while(|&unit| unit != 0);
            name.extend(char::decode_utf16(units).map(|c| c.unwrap_or('?')));
            p = plus(p, instance)?;
            let (data, whole) = (word(block, p)?, word(block, plus(p, 4)?)?);
            let value = if data == 8 { quad(block, plus(p, 8)?)? } else { 0 };
            if whole == 0 || plus(p, whole)? > end {
                return Err(Unavailable);
            }
            p = plus(p, whole)?;
            match engine_of(name, pid) {
                Some(Engine::ThreeD) => times.three_d = times.three_d.saturating_add(value),
                Some(Engine::Decode) => times.decode = times.decode.saturating_add(value),
                Some(Engine::Other) => {}
                None => continue,
            }
            found = true;
        }
        at = end;
    }
    Ok(found.then_some(times))
}

/// The identifier block `PerfAddCounters` takes for `pid` (module doc, One query per pid): a
/// `PERF_COUNTER_IDENTIFIER` and the instance name, 8-byte aligned.
fn identifier(pid: u32) -> Vec<u64> {
    let instance: Vec<u16> = format!("pid_{pid}_*").encode_utf16().chain([0]).collect();
    let bytes = size_of::<PERF_COUNTER_IDENTIFIER>() + instance.len() * 2;
    let words = bytes.div_ceil(8);
    let mut block = vec![0_u64; words];
    let id = PERF_COUNTER_IDENTIFIER {
        CounterSetGuid: GPU_ENGINE,
        Size: u32::try_from(words * 8).unwrap_or(u32::MAX),
        CounterId: RUNNING_TIME,
        InstanceId: u32::MAX,
        ..PERF_COUNTER_IDENTIFIER::default()
    };
    let first = block.as_mut_ptr().cast::<PERF_COUNTER_IDENTIFIER>();
    // SAFETY: the block holds `words * 8` bytes, 8-byte aligned, and the identifier fits at its
    // start, as `bytes` counted.
    unsafe { first.write(id) };
    let units = block.as_mut_ptr().cast::<u16>();
    // SAFETY: the name starts right after the identifier, inside the block as `bytes` counted;
    // the identifier's size is a multiple of two.
    let name = unsafe { units.add(size_of::<PERF_COUNTER_IDENTIFIER>() / 2) };
    // SAFETY: the name's units fit between `name` and the block's end, as `bytes` counted, and
    // `instance` is a separate allocation.
    unsafe { name.copy_from_nonoverlapping(instance.as_ptr(), instance.len()) };
    block
}

/// One open query of one pid.
struct Query {
    handle: HANDLE,
}

impl Query {
    /// The query of `pid`'s engines; [`Unavailable`] when `PerfLib` refuses it.
    fn open(pid: u32) -> Result<Self, Unavailable> {
        let mut handle = HANDLE::default();
        // SAFETY: `handle` is a valid local the call fills; no machine name is this machine.
        if unsafe { PerfOpenQueryHandle(PCWSTR::null(), &raw mut handle) } != DONE {
            return Err(Unavailable);
        }
        // Owned from here on: a refused counter drops it, which closes the query.
        let query = Self { handle };
        let mut ids = identifier(pid);
        let bytes = u32::try_from(ids.len() * 8).map_err(|_| Unavailable)?;
        let first = ids.as_mut_ptr().cast::<PERF_COUNTER_IDENTIFIER>();
        // SAFETY: the query is open; `ids` holds one identifier block of `bytes` bytes that the
        // call reads and writes its status into.
        let added = unsafe { PerfAddCounters(query.handle, first, bytes) };
        // SAFETY: the block starts with the identifier `identifier` wrote.
        let status = unsafe { first.read() }.Status;
        if added == DONE && status == DONE { Ok(query) } else { Err(Unavailable) }
    }

    /// One read into `buffer`; the block's bytes.
    fn read<'a>(&self, buffer: &'a mut Vec<u64>) -> Result<&'a [u8], Unavailable> {
        loop {
            let bytes = u32::try_from(buffer.len() * 8).map_err(|_| Unavailable)?;
            let mut actual = 0_u32;
            let block = buffer.as_mut_ptr().cast::<PERF_DATA_HEADER>();
            // SAFETY: the query is open; the buffer holds `bytes` bytes, 8-byte aligned, which
            // the call writes at most and reports in `actual`.
            let read =
                unsafe { PerfQueryCounterData(self.handle, Some(block), bytes, &raw mut actual) };
            let needed = usize::try_from(actual).map_err(|_| Unavailable)?;
            let short = read == ERROR_NOT_ENOUGH_MEMORY.0 || read == ERROR_INSUFFICIENT_BUFFER.0;
            if short && needed > buffer.len() * 8 {
                buffer.resize(needed.div_ceil(8), 0);
                continue;
            }
            if read != DONE || needed > buffer.len() * 8 {
                return Err(Unavailable);
            }
            // SAFETY: the call wrote `needed` bytes at the buffer's start, inside it as checked;
            // they live as long as the borrow of `buffer`.
            return Ok(unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), needed) });
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query is ours and closed once.
        let _closed = unsafe { PerfCloseQueryHandle(self.handle) };
    }
}

// SAFETY: the handle is owned by this value alone, and a `PerfLib` query may be used from any
// thread, one call at a time, which `&mut self` ensures.
unsafe impl Send for Query {}

/// The platform's [`GpuCounters`]: one [`Query`] per pid under evaluation.
pub(crate) struct PerfCounters {
    queries: Vec<(u32, Query)>,
    buffer: Vec<u64>,
    name: String,
}

impl Default for PerfCounters {
    fn default() -> Self {
        Self { queries: Vec::new(), buffer: vec![0; START_BYTES / 8], name: String::new() }
    }
}

impl GpuCounters for PerfCounters {
    fn read(&mut self, pid: u32) -> Result<Option<EngineTimes>, Unavailable> {
        let index = if let Some(index) = self.queries.iter().position(|(p, _)| *p == pid) {
            index
        } else {
            self.queries.push((pid, Query::open(pid)?));
            self.queries.len() - 1
        };
        let Some((_, query)) = self.queries.get(index) else { return Err(Unavailable) };
        let read = query.read(&mut self.buffer).and_then(|block| parse(block, pid, &mut self.name));
        if !matches!(read, Ok(Some(_))) {
            // The next read opens the query again (module doc, One query per pid).
            self.queries.swap_remove(index);
        }
        read
    }

    fn close(&mut self, pid: u32) {
        self.queries.retain(|(p, _)| *p != pid);
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
