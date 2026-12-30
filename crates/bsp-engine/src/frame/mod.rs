//! The frame path of a session (crate doc, Threads and Queues): the WGC callback ([`capture`]) and
//! the video thread ([`video`]), which takes its frames over a hand-off ([`handoff`]), paces and
//! converts them ([`convert`], with the GPU-free logic in [`pacing`]) and encodes them ([`encode`],
//! with its NVENC inputs in [`inputs`]); an HDR capture's tone map follows the run's latch
//! ([`tone`]).

pub(crate) mod capture;
pub(crate) mod content;
pub(crate) mod convert;
pub(crate) mod encode;
pub(crate) mod handoff;
pub(crate) mod inputs;
pub(crate) mod outbox;
pub(crate) mod pacing;
pub(crate) mod tone;
#[cfg(test)]
pub(crate) mod trace;
pub(crate) mod video;
