//! The system call counter: every system call this process makes through `ntdll` and `win32u`,
//! by name.
//!
//! - **How.** Each stub (`mov r10, rcx; mov eax, <number>; test byte [0x7FFE0308], 1; jne;
//!   syscall; ret; int 2e; ret`, 32 position-independent bytes) is redirected with
//!   `mov rax, <copy>; jmp rax` to a copy of itself behind one `lock inc` of its own counter.
//!   Installed before the process has a second thread doing work; a thread already waiting in
//!   the kernel returns into the untouched `ret` behind the patched bytes. It changes this
//!   tool's own process only.
//! - **Arguments.** `NtOpenProcess` records the process id its `CLIENT_ID` (fourth argument, r9)
//!   asks for, `NtOpenThread` the thread id of its `CLIENT_ID` (the second word); `NtUserMessageCall` and `NtUserPostMessage` record their window (first argument,
//!   rcx). Each keeps the last [`RING`] values in a ring of its own.
//! - **Reading.** The counters are words that only `lock inc` writes; [`Syscalls::take`] reads
//!   them, takes the difference against the last mark and marks again.
#![expect(
    unsafe_code,
    reason = "patches this process's own system call stubs; each block is one operation"
)]

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::win;

/// The recorded arguments each special stub keeps (a power of two).
const RING: usize = 1024;
/// Bytes per trampoline of a plain stub.
const TRAMPOLINE: usize = 48;
/// Bytes per trampoline of a stub that records its argument: code, then the ring at [`CODE`].
const SPECIAL: usize = CODE + RING * 8;
/// The code part of a special trampoline.
const CODE: usize = 512;

/// What a recorded argument is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    ProcessId,
    ThreadId,
    Window,
}

/// The calls since the last mark: counts by name, and the recorded arguments by call.
pub struct Taken {
    pub calls: BTreeMap<String, u64>,
    pub args: BTreeMap<&'static str, Vec<u64>>,
}

/// The installed counter.
pub struct Syscalls {
    names: Vec<String>,
    counters: *const u64,
    last: Mutex<Vec<u64>>,
    /// Per special call: its stub index, its ring, its name.
    recorded: Vec<(usize, *const u64, &'static str)>,
}

// SAFETY: the counters and rings are written only by `lock inc` and aligned stores of the
// trampolines and read as volatile words; `last` is behind its mutex.
unsafe impl Sync for Syscalls {}
// SAFETY: as for Sync; the pointers point into this process's own allocation for its lifetime.
unsafe impl Send for Syscalls {}

/// The calls whose argument is recorded: name, where it is (the first argument itself, or the
/// word at this offset of the `CLIENT_ID` the fourth points at), what it is.
const SPECIALS: [(&str, Option<u8>, Arg); 4] = [
    ("NtOpenProcess", Some(0), Arg::ProcessId),
    ("NtOpenThread", Some(8), Arg::ThreadId),
    ("NtUserMessageCall", None, Arg::Window),
    ("NtUserPostMessage", None, Arg::Window),
];

/// The exports of the loaded module `name`, sorted by address.
fn exports(name: &str) -> Vec<(usize, String)> {
    let base = win::module(name);
    if base == 0 {
        return Vec::new();
    }
    let at = |offset: usize| win::read_u32(base + offset);
    let nt = base + at(0x3C);
    let export = base + win::read_u32(nt + 24 + 112);
    let count = win::read_u32(export + 0x18);
    let functions = base + win::read_u32(export + 0x1C);
    let names = base + win::read_u32(export + 0x20);
    let ordinals = base + win::read_u32(export + 0x24);
    let mut out: Vec<(usize, String)> = (0..count)
        .map(|i| {
            let name = win::c_string(base + win::read_u32(names + i * 4));
            let ordinal = win::read_u16(ordinals + i * 2);
            (base + win::read_u32(functions + ordinal * 4), name)
        })
        .collect();
    out.sort();
    out
}

/// Whether the 32 bytes at `address` are a system call stub.
fn is_stub(address: usize) -> bool {
    let code = win::bytes(address, 32);
    code.get(0..4) == Some(&[0x4C, 0x8B, 0xD1, 0xB8])
        && code.get(8..16) == Some(&[0xF6, 0x04, 0x25, 0x08, 0x03, 0xFE, 0x7F, 0x01])
        && code.get(18..21) == Some(&[0x0F, 0x05, 0xC3])
}

/// The rip-relative displacement from the end of a field of `len` bytes at `from` to `to`.
fn rel(from: usize, to: usize) -> [u8; 4] {
    let disp = i64::try_from(to).unwrap_or(0) - i64::try_from(from + 4).unwrap_or(0);
    i32::try_from(disp).expect("trampolines within 2 GB of their counters").to_le_bytes()
}

/// The code of a special trampoline at `code`: count, record the argument, run the stub.
fn special_code(code: usize, counter: usize, ring: usize, deref: Option<u8>) -> Vec<u8> {
    let mut bytes: Vec<u8> = vec![0xF0, 0x48, 0xFF, 0x05];
    bytes.extend(rel(code + bytes.len(), counter));
    if let Some(offset) = deref {
        // test r9, r9; jz <stub copy>; mov rax, [r9 + offset] (the 25 bytes of the ring store
        // follow the load)
        bytes.extend([0x4D, 0x85, 0xC9, 0x74, 0x1D, 0x49, 0x8B, 0x41, offset]);
    } else {
        // mov rax, rcx
        bytes.extend([0x48, 0x89, 0xC8]);
    }
    // mov r11, [rip + counter]; and r11d, RING - 1; lea r10, [rip + ring]; mov [r10 + r11*8], rax
    bytes.extend([0x4C, 0x8B, 0x1D]);
    bytes.extend(rel(code + bytes.len(), counter));
    bytes.extend([0x41, 0x81, 0xE3]);
    bytes.extend(u32::try_from(RING - 1).unwrap_or(0).to_le_bytes());
    bytes.extend([0x4C, 0x8D, 0x15]);
    bytes.extend(rel(code + bytes.len(), ring));
    bytes.extend([0x4B, 0x89, 0x04, 0xDA]);
    bytes
}

impl Syscalls {
    /// Redirects every stub (module doc, How). Call it first in `main`.
    pub fn install() -> Self {
        let mut stubs: Vec<(usize, String)> = Vec::new();
        for module in ["ntdll.dll", "win32u.dll"] {
            for (address, name) in exports(module) {
                if name.starts_with("Nt")
                    && is_stub(address)
                    && !stubs.iter().any(|s| s.0 == address)
                {
                    stubs.push((address, name));
                }
            }
        }
        let n = stubs.len();
        let memory = win::alloc_rwx(n * TRAMPOLINE + n * 8 + SPECIALS.len() * SPECIAL);
        let counters = memory + n * TRAMPOLINE;
        let extra = counters + n * 8;
        let mut target: Vec<usize> = (0..n).map(|i| memory + i * TRAMPOLINE).collect();
        for (i, (address, _)) in stubs.iter().enumerate() {
            let tramp = memory + i * TRAMPOLINE;
            let mut code = vec![0xF0, 0x48, 0xFF, 0x05];
            code.extend(rel(tramp + 4, counters + i * 8));
            code.extend(win::bytes(*address, 32));
            win::write(tramp, &code);
        }
        let mut recorded = Vec::new();
        for (k, (name, deref, _)) in SPECIALS.iter().enumerate() {
            let Some(i) = stubs.iter().position(|s| s.1 == *name) else { continue };
            let code = extra + k * SPECIAL;
            let ring = code + CODE;
            let mut bytes = special_code(code, counters + i * 8, ring, *deref);
            bytes.extend(win::bytes(stubs.get(i).map_or(0, |s| s.0), 32));
            win::write(code, &bytes);
            target[i] = code;
            recorded.push((i, ring as *const u64, *name));
        }
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for module in ["ntdll.dll", "win32u.dll"] {
            let base = win::module(module);
            let inside = stubs.iter().map(|s| s.0).filter(|a| *a >= base && *a < base + 0x40_0000);
            let (lo, hi) = inside.fold((usize::MAX, 0), |(lo, hi), a| (lo.min(a), hi.max(a)));
            if hi > 0 {
                ranges.push((lo & !0xFFF, hi + 32));
            }
        }
        for (lo, hi) in &ranges {
            assert!(win::protect_rwx(*lo, hi - lo), "the stubs' pages could not be made writable");
        }
        // From here to the end of the loop this thread makes no system call.
        for ((address, _), tramp) in stubs.iter().zip(&target) {
            let mut jump = vec![0x48, 0xB8];
            jump.extend(u64::try_from(*tramp).unwrap_or(0).to_le_bytes());
            jump.extend([0xFF, 0xE0]);
            win::write(*address, &jump);
        }
        for (lo, hi) in &ranges {
            win::flush(*lo, hi - lo);
        }
        Self {
            names: stubs.into_iter().map(|s| s.1).collect(),
            counters: counters as *const u64,
            last: Mutex::new(vec![0; n]),
            recorded,
        }
    }

