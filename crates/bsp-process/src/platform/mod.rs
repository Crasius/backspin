//! The processors of this PC, and what the own process asks of Windows. Nothing here touches
//! another process (rule `anticheat`).
//!
//! The two topology calls fill variable-length records. They are read into a `u64` buffer (aligned
//! for the records) and parsed from its bytes at offsets taken from the struct definitions with
//! `offset_of!`, so no record is dereferenced through a cast pointer.
#![expect(unsafe_code, reason = "Win32 topology, priority, CPU set and power calls; one per block")]
#![warn(clippy::indexing_slicing)]

use std::io;
use std::mem::offset_of;

use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows_sys::Win32::System::SystemInformation::{
    CACHE_RELATIONSHIP, CacheUnified, GROUP_AFFINITY, GetLogicalProcessorInformationEx,
    GetSystemCpuSetInformation, RelationCache, SYSTEM_CPU_SET_INFORMATION,
    SYSTEM_CPU_SET_INFORMATION_0_0, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, NORMAL_PRIORITY_CLASS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
    SetProcessDefaultCpuSets, SetProcessInformation,
};

use crate::{CpuSet, L3Cache, LogicalProcessor};

/// Below normal, or normal again, for the whole process.
pub(crate) fn set_priority(is_below: bool) -> io::Result<()> {
    let class = if is_below { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS };
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the pseudo handle of the current process is always valid; no pointer is passed.
    done(unsafe { SetPriorityClass(process, class) })
}

/// `EcoQoS` on, or explicitly off, for the whole process.
pub(crate) fn set_eco_qos(on: bool) -> io::Result<()> {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    let size = u32::try_from(size_of::<PROCESS_POWER_THROTTLING_STATE>()).unwrap_or(0);
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the pointer and size describe `state`, a live local of the documented type for
    // ProcessPowerThrottling; the call only reads it.
    done(unsafe {
        SetProcessInformation(process, ProcessPowerThrottling, (&raw const state).cast(), size)
    })
}

/// The CPU sets of every thread that chose none itself; none lifts the restriction.
pub(crate) fn set_default_cpu_sets(ids: &[u32]) -> io::Result<()> {
    let count = u32::try_from(ids.len()).unwrap_or(0);
    let first = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `first` points to `count` ids that live through the call, or is null with a count of
    // 0, which the call documents as clearing the process default.
    done(unsafe { SetProcessDefaultCpuSets(process, first, count) })
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Fails unless a size query failed for the size alone, as it does.
fn asked(result: i32) -> io::Result<()> {
    let is_size =
        |error: &io::Error| error.raw_os_error() == Some(ERROR_INSUFFICIENT_BUFFER.cast_signed());
    match done(result) {
        Err(error) if !is_size(&error) => Err(error),
        _ => Ok(()),
    }
}

/// The level-3 caches and the processors that share each.
pub(crate) fn l3_caches() -> io::Result<Vec<L3Cache>> {
    let mut len = 0_u32;
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes.
    asked(unsafe {
        GetLogicalProcessorInformationEx(RelationCache, std::ptr::null_mut(), &raw mut len)
    })?;
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    done(unsafe { GetLogicalProcessorInformationEx(RelationCache, start, &raw mut len) })?;
    Ok(parse_caches(&bytes_of(&buffer, len)))
}

/// Every CPU set of the system.
pub(crate) fn cpu_sets() -> io::Result<Vec<CpuSet>> {
    let mut len = 0_u32;
    let system = std::ptr::null_mut();
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes; a null process
    // handle asks for the system's sets.
    asked(unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &raw mut len, system, 0) })?;
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_CPU_SET_INFORMATION>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    done(unsafe { GetSystemCpuSetInformation(start, len, &raw mut len, system, 0) })?;
    Ok(parse_cpu_sets(&bytes_of(&buffer, len)))
}

fn bytes_of(buffer: &[u64], len: u32) -> Vec<u8> {
    let len = usize::try_from(len).unwrap_or(0);
    buffer.iter().flat_map(|word| word.to_ne_bytes()).take(len).collect()
}

fn read<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    read(bytes, at).map(u16::from_ne_bytes)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    read(bytes, at).map(u32::from_ne_bytes)
}

/// Walks records that start with their own size at `size_at`.
fn records(bytes: &[u8], size_at: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let size = usize::try_from(read_u32(rest, size_at)?).ok().filter(|&s| s > 0)?;
        let record = rest.get(..size)?;
        rest = rest.get(size..)?;
        Some(record)
    })
}

fn parse_caches(bytes: &[u8]) -> Vec<L3Cache> {
    let base = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let size_at = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
    let level_at = base + offset_of!(CACHE_RELATIONSHIP, Level);
    let type_at = base + offset_of!(CACHE_RELATIONSHIP, Type);
    let bytes_at = base + offset_of!(CACHE_RELATIONSHIP, CacheSize);
    let groups_at = base + offset_of!(CACHE_RELATIONSHIP, GroupCount);
    let masks_at = base + offset_of!(CACHE_RELATIONSHIP, Anonymous);
    let mask_size = size_of::<GROUP_AFFINITY>();
    let unified = CacheUnified.cast_unsigned();
    records(bytes, size_at)
        .filter(|r| r.get(level_at) == Some(&3) && read_u32(r, type_at) == Some(unified))
        .filter_map(|r| {
            // Windows before 20H2 leaves GroupCount at 0 and fills one mask.
            let groups = usize::from(read_u16(r, groups_at)?.max(1));
            let processors = (0..groups)
                .filter_map(|g| group_processors(r, masks_at + g * mask_size))
                .flatten()
                .collect();
            Some(L3Cache { bytes: read_u32(r, bytes_at)?, processors })
        })
        .collect()
}

/// The processors of one `GROUP_AFFINITY` at `at`.
fn group_processors(record: &[u8], at: usize) -> Option<Vec<LogicalProcessor>> {
    let mask = usize::from_ne_bytes(read(record, at + offset_of!(GROUP_AFFINITY, Mask))?);
    let group = read_u16(record, at + offset_of!(GROUP_AFFINITY, Group))?;
    let bits = u8::try_from(usize::BITS).unwrap_or(u8::MAX);
    Some(
        (0..bits)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|number| LogicalProcessor { group, number })
            .collect(),
    )
}

fn parse_cpu_sets(bytes: &[u8]) -> Vec<CpuSet> {
    let base = offset_of!(SYSTEM_CPU_SET_INFORMATION, Anonymous);
    let size_at = offset_of!(SYSTEM_CPU_SET_INFORMATION, Size);
    let id_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, Id);
    let group_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, Group);
    let number_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, LogicalProcessorIndex);
    records(bytes, size_at)
        .filter_map(|r| {
            let processor =
                LogicalProcessor { group: read_u16(r, group_at)?, number: *r.get(number_at)? };
            Some(CpuSet { id: read_u32(r, id_at)?, processor })
        })
        .collect()
}
