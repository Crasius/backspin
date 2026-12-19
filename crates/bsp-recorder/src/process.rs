//! The recorder yields to the game (PL-07): below-normal priority, its threads on the
//! CCD without the 3D V-Cache, and `EcoQoS` while no game runs.
//!
//! - Priority: `BELOW_NORMAL_PRIORITY_CLASS` for the whole process, once at start.
//! - CPU sets: the L3 caches come from `GetLogicalProcessorInformationEx(RelationCache)`. When
//!   they differ in size, the CPU has a V-Cache die (the 9950X3D: 96 MB on the first CCD, 32 MB
//!   on the second); games run best there, so the process default CPU sets
//!   (`SetProcessDefaultCpuSets`) become the logical processors under the smaller L3. When all
//!   L3 caches are equal (no V-Cache, or one CCD) nothing is restricted. Once at start, before
//!   the pipeline starts, so every thread of the process inherits it. [`choose_cpu_sets`] is the
//!   pure decision.
//! - `EcoQoS` (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`): on while no game runs, so the idle
//!   tray process runs on efficient clocks; explicitly off while a game runs, so the pipeline is
//!   never throttled. The control thread switches it when the state crosses that line.

use crate::platform;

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
    /// Every processor may run the recorder.
    Unrestricted,
    /// The CPU set ids under the smaller L3 caches.
    Restrict(Vec<u32>),
}

/// The CPU sets for the recorder (module doc).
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

/// What [`tune`] did, for the log.
#[derive(Debug)]
pub struct Tuning {
    pub priority: Result<(), String>,
    /// The choice and, for a restriction, whether Windows took it.
    pub cpu_sets: Result<CpuSetChoice, String>,
}

/// Lowers the priority and picks the CPU sets of the process; once at start.
pub fn tune() -> Tuning {
    let priority = platform::set_below_normal_priority().map_err(|e| e.to_string());
    let cpu_sets = platform::l3_caches()
        .and_then(|caches| Ok((caches, platform::cpu_sets()?)))
        .map(|(caches, sets)| choose_cpu_sets(&caches, &sets))
        .and_then(|choice| {
            if let CpuSetChoice::Restrict(ids) = &choice {
                platform::set_default_cpu_sets(ids)?;
            }
            Ok(choice)
        })
        .map_err(|e| e.to_string());
    Tuning { priority, cpu_sets }
}

/// `EcoQoS` on or off for the whole process.
pub fn set_efficiency_mode(on: bool) -> std::io::Result<()> {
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
    fn a_9950x3d_runs_the_recorder_on_the_ccd_without_v_cache() {
        let caches = [
            L3Cache { bytes: 96 << 20, processors: processors(0, 0..16) },
            L3Cache { bytes: 32 << 20, processors: processors(0, 16..32) },
        ];
        let expected: Vec<u32> = (272..288).collect();
        assert_eq!(choose_cpu_sets(&caches, &sets(32)), CpuSetChoice::Restrict(expected));
    }

    #[test]
    fn equal_caches_or_a_single_ccd_leave_the_recorder_unrestricted() {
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
    fn lists_that_disagree_never_pin_the_recorder_to_nothing() {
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
