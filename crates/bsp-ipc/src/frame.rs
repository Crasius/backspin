//! Framing on the byte stream of the pipe: a `u32` little-endian body length, then the body
//! (one message of the pipe's [`crate::Protocol`], as JSON or, on the add-on host's pipe, as
//! `MessagePack`: [`Body`]).
//!
//! A JSON body is at most [`MAX_FRAME`] (1 MiB, our own limit): the largest real message, a status
//! with its health list or a device list, is a few KB, so a larger length means a broken or
//! hostile peer. The host's pipe carries whole views and takes more ([`Body::most`]). The decoder
//! buffers at most one frame, so a peer that announces a large frame and trickles it in cannot
//! grow our memory beyond that; at rest it keeps no more than [`KEPT`].
//!
//! Errors are typed: [`FrameError::Oversize`] breaks the stream (nothing after it can be trusted
//! to start at a frame boundary), so the connection closes; [`FrameError::Garbage`] is one
//! undecodable message whose frame was consumed, so the stream goes on.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The largest JSON body a frame may carry, in bytes.
pub const MAX_FRAME: usize = 1 << 20;

/// The largest `MessagePack` body, in bytes: a whole wall of cards, or the pictures of a second of
/// an overlay, is a few MiB (our own limit).
pub const MAX_CONTRACT_FRAME: usize = 64 << 20;

const LEN_BYTES: usize = 4;
/// The room a decoder keeps between two frames; what a larger one needed goes with it (our own
/// number, far over any message that comes often).
const KEPT: usize = 64 << 10;

/// How a pipe's messages are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Body {
    #[default]
    Json,
    /// The bytes of the add-on contract (`backspin_contract::encode`).
    Contract,
}

impl Body {
    /// The largest body, in bytes.
    pub const fn most(self) -> usize {
        match self {
            Self::Json => MAX_FRAME,
            Self::Contract => MAX_CONTRACT_FRAME,
        }
    }

    fn write<T: Serialize>(self, message: &T, frame: &mut Vec<u8>) -> Result<(), FrameError> {
        match self {
            Self::Json => {
                serde_json::to_writer(frame, message).map_err(|e| FrameError::Encode(e.to_string()))
            }
            Self::Contract => {
                *frame = backspin_contract::encode_after(std::mem::take(frame), message);
                Ok(())
            }
        }
    }

