//! The values that cross the encoder's API per frame: the input handle, the submit outcome, the
//! keyframe request, the drain wait and the encoded packet. All are `Copy` or borrow, so a frame
//! moves through `submit` and `drain` without an allocation (PL-03).

use bsp_model::time::{TimeSpan, Timestamp};

/// A texture registered with one encoder (`Encoder::register`), valid for that encoder only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputId(u32);

impl InputId {
    pub(crate) const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(crate) fn index(self) -> usize {
        // u32 to usize widens on the 64-bit target.
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// What `Encoder::submit` did with a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// NVENC took the frame; its packet comes out of `drain` in submit order.
    Submitted,
    /// Every output slot is in flight (or NVENC reported itself busy). The frame was not taken:
    /// the caller drains, then submits again or drops its oldest unencoded frame and counts the
    /// drop (PL-02).
    Busy,
}

/// Whether a frame must be a keyframe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyframeRequest {
    /// NVENC's GOP decides: a keyframe every second.
    Auto,
    /// A keyframe now (with its sequence header or parameter sets), for a recording that must
    /// start here.
    Force,
}

/// How long `Encoder::drain` may wait for the oldest frame in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrainWait {
    /// Hand out only the packets that are finished; never block.
    Never,
    /// Block until the oldest frame in flight is finished or the span passed, then hand out every
    /// finished packet. For the encoder thread's idle wait only (PL-01); a synchronous session
    /// (no completion events) waits for the frame without the bound.
    Oldest(TimeSpan),
}

/// One encoded frame, as the session's codec writes it: an AV1 temporal unit in low-overhead OBU
/// format (the sequence header on keyframes, then the frame; `crate::obu` reads it), or an HEVC
/// or H.264 access unit as an Annex B byte stream (the parameter sets on keyframes, then the
/// slices; `crate::nal` reads it). `data` borrows NVENC's locked output buffer and is valid only
/// during the `drain` callback; the consumer copies it into the replay ring's arena.
#[derive(Clone, Copy, Debug)]
pub struct EncodedPacket<'a> {
    pub data: &'a [u8],
    /// The capture time the frame was submitted with.
    pub pts: Timestamp,
    pub keyframe: bool,
    /// The texture the frame came from; it may be rewritten once `Encoder::input_busy` says so.
    pub input: InputId,
}
