//! The pattern window and its render thread; the design is in the `pattern` module doc.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use bsp_model::time::{Clock, HNS_PER_SEC, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::FrameRate;
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, ERROR_CLASS_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    WAIT_FAILED, WPARAM,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_FRAME_STATISTICS, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
    MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT,
    RegisterClassExW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
    ShowWindow, TranslateMessage, WM_NULL, WM_QUIT, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::{Error, Interface, Owned, PCWSTR, Result, w};

use super::gpu::{display_device, primary_hmonitor};
use crate::pattern::code::{block_side, paint_pattern};

/// One presented frame of the pattern window (`pattern` module doc, Presents).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Present {
    /// The counter the frame shows.
    pub counter: u32,
    /// When the frame was due: `start + counter * period`.
    pub due: Timestamp,
    /// When its `Present` call returned.
    pub presented: Timestamp,
    /// The swap chain's present count after the call.
    pub number: u32,
    /// The swap chain's frame statistics right after the call, `None` when DXGI had none.
    pub on_screen: Option<OnScreen>,
}

/// What the swap chain reported as on screen at its latest vertical blank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnScreen {
    /// The present count of the frame shown.
    pub present: u32,
    /// The number of the vertical blank at which that frame went on screen.
    pub shown_at: u32,
    /// The latest vertical blank's number.
    pub refresh: u32,
    /// The vertical blank's QPC counter value (raw ticks).
    pub qpc: i64,
}

/// What the window shows from its next frame on (`pattern` module doc, Phases).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The frame counter; the phase a window opens in.
    Counter,
    /// All-black frames at the same rate: a capture of one colour.
    Black,
    /// Nothing presented: the window keeps its last frame and has nothing new to compose.
    Frozen,
}

impl Phase {
    fn code(self) -> u8 {
        match self {
            Self::Counter => 0,
            Self::Black => 1,
            Self::Frozen => 2,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Black,
            2 => Self::Frozen,
            _ => Self::Counter,
        }
    }
}

/// The present log the render thread fills; reserved up front for this many seconds.
const LOG_SECONDS: usize = 150;

/// A size change the render thread carries out, with the channel for its result.
struct Resize {
    width: u32,
    height: u32,
    /// Frames due at the new size before the result goes out.
    frames: u64,
    done: SyncSender<Result<()>>,
}

/// A window that renders the frame counter at a fixed rate on its own thread until it is closed.
pub struct PatternWindow {
    hwnd: isize,
    rendered: Arc<AtomicU64>,
    presents: Arc<Mutex<Vec<Present>>>,
    phase: Arc<AtomicU8>,
    resizes: Sender<Resize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<()>>>,
}

impl PatternWindow {
    /// Opens a `size = (width, height)` window rendering `fps` frames per second; returns once
    /// the window is shown. The width must hold the code (`width / 32 >= MIN_BLOCK`).
    pub fn open(size: (u32, u32), fps: FrameRate) -> Result<Self> {
        let (width, height) = size;
        if block_side(width, height).is_none() || fps.num == 0 || fps.den == 0 {
            return Err(Error::new(E_INVALIDARG, "pattern window too small or zero rate"));
        }
        let (ready, shown) = mpsc::sync_channel(1);
        let (resizes, requested) = mpsc::channel();
        let rendered = Arc::new(AtomicU64::new(0));
        let per_second = usize::try_from(fps.num.div_ceil(fps.den)).unwrap_or(0);
        let presents = Arc::new(Mutex::new(Vec::with_capacity(per_second * LOG_SECONDS)));
        let stop = Arc::new(AtomicBool::new(false));
        let phase = Arc::new(AtomicU8::new(Phase::Counter.code()));
        let thread = std::thread::Builder::new()
            .name("pattern-window".to_owned())
            .spawn({
                let shared = Shared {
                    rendered: Arc::clone(&rendered),
                    presents: Arc::clone(&presents),
                    phase: Arc::clone(&phase),
                    resizes: requested,
                    stop: Arc::clone(&stop),
                };
                move || run(width, height, fps, &ready, &shared)
            })
            .map_err(|_| Error::new(E_FAIL, "could not spawn the pattern window thread"))?;
        let Ok(Ok(hwnd)) = shown.recv() else {
            // The thread failed its setup and ends with the error it sent, or panicked.
            return Err(match thread.join() {
                Ok(Err(error)) => error,
                Ok(Ok(())) | Err(_) => Error::new(E_FAIL, "the pattern window thread failed"),
            });
        };
        Ok(Self { hwnd, rendered, presents, phase, resizes, stop, thread: Some(thread) })
    }

