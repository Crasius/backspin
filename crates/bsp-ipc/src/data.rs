//! A stream's data pipe on the wire, between the app and a storage: the app writes a block request,
//! the storage writes the answer's head and the block's bytes. The formats are
//! [`crate::storage::block`]'s; this module puts them on any byte stream, so the app's pipe client,
//! the storage's pipe server and the tests (a `Cursor`) share one reader and one writer.
//!
//! **Nothing allocates.** A request is a fixed 16 bytes on the stack; an answer's bytes are read
//! straight into the caller's buffer (the app's block buffer, allocated once at the open), so a
//! read of a block allocates nothing while a clip plays.
//!
//! **The server's instance.** [`listen`] creates the one instance of a data pipe with the control
//! pipe's user-only descriptor and blocking I/O, [`accept`] waits for the app; the storage's
//! serving thread then reads and writes the [`File`] with the functions here.
//!
//! **Untrusted.** A head with an unknown status, a failure that announces bytes, or more bytes
//! than a block or the caller's buffer holds is an `InvalidData` error and the stream is not
//! read further: nothing after it can be trusted to start at a request or an answer.

use std::fs::File;
use std::io::{self, Read, Write};

use crate::storage::block::{ANSWER_HEAD, BlockAnswer, BlockRequest, BlockStatus, REQUEST_LEN};

/// The one server instance of the data pipe `name` (`crate::storage_data_pipe_name`), blocking,
/// for the current user only (module doc); fails when the name is taken.
pub fn listen(name: &str) -> io::Result<File> {
    crate::platform::listen_data(name)
}

/// Blocks until the app opened `pipe`, an instance [`listen`] made.
pub fn accept(pipe: &File) -> io::Result<()> {
    crate::platform::accept_data(pipe)
}

/// Writes one request.
pub fn write_request(to: &mut impl Write, request: BlockRequest) -> io::Result<()> {
    to.write_all(&request.encode())?;
    to.flush()
}

/// Reads one request; `UnexpectedEof` when the app closed the pipe.
pub fn read_request(from: &mut impl Read) -> io::Result<BlockRequest> {
    let mut bytes = [0; REQUEST_LEN];
    from.read_exact(&mut bytes)?;
    Ok(BlockRequest::decode(&bytes))
}

/// Writes one answer: `status` and, for [`BlockStatus::Ok`], the block's `bytes`. A failure
/// with bytes, or more bytes than a block, is refused before anything is written.
pub fn write_answer(to: &mut impl Write, status: BlockStatus, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| too_long())?;
    if status != BlockStatus::Ok && len != 0 {
        return Err(invalid("a failed block carries no bytes"));
    }
    let mut head = [0; ANSWER_HEAD];
    BlockAnswer { status, len }.encode(&mut head).map_err(|_| invalid("the head is short"))?;
    if BlockAnswer::decode(head).is_none() {
        return Err(too_long());
    }
    to.write_all(&head)?;
    to.write_all(bytes)?;
    to.flush()
}

