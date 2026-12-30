//! The Windows.Graphics.Capture session behind [`crate::session::CaptureSession`]; the design is
//! in that module's doc.
//!
//! The frame callback runs on WGC's worker thread. It holds one lock for its whole run, which
//! `release` takes too: an uncontended lock costs no allocation and no wait, and it lets
//! `release` wait out a callback in flight and take the sink back before it returns, for a
//! rebuild to hand to the next session or for `close` to drop; `park` takes it out the same way
//! and leaves the session running without one, its callback handing each frame back unseen, and
//! `resume` puts a new one in after closing the frames the pool holds from the park. The pool is
//! closed or made again only once no frame of it is out (`crate::pool`): made again here, in the
//! callback, by the first arrival that finds none out ([`Delivery::make_again`]), and no frame is
//! handed on until then. A start that fails hands the sink back the same way ([`Refused`]). Per frame
//! the callback allocates nothing on the Rust heap; a few COM calls (the frame's content size, stamp
//! and surface description) and reference counting are all the work besides the sink.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize};
use windows::Foundation::{TimeSpan as WinrtTimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind,
    GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{AgileReference, IInspectable, Interface};

use super::colour;
use super::desktop::window_of;
use crate::pool::{CaptureBuffer, LentFrame, Pool};
use crate::session::{
    BorderAccess, CaptureCounters, CaptureError, CaptureOptions, CaptureTarget, CapturedFrame,
    MOST_BUFFERS, SessionSetup,
};
use crate::size::{STILL, SizeWatch, shown};

pub(crate) type Sink = Box<dyn FnMut(CapturedFrame) + Send>;

/// What the frame callback needs, behind the one lock: the sink until `close` drops it, the pool
/// until the session lets go of it, and what making the pool again needs.
struct Delivery {
    sink: Option<Sink>,
    pool: Option<Arc<Pool>>,
    pool_size: SizeInt32,
    /// Whether the content's other size held.
    watch: SizeWatch,
    /// The size that held: no frame is handed on until the pool is made again with it.
    wanted: Option<SizeInt32>,
    /// The stamp of the newest composition.
    newest: Timestamp,
    /// The Windows Runtime device is not `Send`; its agile reference is, and resolves on WGC's
    /// thread.
    device: AgileReference<IDirect3DDevice>,
    format: CaptureFormat,
    buffers: i32,
}

impl Delivery {
    /// Makes the pool again at the size that held, if no frame of it is out (`session` module doc,
    /// Pool); only the callback calls it, so none goes out meanwhile.
    fn make_again(&mut self, pool: &Pool, counters: &CaptureCounters) {
        if let Some(size) = self.wanted
            && pool.is_whole()
        {
            self.wanted = None;
            if self.recreate(pool, size).is_ok() {
                counters.recreation();
            } else {
                counters.failure();
            }
        }
    }

    fn recreate(&mut self, pool: &Pool, size: SizeInt32) -> windows::core::Result<()> {
        let device = self.device.resolve()?;
        pool.frames.Recreate(&device, pixel_format(self.format), self.buffers, size)?;
        self.pool_size = size;
        Ok(())
    }
}

/// One running capture with its event registrations.
pub(crate) struct WgcCapture {
    item: GraphicsCaptureItem,
    /// `None` once it was released.
    pool: Option<Arc<Pool>>,
    frame_token: i64,
    closed_token: i64,
    delivery: Arc<Mutex<Delivery>>,
}

/// Why [`start`] failed, with the sink handed back for another attempt.
pub(crate) struct Refused {
    pub(crate) error: CaptureError,
    /// `None` only if the sink was lost, which no failure path does.
    pub(crate) sink: Option<Sink>,
}

/// A session up to its sink: the Windows Runtime device, the item, the pool and the session,
/// configured.
struct Prepared {
    device: IDirect3DDevice,
    item: GraphicsCaptureItem,
    pool: Arc<Pool>,
    setup: SessionSetup,
    size: SizeInt32,
    format: CaptureFormat,
    buffers: i32,
}

pub(crate) fn start(
    device: &ID3D11Device,
    target: CaptureTarget,
    options: &CaptureOptions,
    sink: Sink,
    counters: Arc<CaptureCounters>,
) -> Result<(WgcCapture, SessionSetup), Refused> {
    match prepare(device, target, options, &counters) {
        Ok(prepared) => launch(prepared, sink, counters),
        Err(error) => Err(Refused { error, sink: Some(sink) }),
    }
}

fn prepare(
    device: &ID3D11Device,
    target: CaptureTarget,
    options: &CaptureOptions,
    counters: &Arc<CaptureCounters>,
) -> Result<Prepared, CaptureError> {
    if !GraphicsCaptureSession::IsSupported().map_err(api("GraphicsCaptureSession::IsSupported"))? {
        return Err(CaptureError::Unsupported);
    }
    let device = winrt_device(device)?;
    let item = create_item(target)?;
    let reported = item.Size().map_err(api("GraphicsCaptureItem::Size"))?;
    // A minimised window reports 0 x 0, which the pool refuses; the first frame recreates it.
    let size = SizeInt32 { Width: reported.Width.max(1), Height: reported.Height.max(1) };
    let format = colour::capture_format(target);
    let buffers = i32::try_from((options.buffers as usize).clamp(1, MOST_BUFFERS)).unwrap_or(3);
    let frames = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &device,
        pixel_format(format),
        buffers,
        size,
    )
    .map_err(api("Direct3D11CaptureFramePool::CreateFreeThreaded"))?;
    let session = frames.CreateCaptureSession(&item).map_err(api("CreateCaptureSession"))?;
    let setup = configure(&session, options, size, format);
    let pool = Pool::new(frames, session, Arc::clone(counters));
    Ok(Prepared { device, item, pool, setup, size, format, buffers })
}

