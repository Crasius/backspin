//! The Win32, DXGI and D3D11 calls of the pattern window, each behind a safe function.
#![expect(
    unsafe_code,
    reason = "Win32 window, DXGI swap chain and D3D11 calls; each block is one documented call"
)]

pub(crate) mod gpu;
pub(crate) mod window;