/// Reads one answer into the caller's buffer `into`: its head into the first [`ANSWER_HEAD`]
/// bytes, its block's bytes right after, so the bytes land where the caller keeps them and are
/// never copied again (module doc, Nothing allocates). Fails with `InvalidData` for a head the
/// contract does not allow or more bytes than `into` holds after the head.
pub fn read_answer_into(from: &mut impl Read, into: &mut [u8]) -> io::Result<BlockAnswer> {
    let head = into.first_chunk_mut::<ANSWER_HEAD>().ok_or_else(too_long)?;
    from.read_exact(head)?;
    let answer =
        BlockAnswer::decode(*head).ok_or_else(|| invalid("a block answer is malformed"))?;
    let len = usize::try_from(answer.len).map_err(|_| too_long())?;
    let end = ANSWER_HEAD.checked_add(len).ok_or_else(too_long)?;
    let target = into.get_mut(ANSWER_HEAD..end).ok_or_else(too_long)?;
    from.read_exact(target)?;
    Ok(answer)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn too_long() -> io::Error {
    invalid("a block answer is longer than its buffer or a block")
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::storage::block::BLOCK_LEN;

    use super::*;

    #[test]
    fn a_request_and_an_answer_cross_a_stream_and_fill_the_callers_buffer() {
        let mut wire = Vec::new();
        let request = BlockRequest { stream: 2, track: 1, block: 9 };
        write_request(&mut wire, request).unwrap();
        write_answer(&mut wire, BlockStatus::Ok, b"block bytes").unwrap();
        write_answer(&mut wire, BlockStatus::Lost, b"").unwrap();
        let mut stream = Cursor::new(wire);
        assert_eq!(read_request(&mut stream).unwrap(), request);
        let mut buffer = [0; 32];
        let answer = read_answer_into(&mut stream, &mut buffer).unwrap();
        assert_eq!((answer.status, answer.len), (BlockStatus::Ok, 11));
        let head = *buffer.first_chunk::<ANSWER_HEAD>().unwrap();
        assert_eq!(BlockAnswer::decode(head), Some(answer), "the head leads the buffer");
        assert_eq!(&buffer[ANSWER_HEAD..][..11], b"block bytes");
        let lost = read_answer_into(&mut stream, &mut buffer).unwrap();
        assert_eq!((lost.status, lost.len), (BlockStatus::Lost, 0));
        let end = read_request(&mut stream).unwrap_err();
        assert_eq!(end.kind(), io::ErrorKind::UnexpectedEof, "the app closed the pipe");
    }

    /// A head the contract does not allow, or one longer than the caller's buffer, is refused
    /// and nothing is written past the buffer.
    #[test]
    fn a_malformed_or_oversized_answer_is_refused() {
        let refused = |wire: Vec<u8>, room: usize| {
            let mut buffer = vec![0; ANSWER_HEAD + room];
            read_answer_into(&mut Cursor::new(wire), &mut buffer).unwrap_err().kind()
        };
        let head = |status: u32, len: u32| {
            let mut bytes = status.to_le_bytes().to_vec();
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes
        };
        assert_eq!(refused(head(7, 0), 8), io::ErrorKind::InvalidData, "unknown status");
        assert_eq!(refused(head(1, 3), 8), io::ErrorKind::InvalidData, "a failure with bytes");
        let mut long = head(0, 9);
        long.extend_from_slice(&[1; 9]);
        assert_eq!(refused(long, 8), io::ErrorKind::InvalidData, "longer than the buffer");
        assert_eq!(refused(head(0, 4), 8), io::ErrorKind::UnexpectedEof, "cut off");

        let mut wire = Vec::new();
        let kind = write_answer(&mut wire, BlockStatus::Refused, b"x").unwrap_err().kind();
        assert_eq!(kind, io::ErrorKind::InvalidData);
        let over = vec![0; BLOCK_LEN + 1];
        assert!(write_answer(&mut wire, BlockStatus::Ok, &over).is_err());
        assert_eq!(wire, Vec::<u8>::new(), "nothing written for a refused answer");
    }

    /// The add-on's instance serves one client across a real pipe, and a second server of the
    /// same name is refused, so no other program can stand in for the add-on.
    #[test]
    fn a_data_pipe_carries_a_block_and_its_name_is_held() {
        let name = format!(r"\\.\pipe\Backspin-IpcData.test.{}", std::process::id());
        let server = listen(&name).unwrap();
        assert!(listen(&name).is_err(), "the first instance holds the name");
        let serving = std::thread::spawn(move || {
            accept(&server).unwrap();
            let mut pipe = &server;
            let request = read_request(&mut pipe).unwrap();
            write_answer(&mut pipe, BlockStatus::Ok, b"bytes").unwrap();
            request
        });
        let mut client = std::fs::OpenOptions::new().read(true).write(true).open(&name).unwrap();
        let request = BlockRequest { stream: 1, track: 0, block: 3 };
        write_request(&mut client, request).unwrap();
        let mut buffer = [0; ANSWER_HEAD + 8];
        let answer = read_answer_into(&mut client, &mut buffer).unwrap();
        let bytes = &buffer[ANSWER_HEAD..][..5];
        assert_eq!((answer.status, bytes), (BlockStatus::Ok, b"bytes".as_slice()));
        assert_eq!(serving.join().unwrap(), request);
    }
}
