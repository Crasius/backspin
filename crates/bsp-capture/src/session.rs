//! Capture sessions through Windows.Graphics.Capture (step 2 of the pipeline in
//! `docs/architecture.md`).
//!
//! - **What it touches** (rule `anticheat`, AC-01). A `GraphicsCaptureItem` for the game's window
//!   or a monitor. The frames are DWM's composition of that item; nothing enters the game.
//! - **Pool.** A free-threaded `Direct3D11CaptureFramePool` on the caller's device, which `bsp-gpu`
//!   creates on the game's adapter (PL-06), with [`CaptureOptions::buffers`] textures in the
//!   start's format (Colour below). The pool is recreated when the content size changes (a resized
//!   window, a new display mode), once every buffer is back: after the first frame of another size
//!   the callback hands on none more and gives each back unseen, and whoever gives back the last
//!   one on its way makes the pool again there and then, on that thread, so the
//!   next picture has a surface of its size. Until then a texture can be larger or smaller than the
//!   content,
//!   so [`CapturedFrame::size`] is the region of the texture that holds the picture: the content
//!   cut to the frame's own surface (`FrameFit`), never to the size the pool was recreated with. A
//!   surface has the pool's size \[docs: "always the size specified when creating (or
//!   recreating)" the pool\] and a recreation discards the frames in the pool \[docs\], yet while
//!   the picture was cut to the pool's size the engine got a 3826x2153 surface with a 3842x2192
//!   picture \[measured\]: a frame composed while the pool
//!   grew still came on a surface of the old size \[inference\]. Such a frame is delivered cut to
//!   its surface and counted ([`CaptureStats::stale`]); an arrival whose frame a recreation
//!   discarded finds none and counts as a failure \[inference\]. A resize so costs the frames
//!   until the consumer gave the last one back, all counted ([`CaptureStats::withheld`]).
//! - **Colour**. Each start and rebuild reads the target's display (`platform::colour`):
//!   on an HDR display the pool is FP16 scRGB with the display's SDR white level and peak
//!   ([`CaptureFormat::Rgba16Float`]), so no highlight is clipped before `bsp-gpu` tone-maps the
//!   frame to SDR; on an SDR display it is BGRA8. Without FP16 Windows converts an HDR desktop to
//!   BGRA8 itself and clips everything above the SDR white. The pool keeps its format, so a
//!   change of the display's mode while the session runs needs a rebuild:
//!   [`CaptureSession::follow_colour`] reads the display again (a DXGI and a display-config
//!   query, off the frame path) and rebuilds when the format or a level differs from the
//!   session's (`colour_moved`): HDR switched on or off (Win+Alt+B), the window moved to another
//!   display, the SDR brightness slider moved. The engine calls it only when
//!   [`ColourWatch`](crate::ColourWatch) says so: Windows' colour event for the display, or the
//!   game's window on another monitor (`crate::display`); no timer reads the display. A
//!   parked session is not read; its resume reads it, so a kept session that comes back on a
//!   changed display is rebuilt then and only then (Park: every start of a WGC session costs
//!   GPU memory, so an unchanged display never rebuilds). [`SessionSetup::format`] and every
//!   [`CapturedFrame::format`] say which it is.
//! - **Sink.** `FnMut(CapturedFrame) + Send`, called on WGC's worker thread for each frame with
//!   the pool's buffer ([`CaptureBuffer`]), its picture size and its `SystemRelativeTime` stamp
//!   (QPC, PL-04). It must return quickly (PL-01). The buffer is the caller's until it drops,
//!   on whatever thread, and the picture in it stays: WGC composes only into a buffer that went
//!   back. While one is held the pool has one fewer; with every buffer held WGC skips
//!   compositions, so the caller asks for as many as it holds at once and one more
//!   ([`CaptureOptions::buffers`]; [`CaptureStats::lent`] says how many it held). The caller
//!   gives a buffer back once the card has read it, and keeps no view of it \[docs: Microsoft's
//!   "Screen capture", no use of a frame's surface after its `Close`\]. Calls never overlap. Once
//!   [`CaptureSession::stop`] returns the sink has been dropped and is never called again.
//! - **Order at an end.** A stop, a rebuild, a park and a new size first hand on no frame more,
//!   then have the ones on their way back, then close the pool or make it again. The session waits
//!   for them a second at most: a consumer that is still running gives them back by itself,
//!   one that ended must have done so.
//! - **Device threads.** A sink that uses the immediate context while another thread uses it too
//!   needs the device's multithread protection (`ID3D11Multithread`); the device's owner sets it.
//! - **Rate.** `MinUpdateInterval` caps WGC's delivery rate where Windows has it (24H2 and later,
//!   \[docs\]). [`CaptureOptions::for_rate`] sets half the output period, not
//!   the full one. A game at the output rate reaches WGC at the display's compositions, so its gaps
//!   come in whole refreshes: at 60 fps on a 165 Hz display 12.1 or 18.2 ms, where the full
//!   16.7 ms interval let only 88 % of the frames through [measured: the engine's end-to-end
//!   check, 639 of 726]; on a 240 Hz display 8.3 to 29.2 ms, 8.3 ms where frames catch up after a
//!   late one, and half the period passed those [measured: the same check]. A faster game then
//!   brings at most two arrivals into a slot, and the pacer counts the older as paced out. With
//!   half the period, 0 to 4 counters of the check's 10 s recording never reached the callback per
//!   traced run, idle and at up to 94 % CPU load [measured: the same check]; each lay alone in a
//!   steady 16.7 ms cadence, a gap the interval passes \[inference\].
//! - **Cursor and border.** Cursor capture follows the options, and [`CaptureSession::set_cursor`]
//!   changes it in the running session: `IsCursorCaptureEnabled` is a property of the session,
//!   set like the border's \[docs\], and the pool, the sink and the frames in flight stay as they
//!   are \[measured: the pattern check
//!   `the_cursor_switches_in_the_running_session_and_its_frames_go_on` got 240 of 240
//!   frames over its switches, without a recreation\]. To hide the yellow
//!   border the session asks for borderless access once per process
//!   (`RequestAccessAsync(Borderless)` of `GraphicsCaptureAccess`, which `start` waits for) and
//!   sets `IsBorderRequired(false)`.
//!   [`SessionSetup`] says what took effect; without access the border shows on screen only, never
//!   in the frames.
//! - **Health inputs** (PL-09). [`CaptureStats`] counts arrivals, frames, failures, pool
//!   recreations and rebuilds, keeps the stamp of the newest frame and whether the item closed
//!   (the window was destroyed). [`CaptureTarget::visibility`] says cheaply whether the window is
//!   minimised or hidden, when no frames are expected. [`exclusive_fullscreen`] says whether a
//!   window runs in exclusive fullscreen, which WGC cannot see. Deciding that capture is stuck or
//!   black is the engine's.
//! - **Park** ([`CaptureSession::park`], [`CaptureSession::resume`]). A parked session keeps its
//!   WGC session, its pool and its item and drops its sink; its callback takes each frame and hands
//!   it back to the pool unseen, with no copy and no GPU work of its own. A resume takes and closes
//!   what the pool still holds, then hands the new sink the next composition. Why not stop and
//!   start: every WGC session that starts and stops grows the process's dedicated GPU memory, by
//!   about 29 MB on a monitor and 1 MB on a 640x360 window, and closing the pool, flushing the
//!   device or a new device does not give it back \[measured on an RTX 5090; the same symptom
//!   upstream: robmikh/Win32CaptureSample issue 77\]. `tests/session_restarts.rs` holds the kept
//!   session's memory to a bound. Why not leave the pool full, so WGC composes nothing into it:
//!   with a full pool parked beside a running session, the running one's frames stalled for 50 to
//!   70 ms about once a minute (a counter shown three times, the next three missing) in 6 of 8 runs
//!   of `bsp-engine`'s two-game check, and the process's dedicated GPU memory grew by about 25 MB
//!   before it levelled; with the frames taken and dropped neither happened in 5 runs. Why not slow
//!   a parked session down with a long delivery interval: on a monitor one run got no frame for 5 s
//!   and the next grew GPU memory by 2.9 MB per park \[measured: the kept-session check with the
//!   interval set to 1 s at the park and back at the resume\]. Why not make the pool again with the
//!   two buffers a parked session needs: each time a pool is made again one of its buffers stays
//!   behind, as with a session. A park and a resume cost 67 MB for good on a monitor and 2 MB on a
//!   640x360 window \[measured on an RTX 5090\], more after three of them than five buffers less
//!   save. What a parked session costs is what
//!   a running one costs without its sink: WGC's copy of each composition into the pool, which the
//!   compositor does, and one callback per composition; its pool stays in GPU memory. A caller that
//!   switches its capture off and on parks and resumes; it stops a session only when it is done
//!   with the target or the device.
//! - **Rebuild** (PL-09, "restarts the failing stage"). [`CaptureSession::rebuild`] closes the
//!   WGC session and its pool and starts new ones for the same target on the same device with
//!   the same options; the sink and the counters carry over, so the consumer sees a gap in the
//!   frames, never a second sink. It blocks like `start`. When the new start fails (the window is
//!   gone), nothing is delivered until a later rebuild succeeds, and `stop` still drops the sink.
//! - **Exclusive fullscreen** (rule `anticheat`, AC-02, AC-03). The signal reads the shell's
//!   notification state for the user (`SHQueryUserNotificationState`, whose
//!   `QUNS_RUNNING_D3D_FULL_SCREEN` means "a full-screen (exclusive mode) Direct3D application is
//!   running" \[docs\]) and the foreground window: no process handle, no hook, no message to the
//!   game. The state does not name the application, so the foreground window ties it to the
//!   game's window, and the engine asks only while the capture fails (exclusive
//!   fullscreen is not captured).
//! - **Blocking.** `start` blocks for the setup and, once per process, the access request. Call it
//!   from a control thread: never from a pipeline thread, never from an STA (UI) thread, where the
//!   wait on an asynchronous Windows Runtime call can deadlock.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{CaptureFormat, FrameRate, FrameSize};
use windows::Graphics::Capture::Direct3D11CaptureFrame;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use crate::platform::{colour, desktop, wgc};

