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
//!
//! No clock and no cap on scans: the child answers each command once it happened, the watcher's
//! clock is stepped a scan interval per scan, and a scan that should see the game follows frames
//! the child has presented.

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_model::game::{DetectedGame, Discovery, GameCatalog, GameId};
use bsp_model::time::{Timestamp, WallTime};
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
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG,
    PostThreadMessageW, RegisterClassExW, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindow,
    WM_APP, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{Interface, w};

use super::desktop::Desktop;
use super::gpu::PerfCounters;
use super::probe::WgcProbe;
use super::signals::PlatformDesk;
use crate::evidence::{EngineTimes, GpuCounters, Signals, Unavailable};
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

/// A window of this process, shown or minimised: a class of its own, `DefWindowProcW`.
pub(super) fn window(shown: bool) -> isize {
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
pub(super) struct Drawing {
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    frame: u32,
    _device: ID3D11Device,
}

impl Drawing {
    pub(super) fn on(hwnd: isize) -> Self {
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
    pub(super) fn frame(&mut self) {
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

/// The commands of the parent, posted to the window's thread.
const RESTORE: u32 = WM_APP;
const SECOND: u32 = WM_APP + 1;
const DRAW: u32 = WM_APP + 2;
const END: u32 = WM_APP + 3;
/// The child's line once it did what it was asked, and once its first window stands.
const DONE: &str = "walkthrough: done";
/// Frames each window that draws presents per `draw`.
const FRAMES: u32 = 18;

/// The child half: the window of the case in `CHILD`, until stdin closes. `restore` restores it
/// and lets it draw, `second` opens a second window that draws, `draw` presents [`FRAMES`] frames;
/// each is answered with [`DONE`] once it happened. Between them the thread sleeps in its message
/// queue, which brings the commands too.
#[test]
#[ignore = "platform: GPU, display (the window process of the walkthrough)"]
fn walkthrough_window_process() {
    let Some(case) = std::env::var_os(CHILD) else { return };
    let first = window(case != "minimised");
    let mut drawing = Vec::new();
    if case == "behind" {
        drawing.push(Drawing::on(first));
    }
    // The thread has its message queue since it made the window, so no post is lost.
    // SAFETY: a plain call.
    let thread = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        let post = |command| {
            // SAFETY: a plain value posted to a thread of this process.
            unsafe { PostThreadMessageW(thread, command, WPARAM(0), LPARAM(0)) }.unwrap();
        };
        for line in std::io::stdin().lock().lines() {
            post(match line.unwrap().as_str() {
                "restore" => RESTORE,
                "second" => SECOND,
                "draw" => DRAW,
                other => panic!("an unknown command: {other}"),
            });
        }
        post(END);
    });
    println!("{DONE}");
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid local the call fills; it blocks until a message comes.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            RESTORE => {
                // SAFETY: a window of this thread; restores it without taking the focus.
                let _was_visible =
                    unsafe { ShowWindow(HWND(first as *mut c_void), SW_SHOWNOACTIVATE) };
                drawing.push(Drawing::on(first));
            }
            SECOND => drawing.push(Drawing::on(window(true))),
            DRAW => (0..FRAMES).for_each(|_| drawing.iter_mut().for_each(Drawing::frame)),
            END => return,
            _ => {
                // SAFETY: `msg` came from GetMessageW above.
                let _result = unsafe { DispatchMessageW(&raw const msg) };
                continue;
            }
        }
        println!("{DONE}");
    }
}

/// The child process and its two pipes.
struct Game {
    child: Child,
    answers: BufReader<ChildStdout>,
}

impl Game {
    /// The child running `case`, its first window up.
    fn start(case: &str) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["platform::walkthrough_tests::walkthrough_window_process", "--exact"])
            .args(["--ignored", "--nocapture"])
            .env(CHILD, case)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let answers = BufReader::new(child.stdout.take().unwrap());
        let mut game = Self { child, answers };
        game.done();
        game
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether its first window is minimised, as the desktop lists it.
    fn minimised(&self) -> bool {
        let mut desktop = Desktop::new();
        let listed = desktop.scan().windows.iter().find(|w| w.pid == self.pid());
        listed.expect("the desktop lists the window").minimized
    }

    /// Sends `command` and waits until the child did it.
    fn ask(&mut self, command: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{command}").unwrap();
        self.done();
    }

    /// Reads up to the child's next [`DONE`], over the test harness's own lines.
    fn done(&mut self) {
        let mut line = String::new();
        while !line.trim_end().ends_with(DONE) {
            line.clear();
            assert!(self.answers.read_line(&mut line).unwrap() > 0, "the child ended early");
        }
    }

    fn end(mut self) {
        drop(self.child.stdin.take());
        self.child.wait().unwrap();
    }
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

/// One scan, a scan interval on the clock after the one before; whether it sees the game.
fn scan(watcher: &mut GameWatcher, now: &mut Timestamp) -> bool {
    *now = *now + SCAN_INTERVAL;
    let events = watcher.scan_all(*now);
    events.iter().any(|e| matches!(e, WatchEvent::GameSeen(s) if s.game == GameId::new(GAME)))
}

/// Scans after each batch of frames the game drew until one sees it: the number of scans.
fn scans_until_seen(watcher: &mut GameWatcher, now: &mut Timestamp, game: &mut Game) -> u32 {
    let mut scans = 1;
    loop {
        game.ask("draw");
        if scan(watcher, now) {
            return scans;
        }
        scans += 1;
    }
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_game_started_minimised_is_read_only_after_its_restore_and_then_found() {
    let mut game = Game::start("minimised");
    assert!(game.minimised(), "the window starts minimised");
    let (mut watcher, reads) = watcher(game.pid());
    let mut now = Timestamp::from_hns(0);
    assert!(!(0..12).any(|_| scan(&mut watcher, &mut now)), "nothing is found while minimised");
    assert_eq!(reads.load(Ordering::Relaxed), 0, "no counter read while minimised");
    game.ask("restore");
    let scans = scans_until_seen(&mut watcher, &mut now, &mut game);
    println!(
        "minimised: found {scans} scans after the restore, {} counter reads",
        reads.load(Ordering::Relaxed)
    );
    game.end();
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_game_behind_another_window_is_found_without_the_focus() {
    let mut game = Game::start("behind");
    assert!(!game.minimised(), "the window is shown");
    let (mut watcher, reads) = watcher(game.pid());
    let mut now = Timestamp::from_hns(0);
    let scans = scans_until_seen(&mut watcher, &mut now, &mut game);
    println!("behind: found {scans} scans in, {} counter reads", reads.load(Ordering::Relaxed));
    game.end();
}

#[test]
#[ignore = "platform: GPU, display (a window process of the test's own)"]
fn a_second_window_that_draws_arms_the_check_again() {
    let mut game = Game::start("second");
    assert!(!game.minimised(), "the first window is shown");
    let (mut watcher, reads) = watcher(game.pid());
    let mut now = Timestamp::from_hns(0);
    let found = (0..8).any(|_| scan(&mut watcher, &mut now));
    assert!(!found, "a window that draws nothing is no game");
    let before = reads.load(Ordering::Relaxed);
    game.ask("second");
    let scans = scans_until_seen(&mut watcher, &mut now, &mut game);
    let after = reads.load(Ordering::Relaxed);
    println!(
        "second: {before} reads before the second window, found {scans} scans after it, {after} reads"
    );
    game.end();
}