    /// Switches what the window shows from its next frame on.
    pub fn show(&self, phase: Phase) {
        self.phase.store(phase.code(), Ordering::Relaxed);
    }

    /// Resizes the window and its swap chain to `size = (width, height)`, keeping its top-left
    /// corner (`pattern` module doc, Resize); returns once both have the new size, so the next
    /// frame is painted at it. The width must hold the code, as for [`Self::open`].
    pub fn resize(&self, size: (u32, u32)) -> Result<()> {
        self.resize_for(size, 0)
    }

    /// [`Self::resize`] that returns once `frames` more frames were due at the new size. One call
    /// after the other is a window dragged by its edge: a new size every `frames` frames.
    pub fn resize_for(&self, size: (u32, u32), frames: u64) -> Result<()> {
        let (width, height) = size;
        if block_side(width, height).is_none() {
            return Err(Error::new(E_INVALIDARG, "pattern window too small"));
        }
        let ended = || Error::new(E_FAIL, "the pattern window thread has ended");
        let (done, result) = mpsc::sync_channel(1);
        self.resizes.send(Resize { width, height, frames, done }).map_err(|_| ended())?;
        result.recv().map_err(|_| ended())?
    }

    /// Every frame presented so far, in counter order.
    pub fn presents(&self) -> Vec<Present> {
        self.presents.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The window handle, for `CaptureTarget::Window`.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// The frames due so far, the last one presented; frame `n` shows counter `n` (a frozen
    /// phase skips counters, [`Phase::Frozen`]).
    pub fn frames_rendered(&self) -> u64 {
        self.rendered.load(Ordering::Relaxed)
    }

    /// Stops rendering, destroys the window and returns the frames presented.
    pub fn close(mut self) -> Result<u64> {
        self.shut_down()
    }

    fn shut_down(&mut self) -> Result<u64> {
        let Some(thread) = self.thread.take() else { return Ok(self.frames_rendered()) };
        self.stop.store(true, Ordering::Relaxed);
        // SAFETY: posting to a window of ours; it only wakes the thread's wait. A window already
        // gone makes the post fail, and then the thread has ended anyway.
        let _woken =
            unsafe { PostMessageW(Some(window_of(self.hwnd)), WM_NULL, WPARAM(0), LPARAM(0)) };
        let ended = thread.join().map_err(|_| Error::new(E_FAIL, "the pattern thread panicked"))?;
        ended.map(|()| self.frames_rendered())
    }
}

impl Drop for PatternWindow {
    fn drop(&mut self) {
        // A test that does not call `close` has asserted what it needed; the window just goes.
        let _unreported = self.shut_down();
    }
}

/// What the render thread shares with its [`PatternWindow`].
struct Shared {
    rendered: Arc<AtomicU64>,
    presents: Arc<Mutex<Vec<Present>>>,
    phase: Arc<AtomicU8>,
    resizes: Receiver<Resize>,
    stop: Arc<AtomicBool>,
}

/// The window thread: creates the window and its swap chain, reports the handle, then renders
/// and carries out resizes until `stop` is set.
fn run(
    width: u32,
    height: u32,
    fps: FrameRate,
    ready: &SyncSender<Result<isize>>,
    shared: &Shared,
) -> Result<()> {
    let setup = Window::create(width, height).and_then(|window| {
        let presenter = Presenter::new(&window, width, height)?;
        let timer = high_resolution_timer()?;
        Ok((window, presenter, timer))
    });
    let (window, mut presenter, timer) = match setup {
        Ok(parts) => parts,
        Err(error) => {
            // The receiver waits in `open`; if it is gone there is nobody to tell.
            let _receiver_gone = ready.send(Err(error.clone()));
            return Err(error);
        }
    };
    if ready.send(Ok(window.hwnd.0 as isize)).is_err() {
        return Ok(());
    }

    let clock = QpcClock;
    let start = clock.now();
    let mut frame = 0_u64;
    // A resize whose caller still waits for frames at the new size, with the frame that ends it.
    let mut shown: Option<(u64, SyncSender<Result<()>>)> = None;
    while !shared.stop.load(Ordering::Relaxed) && pump_messages() {
        if let Ok(Resize { width, height, frames, done }) = shared.resizes.try_recv() {
            match window.resize(width, height).and_then(|()| presenter.resize(width, height)) {
                Ok(()) => shown = Some((frame + frames, done)),
                // The caller waits in `resize_for`; if it is gone there is nobody to tell.
                Err(error) => drop(done.send(Err(error))),
            }
        }
        if let Some((_, done)) = shown.take_if(|(until, _)| *until <= frame) {
            // As above.
            let _receiver_gone = done.send(Ok(()));
        }
        let due = start + frame_offset(fps, frame);
        let now = clock.now();
        if now < due {
            wait(&timer, due.since(now))?;
            continue;
        }
        let counter = u32::try_from(frame % (1 << 32)).unwrap_or(0);
        let phase = Phase::from_code(shared.phase.load(Ordering::Relaxed));
        if phase == Phase::Frozen {
            frame += 1;
            continue;
        }
        presenter.present(counter, phase == Phase::Black)?;
        let returned = clock.now();
        let (number, on_screen) = presenter.statistics();
        let entry = Present { counter, due, presented: returned, number, on_screen };
        shared.presents.lock().unwrap_or_else(PoisonError::into_inner).push(entry);
        frame += 1;
        shared.rendered.store(frame, Ordering::Relaxed);
    }
    drop(presenter);
    drop(window);
    Ok(())
}

/// The offset of frame `n` from the start: `n * den / num` seconds, exact to 100 ns.
fn frame_offset(fps: FrameRate, n: u64) -> TimeSpan {
    let hns = i128::from(n) * i128::from(fps.den) * i128::from(HNS_PER_SEC) / i128::from(fps.num);
    TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))
}

