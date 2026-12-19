//! The D3D11, DXGI, synchronisation and D3DKMT calls of the GPU load and the GPU statistics, each
//! behind a safe function. The design is in the `gpu` module doc.
#![expect(
    unsafe_code,
    reason = "D3D11 compute and query calls, events, waitable timers and the D3DKMT thunks; each \
              block is one documented call"
)]

use bsp_model::time::TimeSpan;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_PROCESS_NODE,
    D3DKMTQueryStatistics,
};
use windows::Win32::Foundation::{E_FAIL, E_POINTER, HANDLE, LUID, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_UNORDERED_ACCESS,
    D3D11_BUFFER_DESC, D3D11_BUFFER_UAV, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT,
    D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_UAV_DIMENSION_BUFFER,
    D3D11_UNORDERED_ACCESS_VIEW_DESC, D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT,
    ID3D11Buffer, ID3D11ClassLinkage, ID3D11ComputeShader, ID3D11Device, ID3D11DeviceContext,
    ID3D11Query, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Dxgi::{
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter, IDXGIAdapter3,
    IDXGIDevice, IDXGIDevice2,
};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, GetCurrentProcess,
    SetWaitableTimer, TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::core::{Error, HRESULT, Interface, Owned, PCSTR, PCWSTR, Result, s};

use crate::pattern::display_device;

/// The load's compute shader: every thread runs `loops` dependent multiply-adds on its own
/// element, so the GPU time grows with `loops` and the result cannot be folded away.
const SHADER: &str = "
cbuffer Params : register(b0) { uint loops; uint3 unused; };
RWStructuredBuffer<float4> state : register(u0);
[numthreads(256, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    float4 v = state[id.x] + float4(id.x, 1.0, 2.0, 3.0) * 1e-6;
    [loop] for (uint i = 0; i < loops; ++i) { v = frac(v * 1.618034 + 0.318310); }
    state[id.x] = v;
}
";

/// Threads per dispatch: 4,096 groups of 256, enough to fill every shader core.
const GROUPS: u32 = 4096;
const ELEMENTS: u32 = GROUPS * 256;

/// `S_FALSE`: a query's data is not available yet.
const NOT_READY: HRESULT = HRESULT(1);

/// A D3D11 device on the primary monitor's adapter, at normal GPU priority, with the load's
/// shader bound to its immediate context.
pub(super) struct LoadDevice {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    dxgi: IDXGIDevice2,
    constants: ID3D11Buffer,
    luid: u64,
}

impl LoadDevice {
    pub(super) fn new() -> Result<Self> {
        let device = display_device()?;
        // SAFETY: a plain call on a live device.
        let context = unsafe { device.GetImmediateContext() }?;
        let dxgi: IDXGIDevice2 = device.cast()?;
        let shader = compile(&device)?;
        let constants = constant_buffer(&device)?;
        let uav = state_view(&device)?;
        // SAFETY: a compute shader of this device; no class instances.
        unsafe { context.CSSetShader(&shader, None) };
        // SAFETY: one constant buffer of this device in slot b0.
        unsafe { context.CSSetConstantBuffers(0, Some(&[Some(constants.clone())])) };
        let views = [Some(uav)];
        // SAFETY: the pointer addresses one view of this device, the count passed; no counters.
        unsafe { context.CSSetUnorderedAccessViews(0, 1, Some(views.as_ptr()), None) };
        let luid = adapter_luid(&device)?;
        Ok(Self { device, context, dxgi, constants, luid })
    }

    pub(super) fn luid(&self) -> u64 {
        self.luid
    }

    /// Sets the loop count the next dispatches run.
    pub(super) fn set_loops(&self, loops: u32) {
        let words = [loops, 0, 0, 0];
        // SAFETY: a constant buffer must be updated whole; `words` is exactly its 16 bytes.
        unsafe {
            self.context.UpdateSubresource(&self.constants, 0, None, words.as_ptr().cast(), 0, 0);
        };
    }

    /// Queues one dispatch of the shader and submits it.
    pub(super) fn dispatch_and_flush(&self) {
        // SAFETY: the shader, its constants and its view are bound since `new`.
        unsafe { self.context.Dispatch(GROUPS, 1, 1) };
        // SAFETY: a plain call; it only submits the queued commands.
        unsafe { self.context.Flush() };
    }

    /// Signals `event` once every command queued so far has finished (it flushes first).
    pub(super) fn signal(&self, event: &Event) -> Result<()> {
        // SAFETY: the event handle lives as long as `event`; DXGI sets it from its own thread.
        unsafe { self.dxgi.EnqueueSetEvent(*event.0) }
    }

    pub(super) fn stamps(&self) -> Result<Stamps> {
        Ok(Stamps {
            disjoint: query(&self.device, D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: query(&self.device, D3D11_QUERY_TIMESTAMP)?,
            end: query(&self.device, D3D11_QUERY_TIMESTAMP)?,
        })
    }

    /// Opens the timing bracket of an iteration.
    pub(super) fn begin(&self, stamps: &Stamps) {
        // SAFETY: a disjoint query of this device; Begin opens its bracket.
        unsafe { self.context.Begin(&stamps.disjoint) };
        // SAFETY: a timestamp query of this device; End records the time.
        unsafe { self.context.End(&stamps.start) };
    }

    /// Closes the timing bracket of an iteration.
    pub(super) fn end(&self, stamps: &Stamps) {
        // SAFETY: as in `begin`.
        unsafe { self.context.End(&stamps.end) };
        // SAFETY: closes the bracket `begin` opened.
        unsafe { self.context.End(&stamps.disjoint) };
    }

    /// The bracket's GPU start and end in nanoseconds, `None` when the GPU clock changed in
    /// between; read once the iteration's event fired, so every query is done.
    pub(super) fn read(&self, stamps: &Stamps) -> Result<Option<(u64, u64)>> {
        let mut bracket = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut start, mut end) = (0_u64, 0_u64);
        let done = get_data(&self.context, &stamps.disjoint, &mut bracket)?
            && get_data(&self.context, &stamps.start, &mut start)?
            && get_data(&self.context, &stamps.end, &mut end)?;
        if !done {
            return Err(Error::new(E_FAIL, "a timing query was not done after its event"));
        }
        if bracket.Disjoint.as_bool() || bracket.Frequency == 0 {
            return Ok(None);
        }
        let nanos = |ticks: u64| {
            let nanos = u128::from(ticks) * 1_000_000_000 / u128::from(bracket.Frequency);
            u64::try_from(nanos).unwrap_or(u64::MAX)
        };
        Ok(Some((nanos(start), nanos(end))))
    }
}

/// The timing queries of one iteration in flight.
pub(super) struct Stamps {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
}

/// An auto-reset event the GPU sets when an iteration finished.
pub(super) struct Event(Owned<HANDLE>);

impl Event {
    pub(super) fn new() -> Result<Self> {
        // SAFETY: no attributes, no name; the handle is owned below.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }?;
        // SAFETY: a fresh handle this wrapper alone closes.
        Ok(Self(unsafe { Owned::new(handle) }))
    }

    /// Waits until the event is set, at most `limit`.
    pub(super) fn wait(&self, limit: TimeSpan) -> Result<()> {
        let ms = u32::try_from(limit.as_hns() / 10_000).unwrap_or(u32::MAX);
        // SAFETY: a live event handle.
        let woke = unsafe { WaitForSingleObject(*self.0, ms) };
        if woke == WAIT_OBJECT_0 {
            Ok(())
        } else {
            Err(Error::new(E_FAIL, "the GPU did not finish an iteration in time"))
        }
    }
}

/// A high-resolution waitable timer: it wakes within a fraction of a millisecond without
/// raising the system's timer resolution \[docs: `CreateWaitableTimerExW`\].
pub(super) struct Timer(Owned<HANDLE>);

impl Timer {
    pub(super) fn new() -> Result<Self> {
        // SAFETY: a plain call with constant flags; the handle is owned below.
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }?;
        // SAFETY: a fresh handle this wrapper alone closes.
        Ok(Self(unsafe { Owned::new(handle) }))
    }

    /// Sleeps `delay`; nothing when it is not positive.
    pub(super) fn sleep(&self, delay: TimeSpan) -> Result<()> {
        if delay.as_hns() <= 0 {
            return Ok(());
        }
        // A negative due time is relative, in 100 ns units.
        let due = -delay.as_hns();
        // SAFETY: `due` is a valid local; no completion routine.
        unsafe { SetWaitableTimer(*self.0, &raw const due, 0, None, None, false) }?;
        // SAFETY: a live timer handle.
        let woke = unsafe { WaitForSingleObject(*self.0, u32::MAX) };
        if woke == WAIT_OBJECT_0 { Ok(()) } else { Err(Error::from_thread()) }
    }
}

/// One node (engine) of an adapter, as the kernel counts this process's use of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RawNode {
    /// Running time in 100 ns.
    pub(super) running: i64,
    pub(super) context_switches: u32,
    /// Queue packets submitted, by `D3DKMT_QUERYSTATISTICS_QUEUE_PACKET_TYPE` (render, deferred,
    /// system, MMIO flip, wait, signal, device, software).
    pub(super) queue: [u32; 8],
    /// DMA packets submitted, by `D3DKMT_QUERYSTATISTICS_DMA_PACKET_TYPE` (client render, client
    /// paging, system paging, system preemption).
    pub(super) dma: [u32; 4],
}

