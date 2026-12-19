//! The sound: the realtime mixer on the output callback, the time-stretch it plays other speeds
//! through, what it shares with the decode thread and the UI, the adaptive ring target and the
//! cpal device.

pub(crate) mod device;
pub(crate) mod headroom;
pub(crate) mod mixer;
pub(crate) mod shared;
pub(crate) mod stretch;

pub use mixer::gain;
