//! [`DirectFile`]: a new file written front to back past the system cache, for the moov-first
//! writer (`super::mp4`), whose whole length is known before its first byte. It gets its name when it
//! is whole, and goes with the program until then ([`Unfinished`]).
//!
//! - **Why past the cache.** A clip is hundreds of MB written once in a burst next to a game; the
//!   library reads back only its index and one keyframe. Through the cache, every byte is copied
//!   twice (into a write buffer, then into the cache) and sits in the cache's memory until the
//!   flush at the end writes it, which may push out pages the game reads again \[untested\]. With
//!   `FILE_FLAG_NO_BUFFERING` ("no system caching for data reads and writes" \[docs: `CreateFileW`\])
//!   each byte is copied once, into the staging buffer, and goes from there to the disk in
//!   synchronous [`STAGE`]-byte writes.
//! - **Alignment.** Unbuffered access sizes and offsets must be whole volume sectors and buffer
//!   addresses physical-sector aligned \[docs: File Buffering\]. Windows' sectors are 512 or 4096
//!   bytes; every write here starts and ends on [`ALIGN`] bytes, a multiple of both, so no sector
//!   size is queried. The last write is padded with zeros to [`ALIGN`] and the file is cut back to
//!   its length after it (`SetEndOfFile` through `File::set_len`).
//! - **Durability.** The data reaches the disk with each write; [`DirectFile::finish`] still calls
//!   `FlushFileBuffers` (`File::sync_all`), which writes the cached metadata and the drive's
//!   cache \[docs: File Caching\], as the buffered writer did. A test build leaves that call out
//!   in a process that declared its files scratch (`bsp_model::scratch`); a shipped build has no
//!   such branch.
//! - **Priority.** This file sets none; the disk thread that writes clips runs in background mode
//!   (`bsp_engine`'s `clips::disk`, Priority), and the measurements there show its writes yield to
//!   other readers of the disk.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use bsp_model::unfinished::Unfinished;

use crate::error::{MediaError, Result};

/// `FILE_FLAG_NO_BUFFERING` of `CreateFileW` (module doc).
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
/// The alignment of the staging buffer and of every write's offset and size (module doc).
pub(crate) const ALIGN: usize = 64 << 10;
/// Bytes per write but the last.
pub(crate) const STAGE: usize = 4 << 20;

pub(crate) struct DirectFile {
    file: Unfinished,
    /// The name it gets.
    path: PathBuf,
    /// [`STAGE`] bytes from `start` are the aligned window; the rest pads it to [`ALIGN`].
    stage: Vec<u8>,
    start: usize,
    /// Bytes of the window filled.
    filled: usize,
}

impl DirectFile {
    /// Begins the file `path` of `len` bytes.
    pub(crate) fn create(path: &Path, len: u64) -> Result<Self> {
        let io = |e| MediaError::io("create", path, e);
        let past_the_cache = &mut OpenOptions::new();
        past_the_cache.custom_flags(FILE_FLAG_NO_BUFFERING);
        let file = Unfinished::beside(path, past_the_cache).map_err(io)?;
        // The whole length at once: one allocation instead of one per extending write.
        file.file().set_len(aligned(len)).map_err(|e| MediaError::io("size", path, e))?;
        let stage = vec![0_u8; STAGE + ALIGN];
        let start = stage.as_ptr().align_offset(ALIGN);
        if start > ALIGN {
            return Err(MediaError::InvalidInput("no aligned staging buffer"));
        }
        Ok(Self { file, path: path.to_path_buf(), stage, start, filled: 0 })
    }

    /// Appends `bytes`, writing each full window.
    pub(crate) fn write_all(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let window = self.window_mut();
            let n = bytes.len().min(window.len());
            let (now, rest) = bytes.split_at(n);
            if let Some(slot) = window.get_mut(..n) {
                slot.copy_from_slice(now);
            }
            self.filled += n;
            bytes = rest;
            if self.filled == STAGE {
                self.flush_window(STAGE)?;
            }
        }
        Ok(())
    }

    /// Writes the rest padded to [`ALIGN`], cuts the file to `len`, flushes it and gives it its name, in
    /// the place of a file that has it.
    pub(crate) fn finish(mut self, len: u64) -> Result<()> {
        let tail = self.filled.next_multiple_of(ALIGN);
        if let Some(padding) = self.stage.get_mut(self.start + self.filled..self.start + tail) {
            padding.fill(0);
        }
        self.flush_window(tail)?;
        self.file.file().set_len(len).map_err(|e| MediaError::io("size", &self.path, e))?;
        // The flush may take seconds.
        self.file.keep().map_err(|e| MediaError::io("keep", &self.path, e))?;
        self.flush().map_err(|e| MediaError::io("sync", &self.path, e))?;
        let Self { file, path, .. } = self;
        file.becomes(&path).map_err(|e| MediaError::io("rename", &path, e))
    }

    fn flush(&self) -> std::io::Result<()> {
        #[cfg(any(test, feature = "test-support"))]
        if bsp_model::scratch::is_declared() {
            return Ok(());
        }
        self.file.file().sync_all()
    }

    /// The unfilled rest of the window.
    fn window_mut(&mut self) -> &mut [u8] {
        self.stage.get_mut(self.start + self.filled..self.start + STAGE).unwrap_or_default()
    }

    /// Writes the window's first `len` bytes (a multiple of [`ALIGN`]) and empties it.
    fn flush_window(&mut self, len: usize) -> Result<()> {
        if len > 0 {
            let window = self.stage.get(self.start..self.start + len).unwrap_or_default();
            self.file.write_all(window).map_err(|e| MediaError::io("write", &self.path, e))?;
        }
        self.filled = 0;
        Ok(())
    }
}

/// `len` rounded up to [`ALIGN`].
fn aligned(len: u64) -> u64 {
    len.next_multiple_of(ALIGN as u64)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn bytes_written_in_any_pieces_read_back_whole_at_their_exact_length() {
        let dir = std::env::temp_dir().join(format!("bsp-media-direct-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let longest = 2 * STAGE + ALIGN + 7;
        let data: Vec<u8> = (0..longest).map(|i| u8::try_from(i % 251).unwrap()).collect();
        // Empty, inside the first aligned block, across the window's end, a window and a byte.
        for len in [0, 1, ALIGN + 1, STAGE, STAGE + 1, longest] {
            for piece in [1_000, STAGE + 3] {
                let path = dir.join(format!("{len}-{piece}.bin"));
                let total = u64::try_from(len).unwrap();
                let mut file = DirectFile::create(&path, total).unwrap();
                for part in data[..len].chunks(piece) {
                    file.write_all(part).unwrap();
                }
                file.finish(total).unwrap();
                let back = fs::read(&path).unwrap();
                assert!(
                    back == data[..len],
                    "{len} bytes in pieces of {piece}: {} back",
                    back.len()
                );
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
