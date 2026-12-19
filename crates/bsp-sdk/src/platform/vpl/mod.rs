//! Intel's Video Processing Library through its C API, with the GPU runtime
//! `libmfx64-gen.dll` loaded from the adapter's Driver Store folder and no dispatcher: the FFI
//! declarations of the vendored headers (`vpl_sys`), the runtime's lookup and load (`library`)
//! and the status names (`status`). Two users stand on it: `bsp-encode`'s encoder and
//! `bsp-decode`'s decoder. Everything from the load on is \[untested\] on an Intel GPU.

pub mod library;
pub mod status;
pub mod vpl_sys;

#[cfg(test)]
mod layout_tests;
