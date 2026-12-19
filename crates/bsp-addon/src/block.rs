//! A stream's data pipe: the app asks for one block
//! of one track, the add-on answers with a status and the block's bytes.
//!
//! - A request is [`REQUEST_LEN`] bytes: stream id, track, block index.
//! - An answer is [`ANSWER_HEAD`] bytes (status, length) and then `length` bytes. Every block
//!   but a track's last is [`BLOCK`] bytes long; a status other than [`BlockStatus::Ok`]
//!   carries no bytes.
//! - One request is in flight per pipe; a track has a pipe of its own, so a late block of one
//!   track never holds back another's.

use crate::wire::{Reader, Short, Writer};

/// Bytes of one block (our own; the size the merged streaming fetches in).
pub const BLOCK: u64 = 2 << 20;
/// [`BLOCK`] as a buffer length.
pub const BLOCK_LEN: usize = 2 << 20;
pub const REQUEST_LEN: usize = 16;
pub const ANSWER_HEAD: usize = 8;

/// "Send me block `block` of track `track` of stream `stream`."
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRequest {
    pub stream: u32,
    pub track: u32,
    pub block: u64,
}

impl BlockRequest {
    pub fn encode(self) -> [u8; REQUEST_LEN] {
        let mut bytes = [0; REQUEST_LEN];
        let mut writer = Writer::new(&mut bytes);
        let fields = writer
            .u32(self.stream)
            .and_then(|()| writer.u32(self.track))
            .and_then(|()| writer.u64(self.block));
        debug_assert!(fields.is_ok(), "three fields of 16 bytes fit 16 bytes");
        bytes
    }

    pub fn decode(bytes: &[u8; REQUEST_LEN]) -> Self {
        let mut reader = Reader::new(bytes);
        let stream = reader.u32().unwrap_or_default();
        let track = reader.u32().unwrap_or_default();
        let block = reader.u64().unwrap_or_default();
        Self { stream, track, block }
    }
}

/// How a block request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockStatus {
    /// The block's bytes follow.
    Ok,
    /// The add-on could not get the bytes (its source failed); the stream is lost.
    Lost,
    /// The request named another stream or track than the pipe serves, or a block past the end.
    Refused,
}

impl BlockStatus {
    const fn code(self) -> u32 {
        match self {
            Self::Ok => 0,
            Self::Lost => 1,
            Self::Refused => 2,
        }
    }

    const fn of(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Ok),
            1 => Some(Self::Lost),
            2 => Some(Self::Refused),
            _ => None,
        }
    }
}

/// The head of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockAnswer {
    pub status: BlockStatus,
    /// Bytes that follow the head; at most [`BLOCK`].
    pub len: u32,
}

impl BlockAnswer {
    /// Writes the head into the first [`ANSWER_HEAD`] bytes of `into`.
    pub fn encode(self, into: &mut [u8]) -> Result<(), Short> {
        let mut writer = Writer::new(into);
        writer.u32(self.status.code())?;
        writer.u32(self.len)
    }

    /// The head in `bytes`; `None` for an unknown status or a length above [`BLOCK`].
    pub fn decode(bytes: [u8; ANSWER_HEAD]) -> Option<Self> {
        let mut reader = Reader::new(&bytes);
        let status = BlockStatus::of(reader.u32().ok()?)?;
        let len = reader.u32().ok()?;
        let fits = u64::from(len) <= BLOCK && (status == BlockStatus::Ok || len == 0);
        fits.then_some(Self { status, len })
    }
}

/// How many blocks an object of `len` bytes has.
pub const fn block_count(len: u64) -> u64 {
    len.div_ceil(BLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_and_an_answer_round_trip() {
        let request = BlockRequest { stream: 3, track: 1, block: 1 << 33 };
        assert_eq!(BlockRequest::decode(&request.encode()), request);
        let mut head = [0; ANSWER_HEAD];
        let answer = BlockAnswer { status: BlockStatus::Ok, len: 77 };
        answer.encode(&mut head).unwrap();
        assert_eq!(BlockAnswer::decode(head), Some(answer));
    }

    #[test]
    fn an_answer_with_an_unknown_status_or_too_many_bytes_is_refused() {
        let head = |status: u32, len: u32| {
            let mut bytes = [0; ANSWER_HEAD];
            bytes[..4].copy_from_slice(&status.to_le_bytes());
            bytes[4..].copy_from_slice(&len.to_le_bytes());
            bytes
        };
        assert_eq!(BlockAnswer::decode(head(9, 0)), None);
        assert_eq!(BlockAnswer::decode(head(0, u32::try_from(BLOCK).unwrap() + 1)), None);
        assert_eq!(BlockAnswer::decode(head(1, 5)), None, "a failure carries no bytes");
        assert_eq!(block_count(BLOCK + 1), 2);
        assert_eq!(block_count(0), 0);
    }
}