    fn read<T: DeserializeOwned>(self, bytes: &[u8]) -> Result<T, FrameError> {
        match self {
            Self::Json => {
                serde_json::from_slice(bytes).map_err(|e| FrameError::Garbage(e.to_string()))
            }
            Self::Contract => {
                backspin_contract::decode(bytes).map_err(|e| FrameError::Garbage(e.to_string()))
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The frame announces or carries more bytes than the pipe takes ([`Body::most`]).
    #[error("frame of {len} bytes exceeds the limit of the pipe")]
    Oversize { len: u64 },
    /// The body is not a valid message of the expected type; the frame was consumed.
    #[error("undecodable message: {0}")]
    Garbage(String),
    /// The message could not be serialised (a path that is not valid Unicode).
    #[error("unencodable message: {0}")]
    Encode(String),
}

/// One message as a frame: length prefix and JSON body.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    encode_as(Body::Json, message)
}

/// One message as a frame with a body of the kind `kind`.
pub fn encode_as<T: Serialize>(kind: Body, message: &T) -> Result<Vec<u8>, FrameError> {
    let mut frame = vec![0; LEN_BYTES];
    kind.write(message, &mut frame)?;
    let body = frame.len() - LEN_BYTES;
    let len = u32::try_from(body)
        .ok()
        .filter(|_| body <= kind.most())
        .ok_or(FrameError::Oversize { len: u64::try_from(body).unwrap_or(u64::MAX) })?;
    if let Some(prefix) = frame.first_chunk_mut::<LEN_BYTES>() {
        *prefix = len.to_le_bytes();
    }
    Ok(frame)
}

/// Collects bytes as they arrive and yields whole messages.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    kind: Body,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// A decoder of frames with bodies of the kind `kind`.
    pub fn of(kind: Body) -> Self {
        Self { buf: Vec::new(), kind }
    }

    /// Appends bytes read from the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole message, `None` until its last byte arrived.
    pub fn next_message<T: DeserializeOwned>(&mut self) -> Result<Option<T>, FrameError> {
        let Some(len) = self.buf.first_chunk::<LEN_BYTES>().map(|b| u32::from_le_bytes(*b)) else {
            return Ok(None);
        };
        let body = usize::try_from(len).unwrap_or(usize::MAX);
        if body > self.kind.most() {
            return Err(FrameError::Oversize { len: u64::from(len) });
        }
        let end = LEN_BYTES + body;
        let Some(bytes) = self.buf.get(LEN_BYTES..end) else {
            return Ok(None);
        };
        let message = self.kind.read(bytes);
        self.buf.drain(..end);
        if self.buf.is_empty() && self.buf.capacity() > KEPT {
            self.buf = Vec::new();
        }
        message.map(Some)
    }

    /// Feeds every whole message to `on_message` (an undecodable one as `Err`) and stops at the
    /// first incomplete frame. Returns only the errors that break the stream.
    pub fn drain<T: DeserializeOwned>(
        &mut self,
        mut on_message: impl FnMut(Result<T, String>),
    ) -> Result<(), FrameError> {
        loop {
            match self.next_message::<T>() {
                Ok(Some(message)) => on_message(Ok(message)),
                Ok(None) => return Ok(()),
                Err(FrameError::Garbage(e)) => on_message(Err(e)),
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_split_across_reads_come_out_whole_and_in_order() {
        let mut stream = encode(&"first").unwrap();
        stream.extend(encode(&vec![1_u32, 2, 3]).unwrap());
        stream.extend(encode(&"third").unwrap());
        let mut decoder = FrameDecoder::new();
        let mut out = Vec::new();
        for byte in &stream {
            decoder.push(std::slice::from_ref(byte));
            while let Some(v) = decoder.next_message::<serde_json::Value>().unwrap() {
                out.push(v);
            }
        }
        assert_eq!(out, [serde_json::json!("first"), serde_json::json!([1, 2, 3]), "third".into()]);
    }

    #[test]
    fn an_announced_length_above_the_limit_breaks_the_stream() {
        let mut decoder = FrameDecoder::new();
        let too_long = u32::try_from(MAX_FRAME + 1).unwrap();
        decoder.push(&too_long.to_le_bytes());
        let err = decoder.next_message::<serde_json::Value>().unwrap_err();
        assert!(matches!(err, FrameError::Oversize { len } if len == u64::from(too_long)));
        assert!(matches!(
            decoder.drain::<serde_json::Value>(|_| {}),
            Err(FrameError::Oversize { .. })
        ));
    }

    #[test]
    fn a_frame_of_exactly_the_limit_is_accepted() {
        // A JSON string of MAX_FRAME - 2 characters plus its quotes fills the body exactly.
        let text = "x".repeat(MAX_FRAME - 2);
        let frame = encode(&text).unwrap();
        assert_eq!(frame.len(), LEN_BYTES + MAX_FRAME);
        let mut decoder = FrameDecoder::new();
        decoder.push(&frame);
        assert_eq!(decoder.next_message::<String>().unwrap().unwrap().len(), MAX_FRAME - 2);
        assert!(matches!(encode(&format!("{text}x")), Err(FrameError::Oversize { .. })));
    }

    #[test]
    fn garbage_consumes_its_frame_and_the_stream_goes_on() {
        let mut stream = 3_u32.to_le_bytes().to_vec();
        stream.extend_from_slice(b"{x]");
        stream.extend(encode(&7_u32).unwrap());
        let mut decoder = FrameDecoder::new();
        decoder.push(&stream);
        let mut seen = Vec::new();
        decoder.drain::<u32>(|m| seen.push(m.ok())).unwrap();
        assert_eq!(seen, [None, Some(7)]);
    }
}