/// Hands the sink to the prepared session and starts it; on failure the sink comes back.
fn launch(
    prepared: Prepared,
    sink: Sink,
    counters: Arc<CaptureCounters>,
) -> Result<(WgcCapture, SessionSetup), Refused> {
    let Prepared { device, item, pool, setup, size, format, buffers } = prepared;
    let agile = match AgileReference::new(&device) {
        Ok(agile) => agile,
        Err(e) => return Err(Refused { error: api("AgileReference::new")(e), sink: Some(sink) }),
    };
    let delivery = Arc::new(Mutex::new(Delivery {
        sink: Some(sink),
        pool: Some(Arc::clone(&pool)),
        pool_size: size,
        watch: SizeWatch::default(),
        wanted: None,
        newest: Timestamp::from_hns(0),
        device: agile,
        format,
        buffers,
    }));
    // Nothing is delivered before StartCapture, so a failure before it finds the sink in place. The
    // pool goes with the last hold on it.
    let refuse = |error| {
        let mut delivery = delivery.lock().unwrap_or_else(PoisonError::into_inner);
        delivery.pool = None;
        Refused { error, sink: delivery.sink.take() }
    };
    let on_frame = frame_handler(Arc::clone(&delivery), Arc::clone(&counters));
    let frame_token = match pool.frames.FrameArrived(&on_frame) {
        Ok(token) => token,
        Err(e) => return Err(refuse(api("FrameArrived")(e))),
    };
    let on_closed = TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
        counters.item_closed();
        Ok(())
    });
    let closed_token = match item.Closed(&on_closed) {
        Ok(token) => token,
        Err(e) => return Err(refuse(api("GraphicsCaptureItem::Closed")(e))),
    };
    let started = pool.session.StartCapture();
    let pool = Some(pool);
    let mut capture =
        WgcCapture { item, pool, frame_token, closed_token, delivery: Arc::clone(&delivery) };
    if let Err(e) = started {
        // What was set up closes here; the sink comes back with the start's error.
        let (sink, _closed_with_the_failure) = capture.release();
        return Err(Refused { error: api("StartCapture")(e), sink });
    }
    Ok((capture, setup))
}

impl WgcCapture {
    /// Unregisters the callbacks, waits for one in flight, takes the sink back and lets go of the
    /// pool, which closes with its session unless a frame is still out (`crate::pool`, The end).
    /// Runs once; later calls do nothing and return no sink.
    pub(crate) fn release(&mut self) -> (Option<Sink>, Result<(), CaptureError>) {
        let Some(pool) = self.pool.take() else { return (None, Ok(())) };
        let unhooked = pool
            .frames
            .RemoveFrameArrived(self.frame_token)
            .and(self.item.RemoveClosed(self.closed_token));
        let mut delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        delivery.pool = None;
        (delivery.sink.take(), unhooked.map_err(api("ending the capture session")))
    }

    /// [`Self::release`] with the sink dropped first, which tells a consumer behind it to end: once
    /// it returns, the sink is never called again.
    pub(crate) fn close(&mut self) -> Result<(), CaptureError> {
        drop(self.park());
        self.release().1
    }

    /// Takes the sink out (`session` module doc, Park): from now on the callback hands each
    /// frame back to the pool unseen. A callback in flight finishes first. The sink comes back
    /// for the caller to drop outside the lock.
    pub(crate) fn park(&self) -> Option<Sink> {
        self.delivery.lock().unwrap_or_else(PoisonError::into_inner).sink.take()
    }

