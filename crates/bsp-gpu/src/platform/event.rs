//! One event query: whether the card is past a point of the immediate context's work, asked
//! without flushing or waiting.
#![expect(unsafe_code, reason = "ending a D3D11 query")]

use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_EVENT, ID3D11Query};
use windows::core::BOOL;

use super::device::GpuDevice;
use super::timer::{create_query, get_data};
use crate::error::GpuError;

pub(crate) struct EventQuery(ID3D11Query);

impl EventQuery {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        create_query(device, D3D11_QUERY_EVENT).map(Self)
    }

    /// Puts the point behind everything queued so far.
    pub(crate) fn mark(&self, device: &GpuDevice) {
        // SAFETY: an event query of this device, which has only an end.
        unsafe { device.context().End(&self.0) };
    }

    /// Whether the card is past the point. A lost device does nothing any more, so it is.
    pub(crate) fn is_past(&self, device: &GpuDevice) -> bool {
        let mut passed = BOOL(0);
        get_data(device, &self.0, &mut passed).unwrap_or(true)
    }
}