/// The most buffers a pool gets, our own bound on [`CaptureOptions::buffers`].
pub const MOST_BUFFERS: usize = 8;
/// How long an end waits for the frames on their way (module doc, Order at an end), our own number:
/// a consumer that runs holds one for a few frame periods.
const BACK_WITHIN: Duration = Duration::from_secs(1);

/// What to capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureTarget {
    /// A top-level window (`HWND` as an integer).
    Window(isize),
    /// A monitor (`HMONITOR` as an integer), the fallback for a window WGC cannot capture.
    Monitor(isize),
}

/// Whether a target shows content now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetVisibility {
    Visible,
    /// Minimised: WGC delivers no frames until it is restored.
    Minimized,
    /// Not shown or cloaked (another virtual desktop).
    Hidden,
    /// The window no longer exists.
    Gone,
}

impl CaptureTarget {
    /// The target's state now: a few user32 and DWM queries, cheap enough for every health tick.
    /// A monitor is always visible.
    pub fn visibility(self) -> TargetVisibility {
        match self {
            Self::Window(hwnd) => desktop::visibility(hwnd),
            Self::Monitor(_) => TargetVisibility::Visible,
        }
    }
}

/// Whether the top-level `window` (`HWND` as an integer) is the foreground window while the shell
/// reports a full-screen exclusive-mode Direct3D application (module doc, Exclusive fullscreen).
/// A shell query and a user32 query.
pub fn exclusive_fullscreen(window: isize) -> bool {
    desktop::exclusive_fullscreen(window)
}

