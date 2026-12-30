//! The D3D11 device on the adapter that renders the game (PL-06): picked by LUID or by DXGI's
//! high-performance preference, never as "adapter 0" (a CPU's integrated GPU and virtual display
//! adapters can enumerate first). The one adapter rule
//! ([`AdapterChoice::of_setting`]): the settings' GPU, else the high-performance adapter,
//! for the recorder, the settings' GPU row, the decoders and the export alike. A chosen GPU that
//! is not there gives way to the high-performance adapter in [`Adapter::find`], the same for all.
//!
//! Created with BGRA support (WGC surfaces are BGRA8), video support, feature level `11_1` or
//! `11_0` (`cs_5_0`) and multithread protection on (WGC works on the device on its own thread
//! while the video thread dispatches, both on the immediate context). Before the device the process
//! takes the GPU class [`GPU_CLASS`] here, not in the recorder's process tuning: the
//! class is the process's ("sets the scheduling priority for a process" \[docs:
//! `D3DKMTSetProcessSchedulingPriorityClass`\]), the encoder's contexts included \[untested\], and
//! the engine's tests create their devices here without the recorder's tuning, so the recorder and
//! the tests run the one path. Every device sets the same value. The formats the conversion writes
//! are checked here, so a missing capability fails at start with its name instead of at the first
//! frame.
//!
//! **Threads.** NVIDIA's driver starts 35 threads with a device and 32 more once an encoder session
//! runs on it, which encode commands beside the caller and wake for every submission. The recorder
//! submits two small command buffers a frame from one thread, so they only cost it wake-ups on the
//! processors the game wants. `D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS`
//! ("prevents multiple threads from being created" \[docs\], not recommended for general use)
//! keeps the 32 away: a 1440p window at 144 fps recorded at 60 took 98 threads and 1,469 to 1,704
//! context switches a second without it, 63 threads and 850 to 1,013 with it \[measured\]. The app
//! presents, and with those threads `Present` spins inside the driver: 747 ms of CPU a second on the
//! window's thread against 232 \[measured\].
//!
//! The app's device ([`GpuDevice::shared`]) writes no NV12, so a card without that format still shows
//! the window.
#![expect(unsafe_code, reason = "DXGI and D3D11 calls to pick the adapter and create the device")]

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bsp_model::settings::GpuChoice;
use bsp_model::units::ByteSize;
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG,
    D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_FEATURE_DATA_FORMAT_SUPPORT2,
    D3D11_FEATURE_FORMAT_SUPPORT2, D3D11_FORMAT_SUPPORT, D3D11_FORMAT_SUPPORT_RENDER_TARGET,
    D3D11_FORMAT_SUPPORT_TEXTURE2D, D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW,
    D3D11_FORMAT_SUPPORT2_UAV_TYPED_STORE, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11Device3, ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_DEVICE_HUNG,
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    DXGI_ERROR_NOT_FOUND, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice,
    IDXGIDevice3, IDXGIFactory1, IDXGIFactory4, IDXGIFactory6,
};
use windows::core::{HRESULT, Interface};

use super::adapter_type::is_display_only;
use super::byte_size_of;
use super::priority::{GpuClass, set_gpu_class};
use crate::error::{CallContext, GpuError, created};

/// The GPU scheduling class of the process that records: below normal, one class under
/// the normal class every process keeps unless it sets another (the end-to-end check's children
/// read `normal` \[measured\]). It measured the same as normal next to a GPU-bound load, and
/// idle starved the recorder there: idle is never the choice, as the GPU's own idle level does not
/// guarantee forward progress (`IDXGIDevice::SetGPUThreadPriority`, Remarks \[docs\]). The device's
/// own GPU thread priority stays at its default: one step below it on top of this class measured
/// the same there.
pub const GPU_CLASS: GpuClass = GpuClass::BelowNormal;

/// Which adapter the device lives on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterChoice {
    /// The adapter with this LUID and no other, one this run of Windows named.
    Luid(u64),
    /// The settings' GPU; the high-performance adapter while it is not there.
    Chosen(GpuChoice),
    /// DXGI's high-performance preference (the discrete GPU on a hybrid machine).
    HighPerformance,
}

