//! Where a storage's work threads run (PL-07; `docs/architecture.md`, Cloud, While a game
//! runs): [`NetworkThreads`] keeps a thread that talks to the storage's remote side (a fetch for
//! the player, an upload) below normal priority and, while the recorder reports a game, on the
//! processors the recorder uses, so the work never takes a core the game runs on.
//!
//! - **The recorder's processors** follow the recorder's own rule (`bsp-recorder`, module
//!   `process`, `choose_cpu_sets`): where the level-3 caches differ in size (a CPU with a
//!   V-Cache die), the processors under the smaller caches; on every other CPU no restriction.
//!   The rule is general and read from the topology once; it is not set for one machine. It
//!   stands here a second time because the recorder is a binary no crate links; the two must
//!   say the same.
//! - **Per thread, on change.** The thread asks before each block
//!   ([`NetworkThreads::place_current`]); the priority is set once and the CPU sets
//!   (`SetThreadSelectedCpuSets`) only when the game's state changed since its last ask, so
//!   the ask costs one atomic load otherwise. Without a game the thread runs anywhere again.
//! - A call that fails leaves the thread where it was: placement is a courtesy to the game,
//!   never a condition of the work.
//!
//! The topology calls fill variable-length records. They are read into a `u64` buffer (aligned
//! for the records) and parsed from its bytes at offsets taken from the struct definitions, so
//! no record is dereferenced through a cast pointer.
#![warn(clippy::indexing_slicing)]

use std::cell::Cell;
use std::mem::offset_of;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::System::SystemInformation::{
    CACHE_RELATIONSHIP, CacheUnified, GROUP_AFFINITY, GetLogicalProcessorInformationEx,
    GetSystemCpuSetInformation, RelationCache, SYSTEM_CPU_SET_INFORMATION,
    SYSTEM_CPU_SET_INFORMATION_0_0, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};

/// A logical processor by processor group and number within the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Processor {
    group: u16,
    number: u8,
}

/// One level-3 cache and the logical processors that share it.
#[derive(Clone, Debug)]
struct L3Cache {
    bytes: u32,
    processors: Vec<Processor>,
}

/// One CPU set as `GetSystemCpuSetInformation` lists it.
#[derive(Clone, Copy, Debug)]
struct CpuSet {
    id: u32,
    processor: Processor,
}

thread_local! {
    /// The game state this thread was placed for last; `None` before its first ask.
    static PLACED_FOR: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The placement of a storage's work threads (module doc).
#[derive(Debug, Default)]
pub struct NetworkThreads {
    game: AtomicBool,
    /// The CPU set ids of the recorder's processors; empty where it runs unrestricted.
    recorder_sets: OnceLock<Vec<u32>>,
}

impl NetworkThreads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the recorder reports a game now; the storage tells it on every report.
    pub fn set_game(&self, running: bool) {
        self.game.store(running, Ordering::Relaxed);
    }

    /// Places the calling thread (module doc, Per thread, on change).
    pub fn place_current(&self) {
        self.place(|sets| {
            // A thread that could not be placed stays where it was (module doc).
            let _unplaced = select_cpu_sets(sets);
        });
    }

    /// [`Self::place_current`]; `select` takes the CPU sets the thread gets, none for anywhere.
    fn place(&self, select: impl FnOnce(&[u32])) {
        let game = self.game.load(Ordering::Relaxed);
        let placed_for = PLACED_FOR.get();
        if placed_for == Some(game) {
            return;
        }
        if placed_for.is_none()
            && let Err(error) = super::lower_thread_priority()
        {
            tracing::debug!("a work thread keeps its priority: {error}");
        }
        let sets = self.recorder_sets.get_or_init(|| recorder_sets(&l3_caches(), &cpu_sets()));
        // A thread that was never restricted has nothing to lift.
        if game && !sets.is_empty() {
            select(sets);
        } else if placed_for == Some(true) {
            select(&[]);
        }
        PLACED_FOR.set(Some(game));
    }
}

/// The CPU sets under the smaller level-3 caches (module doc, The recorder's processors);
/// empty for "no restriction".
fn recorder_sets(caches: &[L3Cache], sets: &[CpuSet]) -> Vec<u32> {
    let (Some(smallest), Some(largest)) =
        (caches.iter().map(|c| c.bytes).min(), caches.iter().map(|c| c.bytes).max())
    else {
        return Vec::new();
    };
    if smallest == largest {
        return Vec::new();
    }
    let under_smallest: Vec<Processor> = caches
        .iter()
        .filter(|c| c.bytes == smallest)
        .flat_map(|c| c.processors.iter().copied())
        .collect();
    let ids: Vec<u32> =
        sets.iter().filter(|s| under_smallest.contains(&s.processor)).map(|s| s.id).collect();
    // A complete match means the two lists disagree; never pin to everything by accident.
    if ids.len() == sets.len() { Vec::new() } else { ids }
}