/// The window itself; destroyed on drop, on its own thread.
struct Window {
    hwnd: HWND,
}

impl Window {
    fn create(width: u32, height: u32) -> Result<Self> {
        // SAFETY: a plain call for this thread; it returns the previous context.
        let _previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        // SAFETY: a plain call; `None` names the running executable.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        let class = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("BackspinPatternWindow"),
            ..WNDCLASSEXW::default()
        };
        // SAFETY: `class` is fully initialised and its strings are static.
        if unsafe { RegisterClassExW(&raw const class) } == 0 {
            let error = Error::from_thread();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error);
            }
        }
        let (x, y) = top_left_of_work_area();
        // SAFETY: the class is registered above; the strings are static; no parent, menu or
        // creation data.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("BackspinPatternWindow"),
                w!("Backspin test pattern"),
                WS_POPUP,
                x,
                y,
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        // SAFETY: a window of this thread; SW_SHOWNOACTIVATE never takes the focus.
        let _was_visible = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        Ok(Self { hwnd })
    }

    /// Gives the window `width x height`, its top-left corner, z-order and focus unchanged.
    fn resize(&self, width: u32, height: u32) -> Result<()> {
        let width = i32::try_from(width).unwrap_or(i32::MAX);
        let height = i32::try_from(height).unwrap_or(i32::MAX);
        let keep = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a window of this thread; the flags keep its position, order and focus.
        unsafe { SetWindowPos(self.hwnd, None, 0, 0, width, height, keep) }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread and is destroyed once, here.
        let _already_gone = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// The swap chain with the CPU picture it uploads.
struct Presenter {
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    /// `None` only during a resize, which needs every reference to the old buffers released.
    back_buffer: Option<ID3D11Texture2D>,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    stride: u32,
    // Keeps the device alive as long as its swap chain.
    _device: ID3D11Device,
}

impl Presenter {
    fn new(window: &Window, width: u32, height: u32) -> Result<Self> {
        let device = display_device()?;
        // SAFETY: a plain call on a live device.
        let context = unsafe { device.GetImmediateContext() }?;
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: a plain call on a live device.
        let adapter = unsafe { dxgi.GetAdapter() }?;
        // SAFETY: a plain call; every adapter's parent is its factory.
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        // SAFETY: the window belongs to this thread; `desc` is a valid flip-model description.
        let swap_chain = unsafe {
            factory.CreateSwapChainForHwnd(&device, window.hwnd, &raw const desc, None, None)
        }?;
        // SAFETY: buffer 0 of a D3D11 flip swap chain is always the current back buffer.
        let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }?;
        let mut presenter = Self {
            context,
            swap_chain,
            back_buffer: Some(back_buffer),
            pixels: Vec::new(),
            width: 0,
            height: 0,
            stride: 0,
            _device: device,
        };
        presenter.size_pixels(width, height);
        Ok(presenter)
    }

    /// Resizes the swap chain's buffers and the picture to `width x height`.
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        // ResizeBuffers fails while a reference to an old buffer lives; this was the only one.
        self.back_buffer = None;
        let flags = DXGI_SWAP_CHAIN_FLAG(0);
        // SAFETY: a plain call on a live swap chain of this thread's window; no buffer of it is
        // referenced or bound. Zero buffers and the unknown format keep the current ones, and
        // the flags are those of its creation.
        unsafe { self.swap_chain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, flags) }?;
        // SAFETY: as in `new`, buffer 0 is the current back buffer.
        self.back_buffer = Some(unsafe { self.swap_chain.GetBuffer(0) }?);
        self.size_pixels(width, height);
        Ok(())
    }

    fn size_pixels(&mut self, width: u32, height: u32) {
        let stride = width * 4;
        let len = usize::try_from(stride).unwrap_or(0) * usize::try_from(height).unwrap_or(0);
        self.pixels.resize(len, 0);
        (self.width, self.height, self.stride) = (width, height, stride);
    }

    /// Presents `counter`, or a black frame when `black`.
    fn present(&mut self, counter: u32, black: bool) -> Result<()> {
        let Some(back_buffer) = &self.back_buffer else {
            return Err(Error::new(E_FAIL, "the swap chain lost its back buffer in a resize"));
        };
        let stride = usize::try_from(self.stride).unwrap_or(0);
        if black {
            self.pixels.fill(0);
        } else {
            paint_pattern(&mut self.pixels, self.width, self.height, stride, counter);
        }
        // SAFETY: `pixels` holds `stride * height` bytes, all that the copy of the whole back
        // buffer with this row pitch reads.
        unsafe {
            self.context.UpdateSubresource(
                back_buffer,
                0,
                None,
                self.pixels.as_ptr().cast::<c_void>(),
                self.stride,
                0,
            );
        };
        // SAFETY: a plain call on a live swap chain of this thread's window.
        unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)) }.ok()
    }

    /// The present count of the last present and what was on screen at the latest vertical blank.
    fn statistics(&self) -> (u32, Option<OnScreen>) {
        // SAFETY: a plain call on a live swap chain.
        let count = unsafe { self.swap_chain.GetLastPresentCount() }.unwrap_or(0);
        let mut stats = DXGI_FRAME_STATISTICS::default();
        // SAFETY: `stats` is a valid local the call fills.
        let read = unsafe { self.swap_chain.GetFrameStatistics(&raw mut stats) };
        let on_screen = read.is_ok().then_some(OnScreen {
            present: stats.PresentCount,
            shown_at: stats.PresentRefreshCount,
            refresh: stats.SyncRefreshCount,
            qpc: stats.SyncQPCTime,
        });
        (count, on_screen)
    }
}