impl AdapterChoice {
    /// The adapter every part of the app uses (module doc): the settings' `general.gpu`
    /// when one is chosen, else the high-performance adapter, which Windows runs games on by
    /// default. Not the adapter of the game's monitor: on a laptop without a MUX that is the iGPU
    /// driving the panel while the game renders on the discrete GPU, and the settings, the
    /// decoders and the export do not know the game's monitor.
    pub fn of_setting(gpu: Option<&GpuChoice>) -> Self {
        gpu.map_or(Self::HighPerformance, |gpu| Self::Chosen(gpu.clone()))
    }
}

/// One hardware adapter, as the settings list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    pub name: String,
    pub luid: u64,
    /// The PCI vendor id (`DXGI_ADAPTER_DESC1::VendorId`): `0x10de` NVIDIA, `0x1002` AMD,
    /// `0x8086` Intel. The encoder's backend follows it.
    pub vendor: u32,
    /// The PCI device id (`DXGI_ADAPTER_DESC1::DeviceId`): which card of the vendor's.
    pub device: u32,
    pub dedicated_memory: ByteSize,
    /// The version of the adapter's user-mode driver as DXGI reports it
    /// (`IDXGIAdapter::CheckInterfaceSupport`), `0` when it does not. A statement about what the
    /// driver's decoder plays holds for one version of it.
    pub driver: u64,
}

/// The D3D11 device, its immediate context and the adapter it runs on.
pub struct GpuDevice {
    device: ID3D11Device,
    device3: ID3D11Device3,
    context: ID3D11DeviceContext,
    multithread: ID3D11Multithread,
    adapter: AdapterInfo,
    /// An encoder refused an output texture for its spare rows ([`GpuDevice::refuse_spare_rows`]).
    exact_rows: AtomicBool,
    /// How often what was queued was sent to the card ([`GpuDevice::sent`]).
    sent: AtomicU64,
    /// The decoders with pictures here ([`GpuDevice::tidy`]).
    decoders: AtomicUsize,
    /// One of them went, and the driver may keep its memory.
    has_spare: AtomicBool,
}

/// The device's immediate context held by one thread, for calls that belong together
/// ([`GpuDevice::hold`]).
pub struct Hold<'a>(&'a ID3D11Multithread, PhantomData<*const ()>);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        // SAFETY: `GpuDevice::hold` entered the section on this thread, which a `Hold` does not
        // leave: it is not `Send`.
        unsafe { self.0.Leave() };
    }
}

/// A hardware adapter picked by an [`AdapterChoice`], without a device: its facts and its DXGI
/// interface.
pub struct Adapter {
    dxgi: IDXGIAdapter1,
    info: AdapterInfo,
}

impl Adapter {
    /// The adapter `choice` names; a software adapter is refused. It leaves the process's GPU
    /// class alone.
    pub fn find(choice: AdapterChoice) -> Result<Self, GpuError> {
        // SAFETY: no preconditions; the factory is released when it drops.
        let factory: IDXGIFactory1 =
            unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1")?;
        let dxgi = match choice {
            AdapterChoice::Luid(luid) => adapter_by_luid(&factory, luid)?,
            AdapterChoice::Chosen(gpu) => chosen_adapter(&factory, &gpu)?,
            AdapterChoice::HighPerformance => high_performance_adapter(&factory)?,
        };
        let (info, software) = adapter_info(&dxgi)?;
        if software {
            return Err(GpuError::SoftwareAdapter(info.name));
        }
        Ok(Self { dxgi, info })
    }

    /// The adapter as it is, a software one too.
    pub(super) fn of(dxgi: IDXGIAdapter1) -> Result<Self, GpuError> {
        let (info, _is_software) = adapter_info(&dxgi)?;
        Ok(Self { dxgi, info })
    }

    pub fn info(&self) -> &AdapterInfo {
        &self.info
    }

    /// The DXGI interface, for a vendor's runtime that names its device by it
    /// (`cuD3D11GetDevice`).
    pub fn dxgi(&self) -> &IDXGIAdapter1 {
        &self.dxgi
    }
}

/// The graphics cards of the PC as they stood at one moment, for whoever keeps an answer about them.
pub struct Topology(IDXGIFactory1);

impl Topology {
    pub fn now() -> Result<Self, GpuError> {
        // SAFETY: no preconditions; the factory is released when it drops.
        let factory = unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1")?;
        Ok(Self(factory))
    }

