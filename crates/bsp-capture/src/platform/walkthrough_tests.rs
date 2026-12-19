//! The minimised-start walkthrough on a real window: this test binary shows a window of its own in
//! a child process, the "game", remembered as a found game (`DetectedGame::judged`), and drives a
//! watcher limited to that process with the platform's reads, the counters behind a spy that counts
//! the reads.
//!
//! - **Started minimised.** The window opens with `SW_SHOWMINNOACTIVE` and has no Direct3D
//!   device until it is restored (`SW_SHOWNOACTIVATE`, which restores without taking the focus):
//!   while it is minimised the watcher reports nothing and reads no counter; after the restore
//!   its start check passes and it is `GameSeen`.
//! - **Behind another window.** The window draws from the start and is never in front: the start
//!   check runs on a shown window, so it is found without the focus.
//! - **A second window.** The first window draws nothing, so the start check finds no instance;
//!   a second window of the same process that draws is a new top-level window (E2), which arms
//!   the check again, and the process is found.
//!
//! The focus and the input are not scripted: a remembered game's start check needs neither. No
//! window takes the focus, and none is placed outside the test.

use std::ffi::c_void;
use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

use bsp_model::game::{DetectedGame, Discovery, GameCatalog, GameId};
use bsp_model::time::{Clock, QpcClock, Timestamp, WallTime};
use bsp_testkit::Watchdog;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassExW, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{Interface, w};

use super::desktop::Desktop;
use super::gpu::PerfCounters;
use super::probe::WgcProbe;
use super::signals::PlatformDesk;
use crate::evidence::{CadenceProbe, Desk, EngineTimes, GpuCounters, Probed, Signals, Unavailable};
use crate::watcher::{GameWatcher, SCAN_INTERVAL, WatchEvent};

/// Set to the walkthrough's case for the child process that shows the window.
const CHILD: &str = "BSP_CAPTURE_WALKTHROUGH";
/// The remembered game the child's executable is.
const GAME: &str = "walkthrough-game";

/// The platform's counters, each read counted.
struct Spy {
    counters: PerfCounters,
    reads: Arc<AtomicU32>,
}

impl GpuCounters for Spy {
    fn read(&mut self, pid: u32) -> Result<Option<EngineTimes>, Unavailable> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.counters.read(pid)
    }

    fn close(&mut self, pid: u32) {
        self.counters.close(pid);
    }
}

/// A window of the child: a class of its own, `DefWindowProcW`.
fn window(shown: bool) -> isize {
    // SAFETY: a plain call; `None` names the running executable.
    let instance = unsafe { GetModuleHandleW(None) }.unwrap();
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap(),
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        lpszClassName: w!("BackspinWalkthroughWindow"),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: `class` is fully initialised and its strings are static; a second registration
    // fails harmlessly.
    let _registered = unsafe { RegisterClassExW(&raw const class) };
    // SAFETY: the class is registered; the strings are static; no parent, menu or data.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("BackspinWalkthroughWindow"),
            w!("Backspin walkthrough"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            480,
            270,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .unwrap();
    let show = if shown { SW_SHOWNOACTIVATE } else { SW_SHOWMINNOACTIVE };
    // SAFETY: a window of this thread; neither command takes the focus.
    let _was_visible = unsafe { ShowWindow(hwnd, show) };
    hwnd.0 as isize
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: forwards the message of our window unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// A window that draws: a hardware device, a flip swap chain, one clear per frame.
struct Drawing {
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    frame: u32,
    _device: ID3D11Device,
}

impl Drawing {
    fn on(hwnd: isize) -> Self {
        let mut device = None;
        // SAFETY: the out pointer is a valid local.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                None,
            )
        }
        .unwrap();
        let device: ID3D11Device = device.unwrap();
        // SAFETY: a plain call on a live device.
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        let dxgi: IDXGIDevice = device.cast().unwrap();
        // SAFETY: a plain call on a live device.
        let adapter = unsafe { dxgi.GetAdapter() }.unwrap();
        // SAFETY: every adapter's parent is its factory.
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }.unwrap();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        let window = HWND(hwnd as *mut c_void);
        // SAFETY: the window belongs to this thread; `desc` is a valid flip-model description.
        let chain =
            unsafe { factory.CreateSwapChainForHwnd(&device, window, &raw const desc, None, None) }
                .unwrap();
        // SAFETY: buffer 0 of a D3D11 flip swap chain is the current back buffer.
        let buffer: ID3D11Texture2D = unsafe { chain.GetBuffer(0) }.unwrap();
        let mut target = None;
        // SAFETY: a render target view of a live back buffer into a valid local.
        unsafe { device.CreateRenderTargetView(&buffer, None, Some(&raw mut target)) }.unwrap();
        Self { context, chain, target: target.unwrap(), frame: 0, _device: device }
    }

    /// One frame: a clear of a changing colour, presented on the next vertical blank.
    fn frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        let shade = f32::from(u8::try_from(self.frame % 256).unwrap()) / 255.0;
        // SAFETY: a plain call on the live view of the current back buffer.
        unsafe {
            self.context.ClearRenderTargetView(&self.target, &[shade, 0.2, 1.0 - shade, 1.0]);
        }
        // SAFETY: a plain call on a live swap chain of this thread's window.
        let _shown = unsafe { self.chain.Present(1, DXGI_PRESENT(0)) };
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid local the call fills.
    while unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        // SAFETY: `msg` came from PeekMessageW above.
        let _result = unsafe { DispatchMessageW(&raw const msg) };
    }
}

