//! Every call of Direct3D, DXGI, `DirectComposition` and the window's own of the crate (RS-DONT-03).

#[cfg(test)]
pub(crate) mod compile;
#[cfg(test)]
pub(crate) mod hand;
#[cfg(test)]
pub(crate) mod stuck;

pub(crate) mod bell;
pub(crate) mod chain;
pub(crate) mod edge;
pub(crate) mod kept;
pub(crate) mod meshes;
pub(crate) mod pictures;
pub(crate) mod pipeline;
pub(crate) mod press;
pub(crate) mod readback;
pub(crate) mod second;
pub(crate) mod tree;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod offscreen;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

/// The device a painter draws with and its immediate context.
#[derive(Clone)]
pub(crate) struct Card {
    pub(crate) device: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
}

impl Card {
    /// The card of a device that others draw with too: whoever draws holds it (`GpuDevice::hold`).
    pub(crate) fn of(gpu: &bsp_gpu::GpuDevice) -> Self {
        Self { device: gpu.device().clone(), context: gpu.context().clone() }
    }
}

/// The byte size of a Direct3D struct or buffer element as the `u32` the API takes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Direct3D structs and elements are a few bytes"
)]
const fn byte_size_of<T>() -> u32 {
    size_of::<T>() as u32
}