    /// Whether no card came or went since; one that got another driver did both.
    pub fn is_current(&self) -> bool {
        // SAFETY: a valid factory; the call only reads its state.
        unsafe { self.0.IsCurrent() }.as_bool()
    }
}

impl GpuDevice {
    /// The recorder's device: the process takes the GPU class [`GPU_CLASS`] first (module doc).
    pub fn new(choice: AdapterChoice) -> Result<Self, GpuError> {
        set_gpu_class(GPU_CLASS)?;
        Self::on(&Adapter::find(choice)?)
    }

    /// A device on `adapter` that leaves the process's GPU class alone: the app's, whose
    /// decoders must not run below normal beside the UI. Everything else is as
    /// [`GpuDevice::new`] makes it.
    pub fn on(adapter: &Adapter) -> Result<Self, GpuError> {
        let made = Self::open(adapter, FLAGS)?;
        check_output_formats(&made.device)?;
        Ok(made)
    }

    pub(super) fn open(
        adapter: &Adapter,
        flags: D3D11_CREATE_DEVICE_FLAG,
    ) -> Result<Self, GpuError> {
        let info = adapter.info.clone();
        let (device, context) = create_device(&adapter.dxgi, flags)?;
        let multithread: ID3D11Multithread =
            context.cast().context("QueryInterface(ID3D11Multithread)")?;
        // SAFETY: a valid interface; the call only sets a flag of the context. The previous
        // state it returns is irrelevant on a fresh device.
        let _was_protected = unsafe { multithread.SetMultithreadProtected(true) };
        let device3: ID3D11Device3 = device.cast().context("QueryInterface(ID3D11Device3)")?;
        let exact_rows = AtomicBool::new(false);
        Ok(Self {
            device,
            device3,
            context,
            multithread,
            adapter: info,
            exact_rows,
            sent: AtomicU64::new(0),
            decoders: AtomicUsize::new(0),
            has_spare: AtomicBool::new(false),
        })
    }

    /// The app's device on the card `luid` (module doc): one for everything in the process that works
    /// there at a time, the window, the player and the stills, since each costs tens of MB and
    /// dozens of the driver's threads. Whoever asks keeps it alive, and with the last of them it
    /// goes. A device the driver took away is not handed out again.
    pub fn shared(luid: u64) -> Result<Arc<Self>, GpuError> {
        /// The devices in use, one for each card at most.
        static SHARED: Mutex<Vec<Weak<GpuDevice>>> = Mutex::new(Vec::new());
        // A second one that asks meanwhile waits for this one's device instead of making its own.
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        shared.retain(|kept| kept.upgrade().is_some_and(|device| device.removal().is_none()));
        let kept = shared.iter().filter_map(Weak::upgrade).find(|device| device.luid() == luid);
        if let Some(device) = kept {
            return Ok(device);
        }
        let adapter = Adapter::find(AdapterChoice::Luid(luid))?;
        let device = Arc::new(Self::open(&adapter, FLAGS)?);
        shared.push(Arc::downgrade(&device));
        Ok(device)
    }