    /// The number of redirected stubs.
    pub fn stubs(&self) -> usize {
        self.names.len()
    }

    fn now(&self) -> Vec<u64> {
        (0..self.names.len()).map(|i| win::read_volatile(self.counters.wrapping_add(i))).collect()
    }

    /// Forgets the calls so far.
    pub fn mark(&self) {
        *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.now();
    }

    /// The recorded arguments of each special call between the counts `last` and `now`.
    fn recorded_since(&self, last: &[u64], now: &[u64]) -> BTreeMap<&'static str, Vec<u64>> {
        let mut args = BTreeMap::new();
        for (i, ring, name) in &self.recorded {
            let (from, to) =
                (last.get(*i).copied().unwrap_or(0), now.get(*i).copied().unwrap_or(0));
            let seen = to.saturating_sub(from).min(RING as u64);
            let values = (to + 1 - seen..=to)
                .filter(|c| *c > from)
                .map(|c| {
                    win::read_volatile(
                        ring.wrapping_add(usize::try_from(c).unwrap_or(0) & (RING - 1)),
                    )
                })
                .collect();
            args.insert(*name, values);
        }
        args
    }

    /// The recorded arguments since the last mark, without marking: what a resolver reads
    /// while the phase runs.
    pub fn peek(&self) -> BTreeMap<&'static str, Vec<u64>> {
        let now = self.now();
        let last = self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.recorded_since(&last, &now)
    }

    /// The calls since the last mark (module doc, Reading); marks again.
    pub fn take(&self) -> Taken {
        let now = self.now();
        let mut last = self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut calls = BTreeMap::new();
        for ((now, last), name) in now.iter().zip(last.iter()).zip(&self.names) {
            if now > last {
                calls.insert(name.clone(), now - last);
            }
        }
        let args = self.recorded_since(&last, &now);
        *last = now;
        Taken { calls, args }
    }
}

/// What a recorded argument of `call` is.
pub fn arg_of(call: &str) -> Option<Arg> {
    SPECIALS.iter().find(|s| s.0 == call).map(|s| s.2)
}