    /// Hands frames to `sink` again (`session` module doc, Park): a frame the pool still holds
    /// from the park is taken and closed unseen first, under the callback's lock, so the sink's
    /// first frame is composed after this call. Returns the frames dropped and the sink it
    /// replaced, if any, for the caller to drop outside the lock.
    pub(crate) fn resume(&self, sink: Sink) -> (u32, Option<Sink>) {
        let mut delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        let mut dropped = 0;
        // The pool holds at most its buffers; the bound only guards against a pool that refills
        // faster than this loop empties it.
        let buffers = u32::try_from(delivery.buffers).unwrap_or(1).max(1);
        while dropped < buffers {
            let Some(frame) = self.pool.as_ref().and_then(|p| p.frames.TryGetNextFrame().ok())
            else {
                break;
            };
            // A buffer that does not close stays the pool's; nothing here can tell anyone.
            let _closed = frame.Close();
            dropped += 1;
        }
        delivery.watch = SizeWatch::default();
        let replaced = delivery.sink.replace(sink);
        (dropped, replaced)
    }

    /// The size the pool does not have yet of content that drew nothing for [`STILL`] by `now`
    /// (`size` module doc).
    pub(crate) fn stands_at(&self, now: Timestamp) -> Option<FrameSize> {
        let delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        let is_still = delivery.sink.is_some() && now.since(delivery.newest) >= STILL;
        is_still.then(|| delivery.wanted.map(frame_size).or(delivery.watch.waiting())).flatten()
    }

    /// Shows or hides the mouse cursor in the frames of the running session.
    pub(crate) fn set_cursor(&self, on: bool) -> Result<(), CaptureError> {
        let Some(pool) = &self.pool else { return Ok(()) };
        let set = pool.session.SetIsCursorCaptureEnabled(on);
        set.map_err(api("SetIsCursorCaptureEnabled"))
    }
}

impl Drop for WgcCapture {
    fn drop(&mut self) {
        // Drop has nobody to tell; `CaptureSession::stop` is the path that reports the error.
        let _unreported = self.close();
    }
}

/// The WGC frame pool's format for a capture `format`.
fn pixel_format(format: CaptureFormat) -> DirectXPixelFormat {
    match format {
        CaptureFormat::Bgra8 => DirectXPixelFormat::B8G8R8A8UIntNormalized,
        CaptureFormat::Rgba16Float(_) => DirectXPixelFormat::R16G16B16A16Float,
    }
}

fn configure(
    session: &GraphicsCaptureSession,
    options: &CaptureOptions,
    size: SizeInt32,
    format: CaptureFormat,
) -> SessionSetup {
    let cursor_applied = session.SetIsCursorCaptureEnabled(options.cursor).is_ok();
    let (border_access, border_off) = if options.hide_border {
        let access = borderless_access();
        let off = session.SetIsBorderRequired(false).is_ok()
            && session.IsBorderRequired().is_ok_and(|required| !required);
        (access, off)
    } else {
        (BorderAccess::NotRequested, false)
    };
    let interval = options.min_update_interval.as_hns();
    let min_interval_applied =
        interval > 0 && session.SetMinUpdateInterval(WinrtTimeSpan { Duration: interval }).is_ok();
    SessionSetup {
        size: frame_size(size),
        format,
        border_access,
        border_off,
        cursor_applied,
        min_interval_applied,
    }
}

/// The answer to the borderless access request, asked once per process: the answer changes only
/// when the user changes the setting, which takes effect after a restart of the recorder.
pub(super) fn borderless_access() -> BorderAccess {
    static ACCESS: OnceLock<BorderAccess> = OnceLock::new();
    *ACCESS.get_or_init(|| {
        let answer =
            GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
                .and_then(|request| request.join());
        match answer {
            Ok(AppCapabilityAccessStatus::Allowed) => BorderAccess::Allowed,
            Ok(AppCapabilityAccessStatus::DeniedByUser) => BorderAccess::DeniedByUser,
            Ok(AppCapabilityAccessStatus::DeniedBySystem) => BorderAccess::DeniedBySystem,
            Ok(_) | Err(_) => BorderAccess::Unavailable,
        }
    })
}

fn frame_handler(
    delivery: Arc<Mutex<Delivery>>,
    counters: Arc<CaptureCounters>,
) -> TypedEventHandler<Direct3D11CaptureFramePool, IInspectable> {
    TypedEventHandler::new(move |_, _| {
        counters.arrival();
        on_frame(&mut delivery.lock().unwrap_or_else(PoisonError::into_inner), &counters);
        Ok(())
    })
}

