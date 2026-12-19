//! Everything that touches a vendor's runtime or Win32: one folder per runtime, `amf` and `vpl`.
//! Raw pointers and `unsafe` stay in this module (RS-DONT-03).
#![expect(
    unsafe_code,
    reason = "the vendor runtimes' C APIs and Win32 calls; each block is one documented operation inside a safe wrapper"
)]

pub mod amf;
pub mod vpl;