/// This process's use of every node of the adapter `luid`.
pub(super) fn own_nodes(luid: u64) -> Result<Vec<RawNode>> {
    let mut adapter = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_ADAPTER,
        AdapterLuid: luid_of(luid),
        ..D3DKMT_QUERYSTATISTICS::default()
    };
    // SAFETY: a zero-initialised query of the documented layout; the call fills its result.
    unsafe { D3DKMTQueryStatistics(&raw mut adapter) }.ok()?;
    // SAFETY: an adapter query fills the adapter variant of the result union.
    let count = unsafe { adapter.QueryResult.AdapterInformation.NodeCount };
    (0..count).map(|node| own_node(luid, node)).collect()
}

fn own_node(luid: u64, node: u32) -> Result<RawNode> {
    let mut query = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_PROCESS_NODE,
        AdapterLuid: luid_of(luid),
        // SAFETY: the pseudo handle of this process; it needs no closing.
        hProcess: unsafe { GetCurrentProcess() },
        ..D3DKMT_QUERYSTATISTICS::default()
    };
    query.Anonymous.QueryProcessNode.NodeId = node;
    // SAFETY: a zero-initialised query of the documented layout for this process; the call fills
    // its result.
    unsafe { D3DKMTQueryStatistics(&raw mut query) }.ok()?;
    // SAFETY: a process-node query fills the process-node variant of the result union.
    let info = unsafe { query.QueryResult.ProcessNodeInformation };
    let packets = info.PacketStatistics;
    Ok(RawNode {
        running: info.RunningTime,
        context_switches: info.ContextSwitch,
        queue: packets.QueuePacket.map(|p| p.PacketSubmited),
        dma: packets.DmaPacket.map(|p| p.PacketSubmited),
    })
}

