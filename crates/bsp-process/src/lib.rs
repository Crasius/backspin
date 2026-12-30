//! A program of Backspin yields to the game (PL-07): below-normal priority, its threads on the CCD
//! without the 3D V-Cache, and `EcoQoS` while it only waits. The recorder, its workers and the
//! add-on host behave by this one rule; nobody else places threads by the topology.
//!
//! - **Priority** ([`set_priority`]): `BELOW_NORMAL_PRIORITY_CLASS` for the whole process. A
//!   program that one of below-normal priority starts has it too, one that another starts has
//!   normal \[docs: `CreateProcessW`, `dwCreationFlags`\], so each says it itself.
//! - **CPU sets** ([`Processors`]): the L3 caches come from
//!   `GetLogicalProcessorInformationEx(RelationCache)`. When they differ in size, the CPU has a
//!   V-Cache die (the 9950X3D: 96 MB on the first CCD, 32 MB on the second); games run best there,
//!   so the process default CPU sets (`SetProcessDefaultCpuSets`) become the logical processors
//!   under the smaller L3. They hold for every thread that chose none itself, those that run
//!   already too. When all L3 caches are equal (no V-Cache, or one CCD) nothing is restricted.
//!   [`choose_cpu_sets`] is the pure decision.
//! - **`EcoQoS`** ([`set_efficiency_mode`], `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`): the
//!   recorder runs on efficient clocks while no game runs, and explicitly not while one does, so
//!   the pipeline is never throttled.

mod platform;

use std::io;

/// A logical processor by processor group and number within the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalProcessor {
    pub group: u16,
    pub number: u8,
}

/// One level-3 cache and the logical processors that share it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct L3Cache {
    pub bytes: u32,
    pub processors: Vec<LogicalProcessor>,
}

/// One CPU set as `GetSystemCpuSetInformation` lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuSet {
    pub id: u32,
    pub processor: LogicalProcessor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuSetChoice {
    /// Every processor may run it.
    Unrestricted,
    /// The CPU set ids under the smaller L3 caches.
    Restrict(Vec<u32>),
}

/// The CPU sets beside a game (crate doc).
pub fn choose_cpu_sets(caches: &[L3Cache], sets: &[CpuSet]) -> CpuSetChoice {
    let (Some(smallest), Some(largest)) =
        (caches.iter().map(|c| c.bytes).min(), caches.iter().map(|c| c.bytes).max())
    else {
        return CpuSetChoice::Unrestricted;
    };
    if smallest == largest {
        return CpuSetChoice::Unrestricted;
    }
    let chosen: Vec<LogicalProcessor> = caches
        .iter()
        .filter(|c| c.bytes == smallest)
        .flat_map(|c| c.processors.iter().copied())
        .collect();
    let ids: Vec<u32> =
        sets.iter().filter(|s| chosen.contains(&s.processor)).map(|s| s.id).collect();
    // An empty or complete match means the two lists disagree; never pin to nothing or to
    // everything by accident.
    if ids.is_empty() || ids.len() == sets.len() {
        return CpuSetChoice::Unrestricted;
    }
    CpuSetChoice::Restrict(ids)
}

/// Where threads run beside a game on this PC, read from the topology once.
#[derive(Clone, Debug)]
pub struct Processors(CpuSetChoice);

impl Processors {
    pub fn read() -> io::Result<Self> {
        Ok(Self(choose_cpu_sets(&platform::l3_caches()?, &platform::cpu_sets()?)))
    }

    pub const fn choice(&self) -> &CpuSetChoice {
        &self.0
    }

    /// The CPU set ids beside a game; none where every processor may run it.
    pub fn ids(&self) -> &[u32] {
        match &self.0 {
            CpuSetChoice::Unrestricted => &[],
            CpuSetChoice::Restrict(ids) => ids,
        }
    }

