//! One set of GPU timing queries: a disjoint query around two timestamps. Reads use
//! `D3D11_ASYNC_GETDATA_DONOTFLUSH` and call the vtable directly, because `GetData` reports "not
//! ready" as `S_FALSE`, a success code the `windows` wrapper folds into `Ok`.
#![expect(unsafe_code, reason = "D3D11 query creation, Begin, End and GetData")]

use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Query,
};
use windows::core::{HRESULT, Interface};

use super::byte_size_of;
use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// `S_FALSE`: the query's data is not available yet.
const NOT_READY: HRESULT = HRESULT(1);

/// What a finished query set measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measured {
    /// The GPU time between the two timestamps, in nanoseconds.
    Nanos(u64),
    /// The GPU clock changed in between (power state, driver event); the sample is void.
    Disjoint,
}

pub(crate) struct TimerQueries {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    stop: ID3D11Query,
}

impl TimerQueries {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        Ok(Self {
            disjoint: create_query(device, D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: create_query(device, D3D11_QUERY_TIMESTAMP)?,
            stop: create_query(device, D3D11_QUERY_TIMESTAMP)?,
        })
    }

    /// Opens the disjoint bracket and stamps the start.
    pub(crate) fn begin(&self, device: &GpuDevice) {
        // SAFETY: a disjoint query of this device; Begin opens its bracket.
        unsafe { device.context().Begin(&self.disjoint) };
        // SAFETY: a timestamp query of this device; End records the time.
        unsafe { device.context().End(&self.start) };
    }

    /// Stamps the stop and closes the bracket.
    pub(crate) fn end(&self, device: &GpuDevice) {
        // SAFETY: as in `begin`.
        unsafe { device.context().End(&self.stop) };
        // SAFETY: closes the bracket `begin` opened.
        unsafe { device.context().End(&self.disjoint) };
    }

    /// The measurement once the GPU has finished all three queries; `None` before (never waits).
    pub(crate) fn read(&self, device: &GpuDevice) -> Result<Option<Measured>, GpuError> {
        let mut bracket = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        if !get_data(device, &self.disjoint, &mut bracket)? {
            return Ok(None);
        }
        let (mut start, mut stop) = (0_u64, 0_u64);
        if !get_data(device, &self.start, &mut start)? || !get_data(device, &self.stop, &mut stop)?
        {
            return Ok(None);
        }
        if bracket.Disjoint.as_bool() || bracket.Frequency == 0 {
            return Ok(Some(Measured::Disjoint));
        }
        let ticks = u128::from(stop.saturating_sub(start));
        let nanos = ticks * 1_000_000_000 / u128::from(bracket.Frequency);
        Ok(Some(Measured::Nanos(u64::try_from(nanos).unwrap_or(u64::MAX))))
    }
}

/// Reads one query's result into `out`; `false` while it is not ready. Sends nothing to the card.
pub(super) fn get_data<T>(
    device: &GpuDevice,
    query: &ID3D11Query,
    out: &mut T,
) -> Result<bool, GpuError> {
    get_data_with(device, query, out, D3D11_ASYNC_GETDATA_DONOTFLUSH.0.cast_unsigned())
}

/// [`get_data`] with `flags`: with none, what is queued goes to the card first.
pub(super) fn get_data_with<T>(
    device: &GpuDevice,
    query: &ID3D11Query,
    out: &mut T,
    flags: u32,
) -> Result<bool, GpuError> {
    let context = device.context();
    // SAFETY: the vtable entry is GetData of this valid context, called with a query of the same
    // device and an out pointer and size describing `out`, the query type's data struct.
    let status = unsafe {
        (context.vtable().GetData)(
            context.as_raw(),
            query.as_raw(),
            std::ptr::from_mut(out).cast(),
            byte_size_of::<T>(),
            flags,
        )
    };
    if status == NOT_READY {
        return Ok(false);
    }
    status.ok().context("GetData")?;
    Ok(true)
}

pub(super) fn create_query(device: &GpuDevice, kind: D3D11_QUERY) -> Result<ID3D11Query, GpuError> {
    let desc = D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 };
    let mut query = None;
    // SAFETY: the desc is a valid local; the out pointer is a valid local.
    unsafe { device.device().CreateQuery(&raw const desc, Some(&raw mut query)) }
        .context("CreateQuery")?;
    created("CreateQuery", query)
}