/// This process's use of the local (dedicated) memory segment group of `device`'s adapter.
pub(super) fn local_memory_usage(device: &ID3D11Device) -> Result<u64> {
    let dxgi: IDXGIDevice = device.cast()?;
    // SAFETY: a plain call on a live device.
    let adapter: IDXGIAdapter3 = unsafe { dxgi.GetAdapter() }?.cast()?;
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: node 0 exists on every adapter; `info` is a valid local the call fills.
    unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut info) }?;
    Ok(info.CurrentUsage)
}

fn adapter_luid(device: &ID3D11Device) -> Result<u64> {
    let dxgi: IDXGIDevice = device.cast()?;
    // SAFETY: a plain call on a live device.
    let adapter: IDXGIAdapter = unsafe { dxgi.GetAdapter() }?;
    // SAFETY: a plain call on a live adapter.
    let desc = unsafe { adapter.GetDesc() }?;
    let luid = desc.AdapterLuid;
    Ok((u64::from(luid.HighPart.cast_unsigned()) << 32) | u64::from(luid.LowPart))
}

fn luid_of(value: u64) -> LUID {
    let [l0, l1, l2, l3, h0, h1, h2, h3] = value.to_le_bytes();
    LUID {
        LowPart: u32::from_le_bytes([l0, l1, l2, l3]),
        HighPart: i32::from_le_bytes([h0, h1, h2, h3]),
    }
}

