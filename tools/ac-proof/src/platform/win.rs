//! The Windows calls of the tool, each behind a safe function. The tool's own reads of its own
//! process (the handle table, the handle trace, its memory) and the two controls; the reads it
//! proves are `bsp_capture::proof`'s.
#![expect(
    unsafe_code,
    reason = "Win32 and NT calls on this tool's own process; each block is one call"
)]

use std::ffi::{CStr, c_char, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetCurrentProcessId() -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetProcessId(handle: isize) -> u32;
    fn GetProcessIdOfThread(handle: isize) -> u32;
    fn VirtualAlloc(at: *const c_void, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualProtect(at: *const c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, at: *const c_void, size: usize) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
    fn Thread32First(snapshot: isize, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: isize, entry: *mut ThreadEntry) -> i32;
}

/// `THREADENTRY32`.
#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    owner: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

/// `TH32CS_SNAPTHREAD`.
const SNAP_THREAD: u32 = 4;

/// The process that owns the thread `tid` now, from a thread snapshot (no handle to any
/// process or thread); 0 when no thread has that id any more.
pub fn thread_owner(tid: u64) -> u32 {
    // SAFETY: a plain call; the snapshot handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(SNAP_THREAD, 0) };
    if snapshot == -1 {
        return 0;
    }
    let mut entry = ThreadEntry { size: 28, ..ThreadEntry::default() };
    // SAFETY: `entry` is a valid local with its size set.
    let mut more = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
    let mut owner = 0;
    while more {
        if u64::from(entry.thread) == tid {
            owner = entry.owner;
            break;
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &raw mut entry) } != 0;
    }
    close(snapshot);
    owner
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        handle: isize,
        class: u32,
        buf: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> i32;
    fn NtSetInformationProcess(handle: isize, class: u32, buf: *const c_void, len: u32) -> i32;
    fn NtQueryObject(handle: isize, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetShellWindow() -> isize;
}

/// `ProcessHandleTracing`.
const HANDLE_TRACING: u32 = 32;
/// `ProcessHandleInformation`.
const HANDLE_INFORMATION: u32 = 51;
/// `STATUS_INFO_LENGTH_MISMATCH`.
const LENGTH_MISMATCH: i32 = 0xC000_0004_u32.cast_signed();
/// `PROCESS_QUERY_LIMITED_INFORMATION`.
const QUERY_LIMITED: u32 = 0x1000;
/// The trace slots asked for.
const SLOTS: u32 = 16_384;
/// The size of one `PROCESS_HANDLE_TRACING_ENTRY`.
const TRACE_ENTRY: usize = 160;

pub fn own_pid() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentProcessId() }
}

fn me() -> isize {
    // SAFETY: a plain call; the pseudo handle needs no close.
    unsafe { GetCurrentProcess() }
}

/// The base of the loaded module `name`, 0 when it is not loaded.
pub fn module(name: &str) -> usize {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated and lives for the call.
    let base = unsafe { GetModuleHandleW(wide.as_ptr()) };
    base.cast_unsigned()
}

/// The `u32` at `address` of a loaded image, as `usize`.
pub fn read_u32(address: usize) -> usize {
    // SAFETY: the callers read inside a loaded module's headers and export tables.
    let value = unsafe { (address as *const u32).read_unaligned() };
    usize::try_from(value).unwrap_or(0)
}

/// The `u16` at `address` of a loaded image, as `usize`.
pub fn read_u16(address: usize) -> usize {
    // SAFETY: as for `read_u32`.
    let value = unsafe { (address as *const u16).read_unaligned() };
    usize::from(value)
}

/// The NUL-terminated string at `address` of a loaded image.
pub fn c_string(address: usize) -> String {
    // SAFETY: an export name of a loaded module, NUL-terminated.
    let text = unsafe { CStr::from_ptr(address as *const c_char) };
    text.to_string_lossy().into_owned()
}