/// How a session captures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureOptions {
    /// Frame pool buffers, one more than the sink's side holds at once (module doc, Sink); values
    /// outside 1 to 8 are clamped.
    pub buffers: u32,
    /// Capture the mouse cursor.
    pub cursor: bool,
    /// Ask for borderless capture and turn the yellow border off.
    pub hide_border: bool,
    /// The least time between two deliveries (module doc, Rate); zero keeps Windows' default.
    pub min_update_interval: TimeSpan,
}

impl CaptureOptions {
    /// The defaults for a pipeline at `rate`: 3 buffers, no cursor, no border and half the
    /// frame period as the delivery interval (module doc, Rate).
    pub fn for_rate(rate: FrameRate) -> Self {
        Self {
            buffers: 3,
            cursor: false,
            hide_border: true,
            min_update_interval: TimeSpan::from_hns(rate.frame_duration().as_hns() / 2),
        }
    }
}

/// A buffer of the frame pool with the picture in it; it goes back to the pool when this drops
/// (module doc, Sink).
#[derive(Debug)]
pub struct CaptureBuffer {
    texture: ID3D11Texture2D,
    /// `None` for a texture that is no pool's ([`CaptureBuffer::of`]).
    _lent: Option<LentFrame>,
}

/// A frame of the pool; its buffer goes back when this drops.
#[derive(Debug)]
pub(crate) struct LentFrame {
    pub(crate) frame: Direct3D11CaptureFrame,
    counters: Arc<CaptureCounters>,
}