fn on_frame(delivery: &mut Delivery, counters: &CaptureCounters) {
    let Some(pool) = delivery.pool.clone() else { return };
    let Ok(frame) = pool.frames.TryGetNextFrame() else {
        if delivery.sink.is_some() {
            counters.failure();
        }
        return;
    };
    let Some(sink) = delivery.sink.as_mut() else {
        // Parked (`session` module doc, Park): the frame goes back to the pool unseen, so the
        // pool never fills.
        #[cfg(feature = "test-support")]
        if let Ok(time) = frame.SystemRelativeTime() {
            counters.handed_back(Timestamp::from_hns(time.Duration));
        }
        if frame.Close().is_err() {
            counters.failure();
        }
        return;
    };
    if let Some(wanted) = delivery.wanted {
        // The new size may have moved on, or back, or show nothing now.
        let content = frame.ContentSize().unwrap_or(wanted);
        if let Ok(time) = frame.SystemRelativeTime() {
            delivery.newest = Timestamp::from_hns(time.Duration);
        }
        if frame.Close().is_err() {
            counters.failure();
        }
        counters.withheld();
        let is_new = content != delivery.pool_size && content.Width > 0 && content.Height > 0;
        delivery.wanted = is_new.then_some(content);
        return delivery.make_again(&pool, counters);
    }
    let lent = LentFrame::new(frame, Arc::clone(&pool));
    let Ok(delivered) = received(lent, frame_size(delivery.pool_size), delivery.format) else {
        counters.failure();
        return;
    };
    let Received { captured, content, surface, time } = delivered;
    delivery.newest = time;
    if surface != delivery.pool_size {
        counters.stale();
    }
    match captured {
        Some(captured) => {
            sink(captured);
            counters.frame(time);
        }
        None => counters.unshown(time),
    }
    if delivery.watch.follows(frame_size(content), frame_size(delivery.pool_size)) {
        delivery.wanted = Some(content);
        delivery.make_again(&pool, counters);
    }
}

/// A frame from the pool.
struct Received {
    /// As the sink gets it; `None` for a frame of which no part may be shown.
    captured: Option<CapturedFrame>,
    content: SizeInt32,
    surface: SizeInt32,
    time: Timestamp,
}

/// `lent` as the sink gets it, the part of its own surface that may be shown (`size` module doc): a
/// frame in flight while the pool was made again has not the size of `pool`. One of which no part
/// may be shown goes back to the pool here.
fn received(
    lent: LentFrame,
    pool: FrameSize,
    format: CaptureFormat,
) -> windows::core::Result<Received> {
    let frame = &lent.frame;
    let surface = frame.Surface()?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
    let texture = texture_of(&access)?;
    let content = frame.ContentSize()?;
    let time = Timestamp::from_hns(frame.SystemRelativeTime()?.Duration);
    let described = surface.Description()?;
    let surface = SizeInt32 { Width: described.Width, Height: described.Height };
    let picture = shown(frame_size(content), frame_size(surface), pool);
    let captured = picture.map(|size| {
        let buffer = CaptureBuffer::lent(texture, lent);
        CapturedFrame { buffer, size, format, time }
    });
    Ok(Received { captured, content, surface, time })
}

pub(super) fn winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice, CaptureError> {
    let dxgi: IDXGIDevice = device.cast().map_err(api("ID3D11Device as IDXGIDevice"))?;
    // SAFETY: `dxgi` is a live device interface; the call returns a new reference of its own.
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .map_err(api("CreateDirect3D11DeviceFromDXGIDevice"))?;
    inspectable.cast().map_err(api("IInspectable as IDirect3DDevice"))
}

pub(super) fn create_item(target: CaptureTarget) -> Result<GraphicsCaptureItem, CaptureError> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(api("IGraphicsCaptureItemInterop"))?;
    let item = match target {
        // SAFETY: the handle goes by value; the interop checks it and fails for a non-window.
        CaptureTarget::Window(hwnd) => unsafe { interop.CreateForWindow(window_of(hwnd)) },
        // SAFETY: as above, for a monitor handle.
        CaptureTarget::Monitor(monitor) => unsafe {
            interop.CreateForMonitor(HMONITOR(monitor as *mut c_void))
        },
    };
    item.map_err(api("IGraphicsCaptureItemInterop::CreateFor"))
}

fn texture_of(access: &IDirect3DDxgiInterfaceAccess) -> windows::core::Result<ID3D11Texture2D> {
    // SAFETY: `access` belongs to the frame's surface, alive for this call; GetInterface returns
    // a new reference to the texture behind it.
    unsafe { access.GetInterface::<ID3D11Texture2D>() }
}

fn frame_size(size: SizeInt32) -> FrameSize {
    FrameSize {
        width: u32::try_from(size.Width).unwrap_or(0),
        height: u32::try_from(size.Height).unwrap_or(0),
    }
}

pub(super) fn api(step: &'static str) -> impl Fn(windows::core::Error) -> CaptureError {
    move |source| CaptureError::Windows { step, source }
}