/// The child half: the window of the case in `CHILD`, until stdin closes; `restore` restores and
/// starts drawing, `second` opens a second window that draws.
#[test]
#[ignore = "platform: GPU, display (the window process of the walkthrough)"]
#[expect(clippy::disallowed_methods, reason = "the child's window loop paces itself")]
fn walkthrough_window_process() {
    let Some(case) = std::env::var_os(CHILD) else { return };
    let _watchdog = Watchdog::new("walkthrough window process", Duration::from_secs(180));
    let (lines, commands) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            lines.send(line.unwrap()).unwrap();
        }
    });
    let first = window(case != "minimised");
    let mut drawing = Vec::new();
    if case == "behind" {
        drawing.push(Drawing::on(first));
    }
    loop {
        pump();
        match commands.try_recv().as_deref() {
            Ok("restore") => {
                // SAFETY: a window of this thread; restores it without taking the focus.
                let _was_visible =
                    unsafe { ShowWindow(HWND(first as *mut c_void), SW_SHOWNOACTIVATE) };
                drawing.push(Drawing::on(first));
            }
            Ok("second") => drawing.push(Drawing::on(window(true))),
            Err(TryRecvError::Disconnected) => return,
            Ok(_) | Err(TryRecvError::Empty) => {}
        }
        if drawing.is_empty() {
            std::thread::sleep(Duration::from_millis(16));
        }
        drawing.iter_mut().for_each(Drawing::frame);
    }
}

