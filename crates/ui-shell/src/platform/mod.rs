//! Every Direct3D call of the crate (RS-DONT-03).

#[cfg(test)]
pub(crate) mod compile;
pub(crate) mod meshes;
pub(crate) mod pictures;
pub(crate) mod pipeline;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod offscreen;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

/// The device a painter draws with and its immediate context.
#[derive(Clone)]
pub struct Card {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
}

/// The byte size of a Direct3D struct or buffer element as the `u32` the API takes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Direct3D structs and elements are a few bytes"
)]
const fn byte_size_of<T>() -> u32 {
    size_of::<T>() as u32
}