    /// The device, for WGC (`CreateDirect3D11DeviceFromDXGIDevice`) and NVENC (`device`).
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// The immediate context; one thread binds compute state on it (the video thread).
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// Keeps the other threads off the immediate context until the answer drops. Each call is
    /// protected alone; a pass, which binds what it uses and then draws, holds the context over all
    /// of it, or another thread's pass changes the bindings between the two. Nothing under it may
    /// wait. The same thread may hold it again.
    pub fn hold(&self) -> Hold<'_> {
        // SAFETY: a valid interface; `Hold` leaves the section once, on this thread.
        unsafe { self.multithread.Enter() };
        Hold(&self.multithread, PhantomData)
    }

    pub(crate) fn device3(&self) -> &ID3D11Device3 {
        &self.device3
    }

    pub fn adapter(&self) -> &AdapterInfo {
        &self.adapter
    }

    /// An encoder on this device refused an output texture for the rows below its picture
    /// (`platform::texture`, module doc): every one made from now on has exactly the picture's.
    pub fn refuse_spare_rows(&self) {
        self.exact_rows.store(true, Ordering::Release);
    }

    pub(super) fn takes_spare_rows(&self) -> bool {
        !self.exact_rows.load(Ordering::Acquire)
    }

    pub fn luid(&self) -> u64 {
        self.adapter.luid
    }

    /// Whether the conversion can write 4:4:4 here: an AYUV texture that is a render
    /// target and takes typed UAVs, written through an `R8G8B8A8_UNORM` view. NV12, the format
    /// every session needs, is checked when the device is made.
    pub fn writes_full_chroma(&self) -> Result<(), GpuError> {
        require_format(&self.device, DXGI_FORMAT_AYUV, "AYUV", &OUTPUT_NEEDS, false)?;
        require_format(
            &self.device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            "R8G8B8A8_UNORM",
            &PLANE_NEEDS,
            true,
        )
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter.name
    }

    /// Submits the queued commands to the GPU without waiting for them.
    pub fn flush(&self) {
        // Counted first: what another thread queues between the two is sent and counts as not.
        self.sent.fetch_add(1, Ordering::Relaxed);
        // SAFETY: a valid context; Flush only submits queued commands.
        unsafe { self.context.Flush() };
    }

    /// Has the driver give back the memory it keeps for the next video, once the last decoder with
    /// pictures on this device is gone; whether there was one. NVIDIA's keeps 200 MB of a clip in 1440p
    /// for half a minute or for good, and gives them back within 14 to 17 ms, in which nobody else can use
    /// the device \[measured\]. The next pictures are made anew, so it is for a pause
    /// (`IDXGIDevice3::Trim` \[docs\]).
    pub fn tidy(&self) -> Result<bool, GpuError> {
        if self.decoders.load(Ordering::Acquire) > 0
            || !self.has_spare.swap(false, Ordering::AcqRel)
        {
            return Ok(false);
        }
        let device: IDXGIDevice3 = self.device.cast().context("QueryInterface(IDXGIDevice3)")?;
        // SAFETY: a live device; the call changes nothing of its state.
        unsafe { device.Trim() };
        Ok(true)
    }

    /// A decoder has its pictures here from now on.
    pub(super) fn decoder_came(&self) {
        self.decoders.fetch_add(1, Ordering::AcqRel);
    }

    /// All its pictures are gone.
    pub(super) fn decoder_went(&self) {
        self.has_spare.store(true, Ordering::Release);
        self.decoders.fetch_sub(1, Ordering::AcqRel);
    }

    /// How often what was queued was sent to the card, as far as the callers told: something queued
    /// when it stood at a number is sent once it stands higher.
    pub(crate) fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// The caller's thread just gave a texture this device wrote to an engine beside it, an encoder,
    /// which got the writing before it sent to the card, and with it everything queued.
    pub fn sent_by_reader(&self) {
        self.sent.fetch_add(1, Ordering::Relaxed);
    }

    /// `None` while the device works; why it stopped once the driver reset or removed it. Cheap
    /// enough for a check once a second and after a failed call.
    pub fn removal(&self) -> Option<DeviceRemoval> {
        // SAFETY: a valid device; the call only reads its state.
        let state = unsafe { self.device.GetDeviceRemovedReason() };
        state.err().and_then(|error| DeviceRemoval::from_code(error.code().0))
    }
}

/// Why the driver took a device away (`ID3D11Device::GetDeviceRemovedReason`). Every object made
/// on the device is dead from then on; only a new device brings the pipeline back. D3D11 offers
/// no call that removes one device (D3D12's `ID3D12Device5::RemoveDevice` has no D3D11
/// counterpart in the `windows` bindings), so the engine's tests inject the removal
/// above this type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRemoval {
    /// `DXGI_ERROR_DEVICE_REMOVED`: the adapter went away (a driver update, the GPU disabled).
    Removed,
    /// `DXGI_ERROR_DEVICE_HUNG`: a command ran too long and Windows reset the GPU (a TDR).
    Hung,
    /// `DXGI_ERROR_DEVICE_RESET`: a badly formed command reset the device.
    Reset,
    /// `DXGI_ERROR_DRIVER_INTERNAL_ERROR`.
    DriverInternal,
    /// Another failure code.
    Other(i32),
}

impl DeviceRemoval {
    /// The removal a `GetDeviceRemovedReason` code names; `None` for a success code.
    pub fn from_code(code: i32) -> Option<Self> {
        Some(match HRESULT(code) {
            ok if ok.is_ok() => return None,
            DXGI_ERROR_DEVICE_REMOVED => Self::Removed,
            DXGI_ERROR_DEVICE_HUNG => Self::Hung,
            DXGI_ERROR_DEVICE_RESET => Self::Reset,
            DXGI_ERROR_DRIVER_INTERNAL_ERROR => Self::DriverInternal,
            _ => Self::Other(code),
        })
    }