    /// Keeps the whole process there, or (not `is_beside_game`) lets it run anywhere again.
    pub fn keep_process(&self, is_beside_game: bool) -> io::Result<()> {
        // Where nothing is restricted there is nothing to lift either.
        if self.ids().is_empty() {
            return Ok(());
        }
        platform::set_default_cpu_sets(if is_beside_game { self.ids() } else { &[] })
    }
}

/// What [`tune`] did, for the log.
#[derive(Debug)]
pub struct Tuning {
    pub priority: io::Result<()>,
    /// The choice and, for a restriction, whether Windows took it.
    pub cpu_sets: io::Result<CpuSetChoice>,
}

/// Lowers the priority and picks the CPU sets of the process for good, once at start: for a program
/// that works beside a game or not at all.
pub fn tune() -> Tuning {
    let place = |own: Processors| own.keep_process(true).map(|()| own.0);
    Tuning { priority: set_priority(true), cpu_sets: Processors::read().and_then(place) }
}

/// Below normal, or normal again, for the whole process.
pub fn set_priority(is_below_normal: bool) -> io::Result<()> {
    platform::set_priority(is_below_normal)
}

/// `EcoQoS` on or off for the whole process.
pub fn set_efficiency_mode(on: bool) -> io::Result<()> {
    platform::set_eco_qos(on)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processors(group: u16, numbers: std::ops::Range<u8>) -> Vec<LogicalProcessor> {
        numbers.map(|number| LogicalProcessor { group, number }).collect()
    }

    /// CPU set ids as Windows numbers them: 256 plus the processor index.
    fn sets(count: u8) -> Vec<CpuSet> {
        processors(0, 0..count)
            .into_iter()
            .map(|processor| CpuSet { id: 256 + u32::from(processor.number), processor })
            .collect()
    }

    #[test]
    fn a_9950x3d_runs_us_on_the_ccd_without_v_cache() {
        let caches = [
            L3Cache { bytes: 96 << 20, processors: processors(0, 0..16) },
            L3Cache { bytes: 32 << 20, processors: processors(0, 16..32) },
        ];
        let expected: Vec<u32> = (272..288).collect();
        assert_eq!(choose_cpu_sets(&caches, &sets(32)), CpuSetChoice::Restrict(expected));
    }

    #[test]
    fn equal_caches_or_a_single_ccd_leave_us_unrestricted() {
        let two_equal = [
            L3Cache { bytes: 32 << 20, processors: processors(0, 0..16) },
            L3Cache { bytes: 32 << 20, processors: processors(0, 16..32) },
        ];
        assert_eq!(choose_cpu_sets(&two_equal, &sets(32)), CpuSetChoice::Unrestricted);
        let one_v_cache = [L3Cache { bytes: 96 << 20, processors: processors(0, 0..16) }];
        assert_eq!(choose_cpu_sets(&one_v_cache, &sets(16)), CpuSetChoice::Unrestricted);
        assert_eq!(choose_cpu_sets(&[], &sets(16)), CpuSetChoice::Unrestricted);
    }

    #[test]
    fn lists_that_disagree_never_pin_us_to_nothing() {
        let caches = [
            L3Cache { bytes: 96 << 20, processors: processors(0, 0..8) },
            L3Cache { bytes: 32 << 20, processors: processors(1, 0..8) },
        ];
        // No CPU set of group 1 is listed.
        assert_eq!(choose_cpu_sets(&caches, &sets(8)), CpuSetChoice::Unrestricted);
    }

    #[test]
    #[ignore = "local: reads this machine's cache topology and CPU sets, changes nothing"]
    fn this_machine_gets_a_choice() {
        let caches = platform::l3_caches().unwrap();
        let sets = platform::cpu_sets().unwrap();
        let choice = choose_cpu_sets(&caches, &sets);
        let sizes: Vec<u32> = caches.iter().map(|c| c.bytes >> 20).collect();
        println!("L3 caches (MiB): {sizes:?}; {} CPU sets; choice: {choice:?}", sets.len());
        assert!(!caches.is_empty() && !sets.is_empty());
    }
}