/// A copy of `len` bytes at `address` of a loaded image.
pub fn bytes(address: usize, len: usize) -> Vec<u8> {
    // SAFETY: the callers read a stub's 32 bytes inside a loaded module's code.
    unsafe { std::slice::from_raw_parts(address as *const u8, len) }.to_vec()
}

/// Writes `code` at `address`, memory this process made writable.
pub fn write(address: usize, code: &[u8]) {
    // SAFETY: the callers write into their own allocation or into stub pages they unprotected,
    // and `code` does not overlap them.
    unsafe { (address as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len()) };
}

/// A volatile read of the word at `at`.
pub fn read_volatile(at: *const u64) -> u64 {
    // SAFETY: the callers read a counter or ring slot of the trampolines' allocation.
    unsafe { at.read_volatile() }
}

/// `size` bytes of readable, writable and executable memory of this process.
pub fn alloc_rwx(size: usize) -> usize {
    // SAFETY: a fresh reservation and commit (MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).
    let memory = unsafe { VirtualAlloc(std::ptr::null(), size, 0x3000, 0x40) };
    assert!(!memory.is_null(), "no memory for the trampolines");
    memory as usize
}

/// Makes `len` bytes at `at` writable and executable.
pub fn protect_rwx(at: usize, len: usize) -> bool {
    let mut old = 0_u32;
    // SAFETY: a range of this process's own loaded code; `old` is a valid local.
    unsafe { VirtualProtect(at as *const c_void, len, 0x40, &raw mut old) != 0 }
}

/// Flushes the instruction cache over `len` bytes at `at`.
pub fn flush(at: usize, len: usize) {
    // SAFETY: a range of this process's own code.
    let _flushed = unsafe { FlushInstructionCache(me(), at as *const c_void, len) };
}

/// The process that owns `hwnd`; 0 for a window that is gone.
pub fn window_pid(hwnd: u64) -> u32 {
    let mut pid = 0_u32;
    // SAFETY: `pid` is a valid local; any handle value is allowed and a stale one returns 0.
    let _thread = unsafe {
        GetWindowThreadProcessId(isize::try_from(hwnd.cast_signed()).unwrap_or(0), &raw mut pid)
    };
    pid
}

/// The process of the shell's window; 0 without one.
pub fn shell_pid() -> u32 {
    // SAFETY: a plain query.
    let shell = unsafe { GetShellWindow() };
    window_pid(u64::try_from(shell).unwrap_or(0))
}

/// One entry of this process's handle table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub value: isize,
    pub access: u32,
    pub kind: u32,
}

/// This process's handle table now (`ProcessHandleInformation`).
pub fn handles() -> Vec<Handle> {
    let mut len = 1_usize << 18;
    loop {
        let mut buf = vec![0_u64; len / 8];
        let mut ret = 0_u32;
        let size = u32::try_from(len).unwrap_or(u32::MAX);
        // SAFETY: `buf` holds `len` bytes, 8-byte aligned; `ret` is a valid local.
        let status = unsafe {
            NtQueryInformationProcess(
                me(),
                HANDLE_INFORMATION,
                buf.as_mut_ptr().cast(),
                size,
                &raw mut ret,
            )
        };
        if status == LENGTH_MISMATCH {
            len = usize::try_from(ret).unwrap_or(len) + 65_536;
            continue;
        }
        if status != 0 {
            return Vec::new();
        }
        let count = usize::try_from(buf.first().copied().unwrap_or(0)).unwrap_or(0);
        // Each PROCESS_HANDLE_TABLE_ENTRY_INFO is five words after the two-word header.
        return (0..count)
            .filter_map(|i| {
                let entry = buf.get(2 + i * 5..2 + i * 5 + 5)?;
                let value = isize::try_from(entry.first()?.cast_signed()).ok()?;
                let word = entry.get(3)?;
                let access = u32::try_from(word & 0xFFFF_FFFF).ok()?;
                let kind = u32::try_from(word >> 32).ok()?;
                Some(Handle { value, access, kind })
            })
            .collect();
    }
}

