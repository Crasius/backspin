//! The evidence across scans on fakes (module `watch`): a process whose windows are gone leaves
//! nothing open, and the windows of one process are grouped whatever their order in the scan.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::game::GameCatalog;
use bsp_model::time::Timestamp;

use super::{Evidence, View, group_by_process};
use crate::evidence::{
    CadenceProbe, Desk, EngineTimes, Front, GpuCounters, Probed, Signals, Unavailable,
};
use crate::watcher::{ProcessImage, SCAN_INTERVAL, Scan, WindowInfo};

/// The counter queries open now, by pid.
#[derive(Debug, Default)]
struct World {
    open: Vec<u32>,
    three_d: u64,
}

type Shared = Arc<Mutex<World>>;

fn with<T>(world: &Shared, f: impl FnOnce(&mut World) -> T) -> T {
    f(&mut world.lock().unwrap_or_else(PoisonError::into_inner))
}

struct FakeGpu(Shared);
impl GpuCounters for FakeGpu {
    fn read(&mut self, pid: u32) -> Result<Option<EngineTimes>, Unavailable> {
        with(&self.0, |w| {
            if !w.open.contains(&pid) {
                w.open.push(pid);
            }
            w.three_d += 100_000;
            Ok(Some(EngineTimes { three_d: w.three_d, decode: 0 }))
        })
    }
    fn close(&mut self, pid: u32) {
        with(&self.0, |w| w.open.retain(|&open| open != pid));
    }
}

/// A probe that keeps running until it is cancelled.
struct FakeProbe;
impl CadenceProbe for FakeProbe {
    fn start(&mut self, _hwnd: isize) -> bool {
        true
    }
    fn collect(&mut self) -> Probed {
        Probed::Running
    }
    fn cancel(&mut self) {}
}

struct FakeDesk;
impl Desk for FakeDesk {
    fn input(&mut self) -> bool {
        true
    }
    fn known_to_windows(&mut self, _path: &str) -> bool {
        false
    }
    fn exclusive(&mut self, _hwnd: isize) -> bool {
        false
    }
    fn own(&self, _path: &str) -> bool {
        false
    }
    fn front(&mut self, _hwnd: isize) -> Front {
        Front::default()
    }
    fn title(&mut self, _hwnd: isize) -> String {
        "A Game".to_owned()
    }
}

const PID: u32 = 7;
const HWND: isize = 0x100;

fn window(pid: u32, hwnd: isize) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid,
        monitor: 1,
        area: 1920 * 1080,
        foreground: hwnd == HWND,
        minimized: false,
        full_screen: hwnd == HWND,
    }
}

/// One scan of `windows` with the foreground one holding full screen.
fn observe(evidence: &mut Evidence, scan: i64, windows: &[WindowInfo]) {
    let catalog = GameCatalog::new(Vec::new());
    let images: HashMap<u32, ProcessImage> = windows
        .iter()
        .map(|w| (w.pid, ProcessImage::Queried(format!(r"D:\Tools\p{}.exe", w.pid))))
        .collect();
    let held = windows.iter().find(|w| w.foreground).map(|w| w.hwnd);
    let scan_view = Scan { windows, images: &images, title: "", held, proven: &[] };
    let view = View {
        now: Timestamp::from_hns(SCAN_INTERVAL.as_hns() * scan),
        catalog: &catalog,
        scan: &scan_view,
        overlays: &[],
        running: &[],
    };
    evidence.observe(&view);
}

/// A process whose last window goes mid-attempt closes its counter query.
#[test]
fn a_process_gone_mid_attempt_closes_its_query() {
    let world = Shared::default();
    let signals = Signals {
        gpu: Box::new(FakeGpu(Arc::clone(&world))),
        probe: Box::new(FakeProbe),
        desk: Box::new(FakeDesk),
    };
    let mut evidence = Evidence::new(signals, None);
    let mut scan = 0;
    while scan < 3 && with(&world, |w| w.open.is_empty()) {
        scan += 1;
        observe(&mut evidence, scan, &[window(PID, HWND)]);
    }
    assert_eq!(with(&world, |w| w.open.clone()), [PID], "the attempt reads the counters");
    observe(&mut evidence, scan + 1, &[]);
    assert_eq!(with(&world, |w| w.open.clone()), Vec::<u32>::new(), "closed with the process");
}

/// The windows of one process are grouped in scan order, the processes in the order of their
/// first window.
#[test]
fn windows_are_grouped_by_process_in_one_pass() {
    let windows = [window(1, 0x10), window(2, 0x20), window(1, 0x11), window(3, 0x30)];
    let mut order = Vec::new();
    group_by_process(&windows, &mut order);
    assert_eq!(order, [0, 2, 1, 3]);
}