    /// The code `GetDeviceRemovedReason` returned.
    pub fn code(self) -> i32 {
        match self {
            Self::Removed => DXGI_ERROR_DEVICE_REMOVED.0,
            Self::Hung => DXGI_ERROR_DEVICE_HUNG.0,
            Self::Reset => DXGI_ERROR_DEVICE_RESET.0,
            Self::DriverInternal => DXGI_ERROR_DRIVER_INTERNAL_ERROR.0,
            Self::Other(code) => code,
        }
    }
}

impl std::fmt::Display for DeviceRemoval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Self::Removed => "the GPU was removed",
            Self::Hung => "the GPU hung and was reset",
            Self::Reset => "the GPU was reset",
            Self::DriverInternal => "the GPU driver failed",
            Self::Other(_) => "the GPU stopped",
        };
        write!(f, "{what} ({:#010x})", self.code().cast_unsigned())
    }
}

/// The graphics cards, for the GPU choice in the settings. Software adapters and those that only
/// show a display (`adapter_type`) are left out.
pub fn list_adapters() -> Result<Vec<AdapterInfo>, GpuError> {
    // SAFETY: no preconditions; the factory is released when it drops.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1")?;
    Ok(hardware_adapters(&factory)?.into_iter().map(|(_, info)| info).collect())
}

pub(super) fn hardware_adapters(
    factory: &IDXGIFactory1,
) -> Result<Vec<(IDXGIAdapter1, AdapterInfo)>, GpuError> {
    let mut adapters = Vec::new();
    for index in 0_u32.. {
        let Some(adapter) = enum_adapter(factory, index)? else { break };
        let (info, software) = adapter_info(&adapter)?;
        if software {
            continue;
        }
        match is_display_only(luid_from_u64(info.luid)) {
            Ok(true) => {}
            Ok(false) => adapters.push((adapter, info)),
            // A card listed twice is better than one that is missing.
            Err(error) => {
                tracing::warn!(name = info.name, "an adapter's type is not known: {error}");
                adapters.push((adapter, info));
            }
        }
    }
    Ok(adapters)
}

/// The settings' GPU, else the high-performance adapter (module doc).
fn chosen_adapter(factory: &IDXGIFactory1, gpu: &GpuChoice) -> Result<IDXGIAdapter1, GpuError> {
    let mut adapters = hardware_adapters(factory)?;
    let at = gpu.position(adapters.iter().map(|(_, info)| (info.luid, info.name.as_str())));
    let Some(at) = at else {
        tracing::warn!(?gpu, "the chosen GPU is not there, using the high-performance one");
        return high_performance_adapter(factory);
    };
    Ok(adapters.swap_remove(at).0)
}

fn adapter_by_luid(factory: &IDXGIFactory1, luid: u64) -> Result<IDXGIAdapter1, GpuError> {
    let factory4: IDXGIFactory4 = factory.cast().context("QueryInterface(IDXGIFactory4)")?;
    // SAFETY: a valid factory; the LUID is a plain value.
    match unsafe { factory4.EnumAdapterByLuid::<IDXGIAdapter1>(luid_from_u64(luid)) } {
        Ok(adapter) => Ok(adapter),
        Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => Err(GpuError::AdapterNotFound(luid)),
        Err(source) => Err(GpuError::Call { call: "IDXGIFactory4::EnumAdapterByLuid", source }),
    }
}

fn high_performance_adapter(factory: &IDXGIFactory1) -> Result<IDXGIAdapter1, GpuError> {
    let factory6: IDXGIFactory6 = factory.cast().context("QueryInterface(IDXGIFactory6)")?;
    // SAFETY: a valid factory; index 0 of the preference order always exists (WARP at least).
    unsafe { factory6.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) }
        .context("IDXGIFactory6::EnumAdapterByGpuPreference")
}

fn enum_adapter(factory: &IDXGIFactory1, index: u32) -> Result<Option<IDXGIAdapter1>, GpuError> {
    // SAFETY: a valid factory; an index past the last adapter returns DXGI_ERROR_NOT_FOUND.
    match unsafe { factory.EnumAdapters1(index) } {
        Ok(adapter) => Ok(Some(adapter)),
        Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => Ok(None),
        Err(source) => Err(GpuError::Call { call: "IDXGIFactory1::EnumAdapters1", source }),
    }
}

