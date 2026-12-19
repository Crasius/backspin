use std::time::Duration;

use bsp_model::time::{Clock, QpcClock};
use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::pattern::PatternWindow;
use windows::Win32::System::Performance::{PERF_DATA_HEADER, PERF_MULTIPLE_INSTANCES};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;

use super::{Engine, PerfCounters, engine_of, parse};
use crate::evidence::{EngineTimes, GpuCounters, Unavailable};

/// Instance names as the counters showed them on a test PC.
#[test]
fn an_instance_name_gives_its_engine_kind_for_its_own_pid_only() {
    let cases = [
        ("pid_13732_luid_0x00000001_0x00016D97_phys_0_eng_0_engtype_3D", Some(Engine::ThreeD)),
        (
            "pid_13732_luid_0x00000001_0x00016d97_phys_0_eng_5_engtype_High Priority 3D",
            Some(Engine::ThreeD),
        ),
        (
            "pid_13732_luid_0x00000001_0x00016d97_phys_0_eng_3_engtype_VideoDecode",
            Some(Engine::Decode),
        ),
        (
            "pid_13732_luid_0x00000001_0x00016d97_phys_0_eng_4_engtype_Video Decode 1",
            Some(Engine::Decode),
        ),
        ("pid_13732_luid_0x00000001_0x00016d97_phys_0_eng_2_engtype_Copy", Some(Engine::Other)),
        ("pid_137320_luid_0x00000001_0x00016d97_phys_0_eng_0_engtype_3D", None),
        ("pid_1373_luid_0x00000001_0x00016d97_phys_0_eng_0_engtype_3D", None),
        ("_Total", None),
    ];
    for (name, expected) in cases {
        assert_eq!(engine_of(name, 13732), expected, "{name}");
    }
}

/// A `PerfQueryCounterData` block of one multi-instance counter with `instances` (name, value),
/// laid out as the module doc's The block says.
fn block(instances: &[(&str, u64)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in instances {
        let mut text: Vec<u8> = name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        text.resize((8 + text.len()).div_ceil(8) * 8 - 8, 0);
        body.extend(u32::try_from(8 + text.len()).unwrap().to_le_bytes());
        body.extend(0_u32.to_le_bytes());
        body.extend(text);
        body.extend(8_u32.to_le_bytes());
        body.extend(16_u32.to_le_bytes());
        body.extend(value.to_le_bytes());
    }
    let mut out = vec![0_u8; size_of::<PERF_DATA_HEADER>()];
    out[4..8].copy_from_slice(&1_u32.to_le_bytes());
    let counter = u32::try_from(24 + body.len()).unwrap();
    out.extend(0_u32.to_le_bytes());
    out.extend(u32::try_from(PERF_MULTIPLE_INSTANCES.0).unwrap().to_le_bytes());
    out.extend(counter.to_le_bytes());
    out.extend(0_u32.to_le_bytes());
    out.extend((counter - 16).to_le_bytes());
    out.extend(u32::try_from(instances.len()).unwrap().to_le_bytes());
    out.extend(body);
    let total = u32::try_from(out.len()).unwrap();
    out[0..4].copy_from_slice(&total.to_le_bytes());
    out
}

/// The block's parse sums the pid's own 3D and decode engines, skips another pid's and other
/// engines, gives no instance (also a counter of another type) as `None` and a block that does
/// not parse as unavailable.
#[test]
fn a_block_sums_its_pids_3d_and_decode_engines_and_a_broken_block_is_unavailable() {
    let names = [
        ("pid_7_luid_0x00000000_0x0000AB12_phys_0_eng_0_engtype_3D", 100),
        ("pid_7_luid_0x00000000_0x0000AB12_phys_0_eng_5_engtype_High Priority 3D", 20),
        ("pid_7_luid_0x00000000_0x0000AB12_phys_0_eng_3_engtype_VideoDecode", 5),
        ("pid_7_luid_0x00000000_0x0000AB12_phys_0_eng_2_engtype_Copy", 999),
        ("pid_70_luid_0x00000000_0x0000AB12_phys_0_eng_0_engtype_3D", 777),
    ];
    let full = block(&names);
    let mut name = String::new();
    assert_eq!(parse(&full, 7, &mut name), Ok(Some(EngineTimes { three_d: 120, decode: 5 })));
    assert_eq!(parse(&full, 8, &mut name), Ok(None), "no instance of the pid");
    assert_eq!(parse(&block(&[]), 7, &mut name), Ok(None));
    assert_eq!(parse(&full[..full.len() - 4], 7, &mut name), Err(Unavailable), "cut short");
    let mut other = full.clone();
    let kind = size_of::<PERF_DATA_HEADER>() + 4;
    other[kind..kind + 4].copy_from_slice(&1_u32.to_le_bytes());
    assert_eq!(parse(&other, 7, &mut name), Ok(None), "an error return counts no instance");
}

fn working_set() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap();
    // SAFETY: a plain call; the pseudo handle of this process needs no closing.
    let this = unsafe { GetCurrentProcess() };
    // SAFETY: a valid local of the size given.
    unsafe { GetProcessMemoryInfo(this, &raw mut counters, size) }.unwrap();
    counters.WorkingSetSize
}

/// The counter read on this process's own pattern window (rule `testing`, Platform FFI):
/// no instance before the window draws, then 3D running time that advances; and the cost numbers
/// of PL-07, printed: the first read (`PerfLib` opens the query), p50 and p99 over 200 reads, the
/// working set before the first read, after it and after closing.
#[test]
#[ignore = "gpu: opens a pattern window and reads this process's GPU Engine counters"]
fn this_process_has_no_instance_before_it_draws_and_advancing_3d_after() {
    let _watchdog = Watchdog::new("gpu counters", Duration::from_secs(60));
    let pid = std::process::id();
    let before = working_set();
    let mut counters = PerfCounters::default();
    let start = QpcClock.now();
    assert_eq!(counters.read(pid), Ok(None), "no device, no instance");
    let first_us = QpcClock.now().since(start).as_hns() / 10;
    let after_first = working_set();
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let first = loop {
        if let Ok(Some(first)) = counters.read(pid) {
            break first;
        }
    };
    // The window renders while the reads run; the watchdog bounds a GPU that never runs it.
    let later = loop {
        let read = counters.read(pid).ok().flatten().expect("the instance stays");
        if read.three_d > first.three_d {
            break read;
        }
    };
    let mut times: Vec<i64> = (0..200)
        .map(|_| {
            let start = QpcClock.now();
            let _read = counters.read(pid);
            QpcClock.now().since(start).as_hns() / 10
        })
        .collect();
    times.sort_unstable();
    let at = |q: usize| times[(times.len() - 1) * q / 100];
    let opened = working_set();
    counters.close(pid);
    let closed = working_set();
    let rendered = window.close().unwrap();
    println!(
        "first read {first_us} us; reads p50 {} us, p99 {} us; working set {} KB before, {} KB \
         after the first read, {} KB after 200 reads, {} KB after closing; 3D {} -> {} hns; \
         {rendered} frames",
        at(50),
        at(99),
        before / 1024,
        after_first / 1024,
        opened / 1024,
        closed / 1024,
        first.three_d,
        later.three_d,
    );
}