impl LentFrame {
    pub(crate) fn new(frame: Direct3D11CaptureFrame, counters: Arc<CaptureCounters>) -> Self {
        counters.lend();
        Self { frame, counters }
    }
}

impl Drop for LentFrame {
    fn drop(&mut self) {
        if self.frame.Close().is_err() {
            self.counters.failure();
        }
        self.counters.give_back();
    }
}

impl CaptureBuffer {
    pub(crate) fn lent(texture: ID3D11Texture2D, frame: LentFrame) -> Self {
        Self { texture, _lent: Some(frame) }
    }

    /// A texture that is no pool's, for the tests of what comes after the capture.
    pub fn of(texture: ID3D11Texture2D) -> Self {
        Self { texture, _lent: None }
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }
}

/// One captured frame, handed to the sink with the buffer it lies in.
#[derive(Debug)]
pub struct CapturedFrame {
    /// The frame pool's buffer: the pool has one less until this drops.
    pub buffer: CaptureBuffer,
    /// The region from the top-left corner of the buffer's texture that holds the picture.
    pub size: FrameSize,
    /// The texture's format, the session's (module doc, Colour).
    pub format: CaptureFormat,
    /// When DWM composed the frame (`SystemRelativeTime`, QPC timeline).
    pub time: Timestamp,
}

/// How one frame fits its surface and the pool (module doc, Pool).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameFit {
    /// [`CapturedFrame::size`]: the content cut to the surface, so a copy of it never reads past
    /// the surface.
    pub(crate) picture: FrameSize,
    /// The surface is not the pool's size: a composition in flight while the pool was recreated.
    pub(crate) stale: bool,
    /// The content is shown and has another size than the pool: recreate it at the content size.
    pub(crate) recreate: bool,
}

impl FrameFit {
    /// The fit of a frame of `content` on a `surface`, with the pool last created or recreated at
    /// `pool`. A zero side means no content (a minimised window), which recreates nothing.
    pub(crate) fn of(content: FrameSize, surface: FrameSize, pool: FrameSize) -> Self {
        let picture =
            FrameSize::new(content.width.min(surface.width), content.height.min(surface.height));
        let shown = content.width > 0 && content.height > 0;
        Self { picture, stale: surface != pool, recreate: shown && content != pool }
    }
}

/// Whether a session whose frames are in `session`'s format must be rebuilt for its display,
/// which reads `display` now (module doc, Colour): HDR or SDR, or any level, differs.
pub(crate) fn colour_moved(session: CaptureFormat, display: CaptureFormat) -> bool {
    session != display
}

/// The answer to the borderless access request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderAccess {
    /// Not asked: the options keep the border.
    NotRequested,
    Allowed,
    /// The user turned it off in Settings (Privacy & security, Graphics capture).
    DeniedByUser,
    DeniedBySystem,
    /// Another answer, or Windows has no such request (before Windows 11).
    Unavailable,
}

/// What the session set up, for the health state and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionSetup {
    /// The item's size when the session started.
    pub size: FrameSize,
    /// The frames' format (module doc, Colour).
    pub format: CaptureFormat,
    pub border_access: BorderAccess,
    /// The yellow border is off: Windows took `IsBorderRequired(false)` and reports it back.
    pub border_off: bool,
    /// Windows took the cursor option.
    pub cursor_applied: bool,
    /// Windows took the delivery interval (24H2 and later).
    pub min_interval_applied: bool,
}