/// The adapter's name, LUID, vendor and memory, and whether it is a software adapter.
fn adapter_info(adapter: &IDXGIAdapter1) -> Result<(AdapterInfo, bool), GpuError> {
    // SAFETY: a valid adapter; the call fills a plain struct.
    let desc = unsafe { adapter.GetDesc1() }.context("IDXGIAdapter1::GetDesc1")?;
    let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    let name = String::from_utf16_lossy(desc.Description.get(..end).unwrap_or(&[]));
    let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() != 0;
    let memory = u64::try_from(desc.DedicatedVideoMemory).unwrap_or(u64::MAX);
    // SAFETY: a valid adapter and the IID of an interface every hardware adapter supports; the
    // call returns the user-mode driver's version.
    let driver =
        unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.map_or(0, i64::cast_unsigned);
    let info = AdapterInfo {
        name,
        luid: luid_to_u64(desc.AdapterLuid),
        vendor: desc.VendorId,
        device: desc.DeviceId,
        dedicated_memory: ByteSize::from_bytes(memory),
        driver,
    };
    Ok((info, software))
}

/// How every device on a card is made (module doc): WGC's surfaces are BGRA8, and the decoders and
/// encoders ask for the video interface.
const FLAGS: D3D11_CREATE_DEVICE_FLAG = D3D11_CREATE_DEVICE_FLAG(
    D3D11_CREATE_DEVICE_BGRA_SUPPORT.0
        | D3D11_CREATE_DEVICE_VIDEO_SUPPORT.0
        | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS.0,
);

fn create_device(
    adapter: &IDXGIAdapter1,
    flags: D3D11_CREATE_DEVICE_FLAG,
) -> Result<(ID3D11Device, ID3D11DeviceContext), GpuError> {
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    // SAFETY: the adapter is valid, so the driver type must be UNKNOWN; the out pointers are
    // valid locals the call fills.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            Some(&raw mut level),
            Some(&raw mut context),
        )
    }
    .context("D3D11CreateDevice")?;
    if level.0 < D3D_FEATURE_LEVEL_11_0.0 {
        return Err(GpuError::FeatureLevel(level.0));
    }
    Ok((created("D3D11CreateDevice", device)?, created("D3D11CreateDevice", context)?))
}

/// The NV12 output must be a render target (NVENC's own D3D11 sample creates its inputs so)
/// that also takes typed UAVs, and its planes' view formats must take typed UAV stores.
fn check_output_formats(device: &ID3D11Device) -> Result<(), GpuError> {
    require_format(device, DXGI_FORMAT_NV12, "NV12", &OUTPUT_NEEDS, false)?;
    require_format(device, DXGI_FORMAT_R8_UNORM, "R8_UNORM", &PLANE_NEEDS, true)?;
    require_format(device, DXGI_FORMAT_R8G8_UNORM, "R8G8_UNORM", &PLANE_NEEDS, true)
}

/// What an output texture's own format must support.
const OUTPUT_NEEDS: [(D3D11_FORMAT_SUPPORT, &str); 3] = [
    (D3D11_FORMAT_SUPPORT_TEXTURE2D, "2D textures"),
    (D3D11_FORMAT_SUPPORT_RENDER_TARGET, "render targets"),
    (D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW, "typed UAVs"),
];
/// What the view format of one of its planes must support, besides typed UAV stores.
const PLANE_NEEDS: [(D3D11_FORMAT_SUPPORT, &str); 1] =
    [(D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW, "typed UAVs")];