/// Selects `ids` for the calling thread; none lifts the selection.
fn select_cpu_sets(ids: &[u32]) -> std::io::Result<()> {
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    let count = u32::try_from(ids.len()).unwrap_or(0);
    let first = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
    // SAFETY: `first` points to `count` ids that live through the call, or is null with a
    // count of 0, which the call documents as "lift the selection"; it changes the calling
    // thread only.
    let selected = unsafe { SetThreadSelectedCpuSets(thread, first, count) };
    if selected == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// The level-3 caches and the processors that share each; none when Windows does not tell.
fn l3_caches() -> Vec<L3Cache> {
    let mut len = 0_u32;
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes.
    unsafe { GetLogicalProcessorInformationEx(RelationCache, std::ptr::null_mut(), &raw mut len) };
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    let filled = unsafe { GetLogicalProcessorInformationEx(RelationCache, start, &raw mut len) };
    if filled == 0 {
        return Vec::new();
    }
    parse_caches(&bytes_of(&buffer, len))
}

/// Every CPU set of the system; none when Windows does not tell.
fn cpu_sets() -> Vec<CpuSet> {
    let mut len = 0_u32;
    let system = std::ptr::null_mut();
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes; a null process
    // handle asks for the system's sets.
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &raw mut len, system, 0) };
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_CPU_SET_INFORMATION>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    let filled = unsafe { GetSystemCpuSetInformation(start, len, &raw mut len, system, 0) };
    if filled == 0 {
        return Vec::new();
    }
    parse_cpu_sets(&bytes_of(&buffer, len))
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
fn group_processors(record: &[u8], at: usize) -> Option<Vec<Processor>> {
    let mask = usize::from_ne_bytes(read(record, at + offset_of!(GROUP_AFFINITY, Mask))?);
    let group = read_u16(record, at + offset_of!(GROUP_AFFINITY, Group))?;
    let bits = u8::try_from(usize::BITS).unwrap_or(u8::MAX);
    Some(
        (0..bits)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|number| Processor { group, number })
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
            let processor = Processor { group: read_u16(r, group_at)?, number: *r.get(number_at)? };
            Some(CpuSet { id: read_u32(r, id_at)?, processor })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::{GetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

    use super::*;

    fn processors(numbers: std::ops::Range<u8>) -> Vec<Processor> {
        numbers.map(|number| Processor { group: 0, number }).collect()
    }

    /// CPU set ids as Windows numbers them: 256 plus the processor index.
    fn sets(count: u8) -> Vec<CpuSet> {
        processors(0..count)
            .into_iter()
            .map(|processor| CpuSet { id: 256 + u32::from(processor.number), processor })
            .collect()
    }

    #[test]
    fn the_recorders_processors_are_those_under_the_smaller_l3_caches() {
        let cache = |bytes, numbers| L3Cache { bytes, processors: processors(numbers) };
        // A V-Cache CPU: 96 MB over the first sixteen processors, 32 MB over the others.
        let split = [cache(96 << 20, 0..16), cache(32 << 20, 16..32)];
        assert_eq!(recorder_sets(&split, &sets(32)), (272..288).collect::<Vec<u32>>());
        // Equal caches, one cache, no cache, lists that disagree: no restriction.
        let equal = [cache(32 << 20, 0..8), cache(32 << 20, 8..16)];
        assert_eq!(recorder_sets(&equal, &sets(16)), Vec::<u32>::new());
        assert_eq!(recorder_sets(&equal[..1], &sets(8)), Vec::<u32>::new());
        assert_eq!(recorder_sets(&[], &sets(8)), Vec::<u32>::new());
        assert_eq!(recorder_sets(&split, &sets(0)), Vec::<u32>::new());
        let all_small = [cache(96 << 20, 40..48), cache(32 << 20, 0..8)];
        assert_eq!(recorder_sets(&all_small, &sets(8)), Vec::<u32>::new(), "never everything");
    }

    /// Checks what the thread asks of Windows and that Windows takes it, not what is selected
    /// afterwards: a host tool that places threads itself may change that at any moment.
    #[test]
    fn a_network_thread_runs_below_normal_and_on_the_recorders_processors_while_a_game_runs() {
        let threads = NetworkThreads::new();
        let on_recorder = recorder_sets(&l3_caches(), &cpu_sets());
        println!(
            "observed: {} of {} CPU sets are the recorder's",
            on_recorder.len(),
            cpu_sets().len()
        );
        // The CPU sets one ask selects; `None` when it leaves them alone.
        let ask = || {
            let mut asked = None;
            threads.place(|sets| {
                select_cpu_sets(sets).expect("Windows takes the CPU sets");
                asked = Some(sets.to_vec());
            });
            asked
        };
        // Where every processor is the recorder's there is nothing to select.
        let restricted = !on_recorder.is_empty();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert_eq!(ask(), None, "no game: anywhere");
                // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
                let thread = unsafe { GetCurrentThread() };
                // SAFETY: reads the priority of the calling thread.
                let priority = unsafe { GetThreadPriority(thread) };
                assert_eq!(priority, THREAD_PRIORITY_BELOW_NORMAL);
                threads.set_game(true);
                let on_game = restricted.then(|| on_recorder.clone());
                assert_eq!(ask(), on_game, "a game: the recorder's processors");
                assert_eq!(ask(), None, "placed already");
                threads.set_game(false);
                assert_eq!(ask(), Some(Vec::new()), "the game ended: anywhere again");
            });
        });
    }
}