/// The session's counters (PL-09). All counts only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureStats {
    /// `FrameArrived` events.
    pub arrivals: u64,
    /// Frames handed to the sink.
    pub frames: u64,
    /// Arrivals that yielded no frame: no frame in the pool, or a failed WGC or D3D call.
    pub failures: u64,
    /// Pool recreations after a content size change.
    pub recreations: u64,
    /// Frames handed to the sink on a surface of another size than the pool's last creation or
    /// recreation: compositions in flight while the pool was recreated (module doc, Pool).
    pub stale: u64,
    /// Frames handed back unseen while a new content size waited for the ones on their way (module
    /// doc, Pool).
    pub withheld: u64,
    /// The frames handed on while so many buffers were out, their own included: the first number is
    /// for one.
    pub lent: [u64; MOST_BUFFERS],
    /// Frames still out when their pool was closed after the wait for them (module doc,
    /// Order at an end); must stay 0.
    pub overdue: u64,
    /// Sessions started by [`CaptureSession::rebuild`], whether they started or not.
    pub rebuilds: u64,
    /// The stamp of the newest frame handed to the sink.
    pub last_frame: Option<Timestamp>,
    /// The item closed: the window was destroyed or the monitor went away.
    pub closed: bool,
}

/// The counters shared between a session and its callbacks.
#[derive(Debug)]
pub(crate) struct CaptureCounters {
    arrivals: AtomicU64,
    frames: AtomicU64,
    failures: AtomicU64,
    recreations: AtomicU64,
    stale: AtomicU64,
    withheld: AtomicU64,
    overdue: AtomicU64,
    rebuilds: AtomicU64,
    lent: Mutex<Lent>,
    /// Rung when the last buffer comes back.
    all_back: Condvar,
    /// The newest frame's stamp in 100 ns, or [`CaptureCounters::NO_FRAME`].
    last_frame: AtomicI64,
    closed: AtomicBool,
    /// The frames a parked callback handed back and the newest one's stamp, rung per frame
    /// ([`CaptureSession::await_parked_frames`]).
    #[cfg(feature = "test-support")]
    parked: (std::sync::Mutex<(u64, Option<Timestamp>)>, std::sync::Condvar),
}

/// The pool's buffers that are out.
#[derive(Default)]
struct Lent {
    now: usize,
    /// [`CaptureStats::lent`].
    frames: [u64; MOST_BUFFERS],
    /// What the last one to come back does (module doc, Pool).
    then: Option<AllBack>,
}

pub(crate) type AllBack = Box<dyn FnOnce(&CaptureCounters) + Send>;

impl std::fmt::Debug for Lent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { now, frames, then } = self;
        write!(f, "Lent {{ now: {now}, frames: {frames:?}, then: {} }}", then.is_some())
    }
}

impl Default for CaptureCounters {
    fn default() -> Self {
        Self {
            arrivals: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            recreations: AtomicU64::new(0),
            stale: AtomicU64::new(0),
            withheld: AtomicU64::new(0),
            overdue: AtomicU64::new(0),
            rebuilds: AtomicU64::new(0),
            lent: Mutex::default(),
            all_back: Condvar::new(),
            last_frame: AtomicI64::new(Self::NO_FRAME),
            closed: AtomicBool::new(false),
            #[cfg(feature = "test-support")]
            parked: Default::default(),
        }
    }
}

impl CaptureCounters {
    const NO_FRAME: i64 = i64::MIN;