fn require_format(
    device: &ID3D11Device,
    format: DXGI_FORMAT,
    name: &'static str,
    needs: &[(D3D11_FORMAT_SUPPORT, &'static str)],
    typed_store: bool,
) -> Result<(), GpuError> {
    // SAFETY: a valid device; the call only reads its capabilities. It fails for a format the
    // device does not support at all.
    let Ok(support) = (unsafe { device.CheckFormatSupport(format) }) else {
        return Err(GpuError::FormatUnsupported { format: name, missing: "any support" });
    };
    for &(bit, missing) in needs {
        if support & bit.0.cast_unsigned() == 0 {
            return Err(GpuError::FormatUnsupported { format: name, missing });
        }
    }
    if !typed_store {
        return Ok(());
    }
    let mut data = D3D11_FEATURE_DATA_FORMAT_SUPPORT2 { InFormat: format, OutFormatSupport2: 0 };
    // SAFETY: the pointer and size describe the local struct the call fills.
    unsafe {
        device.CheckFeatureSupport(
            D3D11_FEATURE_FORMAT_SUPPORT2,
            (&raw mut data).cast(),
            byte_size_of::<D3D11_FEATURE_DATA_FORMAT_SUPPORT2>(),
        )
    }
    .context("CheckFeatureSupport(FORMAT_SUPPORT2)")?;
    if data.OutFormatSupport2 & D3D11_FORMAT_SUPPORT2_UAV_TYPED_STORE.0.cast_unsigned() == 0 {
        return Err(GpuError::FormatUnsupported { format: name, missing: "typed UAV stores" });
    }
    Ok(())
}

fn luid_to_u64(luid: LUID) -> u64 {
    (u64::from(luid.HighPart.cast_unsigned()) << 32) | u64::from(luid.LowPart)
}

fn luid_from_u64(value: u64) -> LUID {
    let [l0, l1, l2, l3, h0, h1, h2, h3] = value.to_le_bytes();
    LUID {
        LowPart: u32::from_le_bytes([l0, l1, l2, l3]),
        HighPart: i32::from_le_bytes([h0, h1, h2, h3]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::adapter_type::adapter_type;

    #[test]
    fn luids_round_trip_through_u64() {
        for value in [0, 1, 0x0000_0001_0000_d2a8, u64::MAX, 0x8000_0000_0000_0000] {
            assert_eq!(luid_to_u64(luid_from_u64(value)), value);
        }
    }

    /// Regression: only the recorder fell back to another adapter, so the library had no decoder
    /// and showed no pictures after Windows gave the chosen card another LUID. It asks DXGI
    /// alone and makes no device.
    #[test]
    fn a_chosen_gpu_under_a_stale_luid_is_found_by_name_and_a_missing_one_falls_back() {
        let find = |choice| Adapter::find(choice).ok().map(|adapter| adapter.info);
        let default = find(AdapterChoice::HighPerformance);
        let bare = AdapterChoice::of_setting(Some(&GpuChoice::from(u64::MAX)));
        assert_eq!(find(bare), default, "an older build's choice");
        let gone = GpuChoice { name: Some("No such card".to_owned()), luid: u64::MAX };
        assert_eq!(find(AdapterChoice::Chosen(gone)), default);
        for gpu in list_adapters().unwrap() {
            let stale = GpuChoice { name: Some(gpu.name.clone()), luid: u64::MAX };
            let found = find(AdapterChoice::Chosen(stale)).map(|found| found.name);
            assert_eq!(found, Some(gpu.name));
        }
        assert!(Adapter::find(AdapterChoice::Luid(u64::MAX)).is_err(), "a LUID stays exact");
    }

    /// Regression: each virtual display driver put the card that renders for it into the list once
    /// more. It asks this machine's DXGI and proves the most on one with such a driver.
    #[test]
    fn every_card_listed_can_render() {
        // `RenderSupported`, the first bit, read apart from the one the list goes by.
        for gpu in list_adapters().unwrap() {
            let kind = adapter_type(luid_from_u64(gpu.luid)).unwrap();
            assert_ne!(kind & 1, 0, "{} renders ({kind:#x})", gpu.name);
        }
    }

    #[test]
    fn removal_codes_name_their_cause_and_success_is_none() {
        let code = |hex: u32| hex.cast_signed();
        assert_eq!(DeviceRemoval::from_code(0), None);
        assert_eq!(DeviceRemoval::from_code(1), None, "S_FALSE is a success");
        let cases = [
            (0x887A_0005, DeviceRemoval::Removed),
            (0x887A_0006, DeviceRemoval::Hung),
            (0x887A_0007, DeviceRemoval::Reset),
            (0x887A_0020, DeviceRemoval::DriverInternal),
            (0x8007_000E, DeviceRemoval::Other(code(0x8007_000E))),
        ];
        for (hex, removal) in cases {
            assert_eq!(DeviceRemoval::from_code(code(hex)), Some(removal), "{hex:#x}");
            assert_eq!(removal.code(), code(hex));
        }
    }
}