fn compile(device: &ID3D11Device) -> Result<ID3D11ComputeShader> {
    let mut code: Option<ID3DBlob> = None;
    // SAFETY: the source pointer and length describe `SHADER`; the entry point and target are
    // static C strings; no defines, no include handler, no error blob; the out pointer is valid.
    unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            PCSTR::null(),
            None,
            None::<&ID3DInclude>,
            s!("main"),
            s!("cs_5_0"),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &raw mut code,
            None,
        )
    }?;
    let code = code.ok_or_else(|| Error::from(E_POINTER))?;
    // SAFETY: a live blob; the pointer stays valid as long as it.
    let data = unsafe { code.GetBufferPointer() };
    // SAFETY: as above.
    let len = unsafe { code.GetBufferSize() };
    if data.is_null() {
        return Err(Error::from(E_POINTER));
    }
    // SAFETY: the blob owns `len` bytes at `data` for its lifetime, which outlasts `bytes`.
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) };
    let mut shader = None;
    // SAFETY: the bytecode D3DCompile produced for cs_5_0; no class linkage.
    unsafe {
        device.CreateComputeShader(bytes, None::<&ID3D11ClassLinkage>, Some(&raw mut shader))
    }?;
    shader.ok_or_else(|| Error::from(E_POINTER))
}

fn constant_buffer(device: &ID3D11Device) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: 16,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
        ..D3D11_BUFFER_DESC::default()
    };
    let mut buffer = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.CreateBuffer(&raw const desc, None, Some(&raw mut buffer)) }?;
    buffer.ok_or_else(|| Error::from(E_POINTER))
}

/// The shader's state: one `float4` per thread, 16 MiB.
fn state_view(device: &ID3D11Device) -> Result<ID3D11UnorderedAccessView> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: ELEMENTS * 16,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_UNORDERED_ACCESS.0.cast_unsigned(),
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0.cast_unsigned(),
        StructureByteStride: 16,
        ..D3D11_BUFFER_DESC::default()
    };
    let mut buffer = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.CreateBuffer(&raw const desc, None, Some(&raw mut buffer)) }?;
    let buffer: ID3D11Buffer = buffer.ok_or_else(|| Error::from(E_POINTER))?;
    let view = D3D11_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
        Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
            Buffer: D3D11_BUFFER_UAV { FirstElement: 0, NumElements: ELEMENTS, Flags: 0 },
        },
    };
    let mut uav = None;
    // SAFETY: a structured buffer of this device with unordered-access binding; the desc views
    // all of its elements.
    unsafe {
        device.CreateUnorderedAccessView(&buffer, Some(&raw const view), Some(&raw mut uav))
    }?;
    uav.ok_or_else(|| Error::from(E_POINTER))
}

fn query(device: &ID3D11Device, kind: D3D11_QUERY) -> Result<ID3D11Query> {
    let desc = D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 };
    let mut query = None;
    // SAFETY: the desc and the out pointer are valid locals.
    unsafe { device.CreateQuery(&raw const desc, Some(&raw mut query)) }?;
    query.ok_or_else(|| Error::from(E_POINTER))
}

/// Reads one query's result into `out`; `false` while it is not ready. The vtable is called
/// directly because the wrapper folds `S_FALSE` (not ready) into `Ok`.
fn get_data<T>(context: &ID3D11DeviceContext, query: &ID3D11Query, out: &mut T) -> Result<bool> {
    let size = u32::try_from(size_of::<T>()).unwrap_or(u32::MAX);
    // SAFETY: the vtable entry is GetData of this live context, called with a query of the same
    // device and an out pointer and size describing `out`, the query type's data struct.
    let status = unsafe {
        (context.vtable().GetData)(
            context.as_raw(),
            query.as_raw(),
            std::ptr::from_mut(out).cast(),
            size,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0.cast_unsigned(),
        )
    };
    if status == NOT_READY {
        return Ok(false);
    }
    status.ok()?;
    Ok(true)
}
