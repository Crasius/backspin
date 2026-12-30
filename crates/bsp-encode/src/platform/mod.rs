//! Everything that touches a GPU vendor's runtime or Win32: the backend seam
//! (`encoder`: the public `Encoder` facade, the private `Backend` contract and
//! `encode_support` with the rule that picks a backend), the adapter a device runs on
//! (`adapter`), and one folder per backend: `nvenc`, `amf` and `vpl`. Raw pointers and `unsafe`
//! stay in this module (RS-DONT-03).
#![expect(
    unsafe_code,
    reason = "the encoder runtimes' C APIs and Win32 calls; each block is one documented operation inside a safe wrapper"
)]

mod adapter;
mod amf;
mod encoder;
mod nvenc;
mod vpl;

pub use encoder::{CompletionMode, Encoder, RateChange, backend_of, encode_support, width_step};
#[cfg(feature = "test-support")]
pub use nvenc::{NvencChoice, qp::delta as nvenc_qp_delta};