/// Handles the thread's pending messages; false once the thread got `WM_QUIT`.
fn pump_messages() -> bool {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid local the call fills.
    while unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return false;
        }
        // SAFETY: `msg` came from PeekMessageW above.
        let _translated = unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: as above.
        let _result = unsafe { DispatchMessageW(&raw const msg) };
    }
    true
}

fn high_resolution_timer() -> Result<Owned<HANDLE>> {
    // SAFETY: a plain call with constant flags; the handle is owned below.
    let timer = unsafe {
        CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }?;
    // SAFETY: the handle was just created for us and nothing else closes it.
    Ok(unsafe { Owned::new(timer) })
}

/// Waits `delay`, or less when a message arrives.
fn wait(timer: &Owned<HANDLE>, delay: TimeSpan) -> Result<()> {
    // A negative due time is relative, in 100 ns units.
    let due = -delay.as_hns().max(1);
    // SAFETY: `due` is a valid local; no completion routine.
    unsafe { SetWaitableTimer(**timer, &raw const due, 0, None, None, false) }?;
    // SAFETY: the handle slice lives for the call.
    let woke = unsafe { MsgWaitForMultipleObjects(Some(&[**timer]), false, INFINITE, QS_ALLINPUT) };
    if woke == WAIT_FAILED { Err(Error::from_thread()) } else { Ok(()) }
}

fn top_left_of_work_area() -> (i32, i32) {
    let monitor = primary_hmonitor();
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..MONITORINFO::default()
    };
    // SAFETY: `info` is a valid local with its size set.
    if unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        (info.rcWork.left + 48, info.rcWork.top + 48)
    } else {
        (48, 48)
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: forwards the message of our window unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn window_of(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}
