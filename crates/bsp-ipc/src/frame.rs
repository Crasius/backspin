//! Framing on the byte stream of the pipe: a `u32` little-endian body length, then the body
//! (one JSON message of [`crate::protocol`]).
//!
//! A body is at most [`MAX_FRAME`] (1 MiB, our own limit): the largest real message, a status
//! with its health list or a device list, is a few KB, so a larger length means a broken or
//! hostile peer. The decoder buffers at most one frame (1 MiB plus the length), so a peer that
//! announces a large frame and trickles it in cannot grow our memory beyond that.
//!
//! Errors are typed: [`FrameError::Oversize`] breaks the stream (nothing after it can be trusted
//! to start at a frame boundary), so the connection closes; [`FrameError::Garbage`] is one
//! undecodable message whose frame was consumed, so the stream goes on.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The largest body a frame may carry, in bytes.
pub const MAX_FRAME: usize = 1 << 20;

const LEN_BYTES: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The frame announces or carries more than [`MAX_FRAME`] bytes.
    #[error("frame of {len} bytes exceeds the limit of {MAX_FRAME} bytes")]
    Oversize { len: u64 },
    /// The body is not a valid message of the expected type; the frame was consumed.
    #[error("undecodable message: {0}")]
    Garbage(serde_json::Error),
    /// The message could not be serialised (a path that is not valid Unicode).
    #[error("unencodable message: {0}")]
    Encode(serde_json::Error),
}

/// One message as a frame: length prefix and JSON body.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    let mut frame = vec![0; LEN_BYTES];
    serde_json::to_writer(&mut frame, message).map_err(FrameError::Encode)?;
    let body = frame.len() - LEN_BYTES;
    let len = u32::try_from(body)
        .ok()
        .filter(|_| body <= MAX_FRAME)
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
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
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
        if body > MAX_FRAME {
            return Err(FrameError::Oversize { len: u64::from(len) });
        }
        let end = LEN_BYTES + body;
        let Some(bytes) = self.buf.get(LEN_BYTES..end) else {
            return Ok(None);
        };
        let message = serde_json::from_slice(bytes).map_err(FrameError::Garbage);
        self.buf.drain(..end);
        message.map(Some)
    }

    /// Feeds every whole message to `on_message` (an undecodable one as `Err`) and stops at the
    /// first incomplete frame. Returns only the errors that break the stream.
    pub fn drain<T: DeserializeOwned>(
        &mut self,
        mut on_message: impl FnMut(Result<T, serde_json::Error>),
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
