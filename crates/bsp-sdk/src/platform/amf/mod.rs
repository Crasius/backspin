//! AMD's Advanced Media Framework through its C interface: the FFI declarations of the
//! vendored headers (`amf_sys`, `props`), the DLL load (`library`), owned runtime objects
//! (`object`) and the status names (`status`). Two users stand on it: `bsp-encode`'s encoder and
//! `bsp-decode`'s decoder.

pub mod amf_sys;
pub mod library;
pub mod object;
pub mod props;
pub mod status;

#[cfg(test)]
mod layout_tests;