/// The type name of the handle `value` (`ObjectTypeInformation`); empty when it is gone.
pub fn type_name(value: isize) -> String {
    let mut buf = vec![0_u64; 512];
    let mut ret = 0_u32;
    // SAFETY: `buf` holds 4 kB, 8-byte aligned; a stale handle only fails the call.
    let status = unsafe { NtQueryObject(value, 2, buf.as_mut_ptr().cast(), 4096, &raw mut ret) };
    if status != 0 {
        return String::new();
    }
    // A UNICODE_STRING first: its byte length, then the buffer pointer, which points into `buf`.
    let bytes = usize::try_from(buf.first().copied().unwrap_or(0) & 0xFFFF).unwrap_or(0);
    let pointer = usize::try_from(buf.get(1).copied().unwrap_or(0)).unwrap_or(0);
    if pointer == 0 || bytes == 0 {
        return String::new();
    }
    // SAFETY: the call wrote the name into `buf` and pointed the string at it, `bytes` long.
    let units = unsafe { std::slice::from_raw_parts(pointer as *const u16, bytes / 2) };
    String::from_utf16_lossy(units)
}

/// The process a process or thread handle of this process points at.
pub fn target_of(value: isize, thread: bool) -> u32 {
    if thread {
        // SAFETY: a plain query of one of our handles; a stale one returns 0.
        unsafe { GetProcessIdOfThread(value) }
    } else {
        // SAFETY: as above.
        unsafe { GetProcessId(value) }
    }
}

/// Opens `pid` with `PROCESS_QUERY_LIMITED_INFORMATION`: the control that the counter and the
/// table see an open of another process. 0 when it is refused.
pub fn control_open(pid: u32) -> isize {
    // SAFETY: a plain call with the weakest access right; the caller closes the handle.
    unsafe { OpenProcess(QUERY_LIMITED, 0, pid) }
}

/// Closes a handle `control_open` returned.
pub fn close(handle: isize) {
    // SAFETY: a handle of ours, closed once.
    let _closed = unsafe { CloseHandle(handle) };
}

/// Starts tracing every handle this process opens and closes (what `!htrace` reads).
pub fn trace_begin() -> bool {
    // SAFETY: a zero-length set disables a running trace.
    let _off = unsafe { NtSetInformationProcess(me(), HANDLE_TRACING, std::ptr::null(), 0) };
    let enable = [0_u32, SLOTS];
    // SAFETY: PROCESS_HANDLE_TRACING_ENABLE_EX { Flags, TotalSlots }, 8 bytes.
    unsafe { NtSetInformationProcess(me(), HANDLE_TRACING, enable.as_ptr().cast(), 8) == 0 }
}

/// Ends the trace: the opens and the closes it holds.
pub fn trace_end() -> (usize, usize) {
    let len = 16 + usize::try_from(SLOTS).unwrap_or(0) * TRACE_ENTRY + 4096;
    let mut buf = vec![0_u64; len / 8];
    let mut ret = 0_u32;
    let size = u32::try_from(len).unwrap_or(u32::MAX);
    // SAFETY: `buf` holds `len` bytes, 8-byte aligned; `ret` is a valid local.
    let status = unsafe {
        NtQueryInformationProcess(me(), HANDLE_TRACING, buf.as_mut_ptr().cast(), size, &raw mut ret)
    };
    // SAFETY: a zero-length set disables the trace.
    let _off = unsafe { NtSetInformationProcess(me(), HANDLE_TRACING, std::ptr::null(), 0) };
    if status != 0 {
        return (0, 0);
    }
    let total = usize::try_from(buf.get(1).copied().unwrap_or(0) & 0xFFFF_FFFF).unwrap_or(0);
    let (mut opens, mut closes) = (0, 0);
    for i in 0..total.min(usize::try_from(SLOTS).unwrap_or(0)) {
        // The entry's Type (1 open, 2 close) is its fourth word's low half.
        match buf.get(2 + i * (TRACE_ENTRY / 8) + 3).map(|w| w & 0xFFFF_FFFF) {
            Some(1) => opens += 1,
            Some(2) => closes += 1,
            _ => {}
        }
    }
    (opens, closes)
}
