//! The frame path of a session (crate doc, Threads and Queues): the WGC callback ([`capture`]),
//! the conversion thread ([`convert`], with the GPU-free logic in [`pacing`]), the encoder thread
//! ([`encode`], with its NVENC inputs in [`inputs`]) and the hand-offs between them
//! ([`handoff`]); an HDR capture's tone map follows the run's latch ([`tone`]).

pub(crate) mod capture;
pub(crate) mod content;
pub(crate) mod convert;
pub(crate) mod encode;
pub(crate) mod handoff;
pub(crate) mod inputs;
pub(crate) mod pacing;
pub(crate) mod tone;
#[cfg(test)]
pub(crate) mod trace;