    pub(crate) fn arrival(&self) {
        self.arrivals.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn frame(&self, time: Timestamp) {
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.last_frame.store(time.as_hns(), Ordering::Relaxed);
    }

    pub(crate) fn failure(&self) {
        self.failures.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn recreation(&self) {
        self.recreations.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn stale(&self) {
        self.stale.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn withheld(&self) {
        self.withheld.fetch_add(1, Ordering::Relaxed);
    }

    fn lent(&self) -> MutexGuard<'_, Lent> {
        self.lent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lend(&self) {
        let mut lent = self.lent();
        let others = lent.now;
        lent.now += 1;
        if let Some(frames) = lent.frames.get_mut(others) {
            *frames += 1;
        }
    }

    fn give_back(&self) {
        let mut lent = self.lent();
        lent.now -= 1;
        if lent.now > 0 {
            return;
        }
        let then = lent.then.take();
        self.all_back.notify_all();
        drop(lent);
        if let Some(then) = then {
            then(self);
        }
    }

    /// Runs `then` once no buffer is out: here if that is so already, else on the thread that gives
    /// the last one back.
    pub(crate) fn when_all_back(&self, then: AllBack) {
        let mut lent = self.lent();
        if lent.now > 0 {
            lent.then = Some(then);
            return;
        }
        drop(lent);
        then(self);
    }

    /// Waits until no buffer is out (module doc, Order at an end); what waited for that too is
    /// dropped.
    pub(crate) fn await_all_back(&self) {
        let waited =
            self.all_back.wait_timeout_while(self.lent(), BACK_WITHIN, |lent| lent.now > 0);
        let (mut lent, _) = waited.unwrap_or_else(PoisonError::into_inner);
        self.overdue.fetch_add(lent.now as u64, Ordering::Relaxed);
        lent.then = None;
    }

    /// The parked callback handed the frame composed at `time` back to the pool.
    #[cfg(feature = "test-support")]
    pub(crate) fn handed_back(&self, time: Timestamp) {
        let (parked, rung) = &self.parked;
        let mut parked = parked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *parked = (parked.0 + 1, Some(time));
        rung.notify_all();
    }

    pub(crate) fn item_closed(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    fn snapshot(&self) -> CaptureStats {
        let last = self.last_frame.load(Ordering::Relaxed);
        CaptureStats {
            arrivals: self.arrivals.load(Ordering::Relaxed),
            frames: self.frames.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            recreations: self.recreations.load(Ordering::Relaxed),
            stale: self.stale.load(Ordering::Relaxed),
            withheld: self.withheld.load(Ordering::Relaxed),
            overdue: self.overdue.load(Ordering::Relaxed),
            lent: self.lent().frames,
            rebuilds: self.rebuilds.load(Ordering::Relaxed),
            last_frame: (last != Self::NO_FRAME).then(|| Timestamp::from_hns(last)),
            closed: self.closed.load(Ordering::Relaxed),
        }
    }
}

/// Why a session could not start or stop cleanly.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("Windows.Graphics.Capture is not supported on this system")]
    Unsupported,
    #[error("{step} failed: {source}")]
    Windows {
        step: &'static str,
        #[source]
        source: windows::core::Error,
    },
    /// A rebuild found no sink to hand on; no failure path loses it, so this names a bug.
    #[error("the frame sink was lost, so the capture cannot be rebuilt")]
    SinkLost,
    /// A parked session has no sink to rebuild with; [`CaptureSession::resume`] hands it one.
    #[error("the capture is parked")]
    Parked,
}

/// A running capture of one target; see the module doc.
pub struct CaptureSession {
    /// `None` after a rebuild did not start; the sink then waits in `spare`.
    capture: Option<wgc::WgcCapture>,
    spare: Option<wgc::Sink>,
    device: ID3D11Device,
    options: CaptureOptions,
    counters: Arc<CaptureCounters>,
    setup: SessionSetup,
    target: CaptureTarget,
    /// The sink was dropped by [`CaptureSession::park`] (module doc, Park).
    parked: bool,
}

impl CaptureSession {
    /// Starts capturing `target` on `device` (created with BGRA support) and hands each frame to
    /// `sink` on WGC's worker thread.
    pub fn start<S>(
        device: &ID3D11Device,
        target: CaptureTarget,
        options: &CaptureOptions,
        sink: S,
    ) -> Result<Self, CaptureError>
    where
        S: FnMut(CapturedFrame) + Send + 'static,
    {
        let counters = Arc::new(CaptureCounters::default());
        let (capture, setup) =
            wgc::start(device, target, options, Box::new(sink), Arc::clone(&counters))
                .map_err(|refused| refused.error)?;
        Ok(Self {
            capture: Some(capture),
            spare: None,
            device: device.clone(),
            options: *options,
            counters,
            setup,
            target,
            parked: false,
        })
    }

    /// Closes the WGC session and starts a new one on the same target and device with the same
    /// options, sink and counters (module doc, Rebuild); returns the new setup. On `Err` nothing
    /// is delivered until a later rebuild succeeds.
    pub fn rebuild(&mut self) -> Result<SessionSetup, CaptureError> {
        if self.parked {
            return Err(CaptureError::Parked);
        }
        self.counters.rebuilds.fetch_add(1, Ordering::Relaxed);
        let (sink, closed) = match self.capture.take() {
            Some(mut capture) => capture.release(),
            None => (self.spare.take(), Ok(())),
        };
        // The old session is gone either way: a failed close leaves nothing the new one uses.
        let _replaced_anyway = closed;
        let sink = sink.ok_or(CaptureError::SinkLost)?;
        let started =
            wgc::start(&self.device, self.target, &self.options, sink, Arc::clone(&self.counters));
        match started {
            Ok((capture, setup)) => {
                self.capture = Some(capture);
                self.setup = setup;
                Ok(setup)
            }
            Err(refused) => {
                self.spare = refused.sink;
                Err(refused.error)
            }
        }
    }

    /// Stops handing frames to the sink and drops it; the WGC session and its pool stay (module
    /// doc, Park). Once it returns the sink is never called again. A parked session stays parked.
    pub fn park(&mut self) {
        if self.parked {
            return;
        }
        self.parked = true;
        let sink = match &self.capture {
            Some(capture) => capture.park(),
            None => self.spare.take(),
        };
        drop(sink);
    }

    /// Hands frames to `sink` from the next composition on (module doc, Park); a frame the pool
    /// holds from the park is dropped unseen. A session whose last rebuild did not start
    /// starts again here, which blocks like `start`; on `Err` the sink waits for a later
    /// rebuild, as after a rebuild that did not start.
    pub fn resume<S>(&mut self, sink: S) -> Result<(), CaptureError>
    where
        S: FnMut(CapturedFrame) + Send + 'static,
    {
        self.parked = false;
        let Some(capture) = &self.capture else {
            self.spare = Some(Box::new(sink));
            return self.rebuild().map(drop);
        };
        let (_dropped, replaced) = capture.resume(Box::new(sink));
        drop(replaced);
        // The display may have changed while it was parked (module doc, Colour).
        self.follow_colour().map(drop)
    }

    /// Reads the target's display and rebuilds the session when its colour mode or levels
    /// changed (module doc, Colour); for the caller's [`ColourWatch`](crate::ColourWatch) news.
    /// Returns the new setup when it rebuilt. A parked session and one whose last rebuild did
    /// not start are left alone: the resume and the next rebuild read the display anyway.
    /// Blocks like `start` when it rebuilds.
    pub fn follow_colour(&mut self) -> Result<Option<SessionSetup>, CaptureError> {
        if self.parked || self.capture.is_none() {
            return Ok(None);
        }
        let display = colour::capture_format(self.target);
        if !colour_moved(self.setup.format, display) {
            return Ok(None);
        }
        self.rebuild().map(Some)
    }

    /// Whether the session is parked (module doc, Park).
    pub fn parked(&self) -> bool {
        self.parked
    }

    /// Blocks until the parked callback has handed `count` more frames back to the pool; the stamp
    /// of the newest one (a test seam: a park has no sink that could tell).
    #[cfg(feature = "test-support")]
    pub fn await_parked_frames(&self, count: u64) -> Option<Timestamp> {
        let (parked, rung) = &self.counters.parked;
        let held = parked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let until = held.0 + count;
        let held = rung
            .wait_while(held, |(frames, _)| *frames < until)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        held.1
    }

    /// The options in force: the start's, with the cursor as last set.
    pub fn options(&self) -> CaptureOptions {
        self.options
    }

    /// Shows or hides the mouse cursor in the frames from now on, without a new session (module
    /// doc, Cursor and border). A later rebuild keeps the choice; while a rebuild did not start
    /// there is no session to tell, and the next one starts with it.
    pub fn set_cursor(&mut self, on: bool) -> Result<(), CaptureError> {
        self.options.cursor = on;
        let Some(capture) = &self.capture else {
            return Ok(());
        };
        let applied = capture.set_cursor(on);
        self.setup.cursor_applied = applied.is_ok();
        applied
    }

    pub fn setup(&self) -> SessionSetup {
        self.setup
    }

    pub fn target(&self) -> CaptureTarget {
        self.target
    }

    pub fn stats(&self) -> CaptureStats {
        self.counters.snapshot()
    }

    /// Stops the capture and returns the final counters. The sink has been dropped when it returns.
    pub fn stop(mut self) -> Result<CaptureStats, CaptureError> {
        drop(self.spare.take());
        if let Some(mut capture) = self.capture.take() {
            capture.close()?;
        }
        Ok(self.stats())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gaps in seconds between the compositions of a source that presents at `rate` on a
    /// display of `refresh` Hz, each present shown at the next refresh, over two seconds; `phase`
    /// is where the first present falls in its refresh (0 to 1).
    fn composition_gaps(rate: u32, refresh: f64, phase: f64) -> impl Iterator<Item = f64> {
        let (period, tick) = (1.0 / f64::from(rate), 1.0 / refresh);
        let composed = move |n: u32| ((f64::from(n) * period) / tick + phase).ceil() * tick;
        (1..2 * rate).map(move |n| composed(n) - composed(n - 1))
    }

    /// Regression: the full period as the interval let 88 % of a 60 fps window through on a
    /// 165 Hz display (module doc, Rate).
    #[test]
    fn the_capture_interval_passes_every_frame_of_a_game_at_the_output_rate() {
        for rate in [30, 60, 120, 144, 165, 240] {
            let interval = CaptureOptions::for_rate(FrameRate::fps(rate)).min_update_interval;
            let interval = interval.as_secs_f64();
            // A display slower than the game cannot show every frame, whatever WGC does.
            let displays = [60.0, 75.0, 120.0, 144.0, 165.0, 239.76, 240.0, 360.0];
            for refresh in displays.into_iter().filter(|hz| *hz >= f64::from(rate)) {
                for phase in [0.1, 0.35, 0.6, 0.85] {
                    for gap in composition_gaps(rate, refresh, phase) {
                        assert!(gap >= interval, "{rate} fps on {refresh} Hz: a {gap} s gap");
                    }
                }
            }
        }
    }

    /// Regression: the picture was cut to the pool's new size, larger than the surface of a frame
    /// in flight, and the engine's copy failed (`texture is 3826x2153, expected 3842x2192`).
    #[test]
    fn a_frame_from_before_the_pool_recreation_is_cut_to_its_own_surface() {
        let (old, new) = (FrameSize::new(3826, 2153), FrameSize::new(3842, 2192));
        let fit = FrameFit::of(new, old, new);
        assert_eq!(fit, FrameFit { picture: old, stale: true, recreate: false });
    }

    /// Regression: the format was read only at a start or a health rebuild, so a session that
    /// began in HDR kept mapping SDR frames with the old white after HDR was switched off, and a
    /// new SDR brightness kept the old one (module doc, Colour).
    #[test]
    fn a_changed_colour_mode_or_level_rebuilds_the_session_and_an_unchanged_one_does_not() {
        use bsp_model::units::HdrLevels;
        let hdr = |white, peak| {
            CaptureFormat::Rgba16Float(HdrLevels { sdr_white_nits: white, peak_nits: peak })
        };
        // (case, session, display now, rebuild)
        let cases = [
            ("SDR stays SDR", CaptureFormat::Bgra8, CaptureFormat::Bgra8, false),
            ("HDR unchanged", hdr(200, 1000), hdr(200, 1000), false),
            ("HDR switched off", hdr(200, 1000), CaptureFormat::Bgra8, true),
            ("HDR switched on", CaptureFormat::Bgra8, hdr(200, 1000), true),
            ("SDR brightness moved", hdr(200, 1000), hdr(240, 1000), true),
            ("another display's peak", hdr(200, 1000), hdr(200, 600), true),
        ];
        for (case, session, display, rebuild) in cases {
            assert_eq!(colour_moved(session, display), rebuild, "{case}");
        }
    }

    #[test]
    fn the_picture_never_exceeds_the_surface_and_a_new_content_size_recreates_the_pool() {
        // (case, [content, surface, pool, expected picture], stale, recreate)
        let cases = [
            ("steady", [(8, 6), (8, 6), (8, 6), (8, 6)], false, false),
            ("grown", [(9, 7), (8, 6), (8, 6), (8, 6)], false, true),
            ("shrunk", [(7, 5), (8, 6), (8, 6), (7, 5)], false, true),
            ("wider and lower", [(9, 5), (8, 6), (8, 6), (8, 5)], false, true),
            ("shrunk, in flight", [(7, 5), (8, 6), (7, 5), (7, 5)], true, false),
            ("back to the old size, in flight", [(8, 6), (8, 6), (9, 7), (8, 6)], true, true),
            ("minimised", [(0, 0), (8, 6), (8, 6), (0, 0)], false, false),
        ];
        for (case, sizes, stale, recreate) in cases {
            let [content, surface, pool, picture] = sizes.map(|(w, h)| FrameSize::new(w, h));
            let fit = FrameFit::of(content, surface, pool);
            assert_eq!(fit, FrameFit { picture, stale, recreate }, "{case}");
        }
    }
}