/// The child running `case`, and the shown-or-minimised state of its first window once the
/// desktop lists it.
#[expect(clippy::disallowed_methods, reason = "the test waits for its child's window")]
#[expect(
    clippy::zombie_processes,
    reason = "a panic fails the test; the child ends when its stdin closes"
)]
fn start(case: &str) -> (Child, bool) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["platform::walkthrough_tests::walkthrough_window_process", "--exact", "--ignored"])
        .env(CHILD, case)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut desktop = Desktop::new();
    for _ in 0..100 {
        if let Some(w) = desktop.scan().windows.iter().find(|w| w.pid == child.id()) {
            return (child, w.minimized);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the walkthrough window did not appear");
}

fn send(child: &mut Child, line: &str) {
    writeln!(child.stdin.as_mut().unwrap(), "{line}").unwrap();
}

/// The watcher limited to `pid`, its executable remembered as a judged found game, and the
/// counter spy's read count.
fn watcher(pid: u32) -> (GameWatcher, Arc<AtomicU32>) {
    let exe = std::env::current_exe().unwrap();
    let exe = exe.file_name().unwrap().to_string_lossy().into_owned();
    let game = DetectedGame {
        id: GameId::new(GAME),
        name: "Walkthrough".to_owned(),
        found: Discovery::Evidence,
        executables: vec![exe],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(1),
        record: true,
        judged: true,
        misses: 0,
    };
    let reads = Arc::new(AtomicU32::new(0));
    let signals = Signals {
        gpu: Box::new(Spy { counters: PerfCounters::default(), reads: Arc::clone(&reads) }),
        probe: Box::new(WgcProbe::default()),
        desk: Box::new(PlatformDesk::new()),
    };
    let catalog = GameCatalog::new(Vec::new()).with_detected(&[game]);
    let watcher = GameWatcher::new(catalog).only_processes(Some(vec![pid])).with_signals(signals);
    (watcher, reads)
}

/// Runs `scans` scans 300 ms apart on a clock that moves a scan interval each; the scan number
/// of the first `GameSeen` of the game, if any.
#[expect(clippy::disallowed_methods, reason = "the test paces its scans")]
fn scan(watcher: &mut GameWatcher, now: &mut Timestamp, scans: u32) -> Option<u32> {
    for n in 1..=scans {
        *now = *now + SCAN_INTERVAL;
        let events = watcher.scan_all(*now);
        let seen = events
            .iter()
            .any(|e| matches!(e, WatchEvent::GameSeen(s) if s.game == GameId::new(GAME)));
        if seen {
            return Some(n);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    None
}

fn end(mut child: Child) {
    drop(child.stdin.take());
    child.wait().unwrap();
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_game_started_minimised_is_read_only_after_its_restore_and_then_found() {
    let _watchdog = Watchdog::new("walkthrough minimised", Duration::from_secs(120));
    let (mut child, minimised) = start("minimised");
    assert!(minimised, "the window starts minimised");
    let (mut watcher, reads) = watcher(child.id());
    let mut now = Timestamp::from_hns(0);
    assert_eq!(scan(&mut watcher, &mut now, 12), None, "nothing is found while minimised");
    assert_eq!(reads.load(Ordering::Relaxed), 0, "no counter read while minimised");
    send(&mut child, "restore");
    let found = scan(&mut watcher, &mut now, 20);
    println!(
        "minimised: found {found:?} scans after the restore, {} counter reads",
        reads.load(Ordering::Relaxed)
    );
    end(child);
    assert!(found.is_some(), "found after the restore");
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_game_behind_another_window_is_found_without_the_focus() {
    let _watchdog = Watchdog::new("walkthrough behind", Duration::from_secs(120));
    let (child, minimised) = start("behind");
    assert!(!minimised, "the window is shown");
    let (mut watcher, reads) = watcher(child.id());
    let mut now = Timestamp::from_hns(0);
    let found = scan(&mut watcher, &mut now, 20);
    println!("behind: found {found:?} scans in, {} counter reads", reads.load(Ordering::Relaxed));
    end(child);
    assert!(found.is_some(), "found behind another window");
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_second_window_that_draws_arms_the_check_again() {
    let _watchdog = Watchdog::new("walkthrough second window", Duration::from_secs(120));
    let (mut child, minimised) = start("second");
    assert!(!minimised, "the first window is shown");
    let (mut watcher, reads) = watcher(child.id());
    let mut now = Timestamp::from_hns(0);
    assert_eq!(scan(&mut watcher, &mut now, 8), None, "a window that draws nothing is no game");
    let before = reads.load(Ordering::Relaxed);
    send(&mut child, "second");
    let found = scan(&mut watcher, &mut now, 20);
    let after = reads.load(Ordering::Relaxed);
    println!(
        "second: {before} reads before the second window, found {found:?} scans after it, {after} reads"
    );
    end(child);
    assert!(found.is_some(), "found once its second window draws");
}

/// This process's working set and private commit, in MB.
fn memory_mb() -> (f64, f64) {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap();
    // SAFETY: a plain call; the pseudo handle of this process needs no closing.
    let this = unsafe { GetCurrentProcess() };
    // SAFETY: `counters` is a valid local of `size` bytes the call fills.
    unsafe { GetProcessMemoryInfo(this, &raw mut counters, size) }.unwrap();
    let mb = |bytes: usize| f64::from(u32::try_from(bytes / 1024).unwrap()) / 1024.0;
    (mb(counters.WorkingSetSize), mb(counters.PagefileUsage))
}

/// This process's working set, in MB.
fn working_set_mb() -> f64 {
    memory_mb().0
}

/// Which of the probe's libraries this process has loaded.
fn probe_modules() -> Vec<&'static str> {
    [
        (w!("d3d11.dll"), "d3d11"),
        (w!("d3d10warp.dll"), "d3d10warp"),
        (w!("dxgi.dll"), "dxgi"),
        (w!("Windows.Graphics.dll"), "Windows.Graphics"),
        (w!("GraphicsCapture.dll"), "GraphicsCapture"),
    ]
    .into_iter()
    // SAFETY: a plain call with a NUL-terminated literal; it takes no reference.
    .filter(|(name, _)| unsafe { GetModuleHandleW(*name) }.is_ok())
    .map(|(_, label)| label)
    .collect()
}

/// Runs one probe on `hwnd` to its end, then waits until its thread is long gone: the memory
/// right after it and three seconds later.
#[expect(clippy::disallowed_methods, reason = "the test waits for its probe")]
fn probe_once(hwnd: isize) -> (Probed, (f64, f64), (f64, f64)) {
    let mut probe = WgcProbe::default();
    assert!(probe.start(hwnd));
    let probed = loop {
        match probe.collect() {
            Probed::Running => std::thread::sleep(Duration::from_millis(50)),
            other => break other,
        }
    };
    let right = memory_mb();
    std::thread::sleep(Duration::from_secs(3));
    (probed, right, memory_mb())
}

/// The 50th and 99th percentile of `times`, in microseconds.
fn percentiles(times: &mut [i64]) -> (f64, f64) {
    times.sort_unstable();
    let at =
        |p: usize| f64::from(i32::try_from(times[(times.len() - 1) * p / 100]).unwrap()) / 10.0;
    (at(50), at(99))
}

/// The watcher's cost on this PC (rule `pipeline`, PL-07): the scan time over
/// 1000 scans with no candidate in scope, and with what an attempt adds to each scan (one counter
/// read of a drawing process and one input poll); this process's working set before the first
/// evaluation, after the first evaluation (a start check that passed) and after one probe.
#[test]
#[ignore = "platform: GPU, display (a window process of the test's own); prints the numbers"]
fn the_watcher_costs_what_docs_perf_names() {
    let _watchdog = Watchdog::new("watcher cost", Duration::from_secs(180));
    let (child, _) = start("behind");
    let (mut idle, _) = watcher(u32::MAX);
    let mut now = Timestamp::from_hns(0);
    let mut times = Vec::with_capacity(1000);
    for _ in 0..1000 {
        now = now + SCAN_INTERVAL;
        let started = QpcClock.now();
        assert_eq!(idle.scan_all(now), []);
        times.push(QpcClock.now().since(started).as_hns());
    }
    let (p50, p99) = percentiles(&mut times);
    let before = working_set_mb();
    let (mut judging, reads) = watcher(child.id());
    let found = scan(&mut judging, &mut now, 20);
    let after = working_set_mb();
    let mut counters = PerfCounters::default();
    let mut desk = PlatformDesk::new();
    let started = QpcClock.now();
    let _first = desk.input();
    let first_input = QpcClock.now().since(started).as_hns();
    times.clear();
    for _ in 0..1000 {
        now = now + SCAN_INTERVAL;
        let started = QpcClock.now();
        let _events = idle.scan_all(now);
        let _read = counters.read(child.id());
        let _input = desk.input();
        times.push(QpcClock.now().since(started).as_hns());
    }
    let (busy50, busy99) = percentiles(&mut times);
    let hwnd = Desktop::new().scan().windows.iter().find(|w| w.pid == child.id()).unwrap().hwnd;
    let ahead = memory_mb();
    let (buckets, right, later) = probe_once(hwnd);
    let (_, second, second_later) = probe_once(hwnd);
    println!(
        "scan, no candidate: p50 {p50:.1} us, p99 {p99:.1} us; with an attempt's reads: p50 \
         {busy50:.1} us, p99 {busy99:.1} us; first input poll {:.1} us; working set before the \
         first evaluation {before:.1} MB, after it {after:.1} MB ({} reads, found {found:?})",
        f64::from(i32::try_from(first_input).unwrap()) / 10.0,
        reads.load(Ordering::Relaxed)
    );
    println!(
        "memory (working set, private) MB: before the probe {ahead:.1?}, right after one probe \
         {right:.1?}, 3 s after its thread ended {later:.1?}, right after a second {second:.1?}, \
         3 s later {second_later:.1?}; loaded {:?} ({buckets:?})",
        probe_modules()
    );
    end(child);
    assert!(found.is_some());
}
