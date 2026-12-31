//! A video as its transfers read it ([`Source`]), and the bytes of one of its parts on their way out
//! ([`Body`]).
//!
//! # Nobody changes it meanwhile
//! The file is opened so that no program writes to it while it goes up; it may be renamed and
//! deleted. So every look at it, for the sums and for the line, sees the same bytes.
//!
//! # From the disk to the line
//! On an SSD a part is read without the system's cache right into the buffer it is encrypted from
//! (`crate::http::connection`), [`BLOCK`] at a time: no copy, and the files a game reads stay in the
//! cache. A hard disk, and a drive that does not say what it is, is read [`FAR_BLOCK`] at a time
//! through the cache, because each part that is read beside another costs it a seek. Whoever wants less
//! than that at once gets it from a copy of its own, the sums of a file get it right away.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{FileExt as _, OpenOptionsExt as _};
use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

use crate::pages::{PAGE, Pages, is_direct};
use crate::verify::{Crc64Nvme, FileStamp};

/// Bytes read at once from an SSD (our own): as many as go to the socket at once.
pub(super) const BLOCK: usize = 256 << 10;
/// The same from a hard disk (our own): three times what a seek costs.
pub(super) const FAR_BLOCK: usize = 4 << 20;

/// The file (module doc).
pub(super) struct Source {
    file: File,
    is_direct: bool,
}

impl Source {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        Self::shared(path, bsp_store::is_on_ssd(path), 0)
    }

    /// The same of a file this transfer writes meanwhile.
    pub(super) fn beside(path: &Path, is_direct: bool) -> io::Result<Self> {
        use windows::Win32::Storage::FileSystem::FILE_SHARE_WRITE;
        Self::shared(path, is_direct, FILE_SHARE_WRITE.0)
    }

    fn shared(path: &Path, is_direct: bool, more: u32) -> io::Result<Self> {
        let mut open = OpenOptions::new();
        open.read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0 | more);
        if is_direct {
            open.custom_flags(FILE_FLAG_NO_BUFFERING.0);
        }
        Ok(Self { file: open.open(path)?, is_direct })
    }

    pub(super) fn stamp(&self) -> io::Result<FileStamp> {
        super::stamp_of(&self.file.metadata()?)
    }

    /// Bytes that are read at once.
    pub(super) const fn block(&self) -> usize {
        if self.is_direct { BLOCK } else { FAR_BLOCK }
    }

    /// Fills `into`, whole pages of it, from `at` on, a page's border; less at the file's end.
    pub(super) fn read(&self, into: &mut [u8], at: u64) -> io::Result<usize> {
        let mut filled = 0;
        while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            let read = self.file.seek_read(rest, at + u64::try_from(filled).unwrap_or(0))?;
            filled += read;
            // Short of a page only at the end.
            if read == 0 || !read.is_multiple_of(PAGE) {
                break;
            }
        }
        Ok(filled)
    }

    /// The bytes from `start` to `end`, summed up when `is_summed`.
    pub(super) fn body(&self, (start, end): (u64, u64), is_summed: bool) -> Body<'_> {
        let crc = is_summed.then(Crc64Nvme::new);
        Body { source: self, at: start, end, crc, held: Pages::default(), of: (0, 0), failed: None }
    }
}

/// The bytes of a part (module doc).
pub(super) struct Body<'a> {
    source: &'a Source,
    at: u64,
    end: u64,
    crc: Option<Crc64Nvme>,
    /// What was read and does not go right into the reader's memory: from where on, and how much.
    held: Pages,
    of: (u64, usize),
    failed: Option<io::Error>,
}

impl Body<'_> {
    /// The checksum of what was read.
    pub(super) fn crc64nvme(&self) -> Option<u64> {
        self.crc.map(Crc64Nvme::value)
    }

    /// Why the file could not be read, when it is that which ended the call.
    pub(super) const fn failed(&mut self) -> Option<io::Error> {
        self.failed.take()
    }

    /// Fills `into`; less when the part ends.
    pub(super) fn fill(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut filled = 0;
        while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            let read = self.read(rest)?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        Ok(filled)
    }

    fn next(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        if left == 0 || into.is_empty() {
            return Ok(0);
        }
        let is_right = if self.source.is_direct {
            is_direct(into, self.at)
        } else {
            into.len() >= self.source.block()
        };
        if is_right {
            let whole = into.len() - into.len() % PAGE;
            let read = self.source.read(into.get_mut(..whole).unwrap_or_default(), self.at)?;
            return Ok(read.min(left));
        }
        let page = u64::try_from(PAGE).unwrap_or(1);
        let place = |(from, len): (u64, usize)| {
            usize::try_from(self.at.checked_sub(from)?).ok().filter(|at| *at < len)
        };
        if place(self.of).is_none() {
            let from = self.at - self.at % page;
            let read = self.source.read(self.held.of(self.source.block()), from)?;
            self.of = (from, read);
        }
        let there = place(self.of).and_then(|at| self.held.first(self.of.1).get(at..));
        let there = there.unwrap_or_default();
        let count = there.len().min(into.len()).min(left);
        if let (Some(into), Some(there)) = (into.get_mut(..count), there.get(..count)) {
            into.copy_from_slice(there);
        }
        Ok(count)
    }
}

impl Read for Body<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let read = match self.next(into) {
            Ok(0) if self.at < self.end && !into.is_empty() => {
                Err(io::ErrorKind::UnexpectedEof.into())
            }
            read => read,
        };
        match read {
            Ok(count) => {
                if let Some(crc) = &mut self.crc {
                    crc.update(into.get(..count).unwrap_or_default());
                }
                self.at += u64::try_from(count).unwrap_or(0);
                Ok(count)
            }
            Err(error) => {
                let kind = error.kind();
                self.failed = Some(error);
                Err(kind.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::transfer::test_support::{Bench, bytes};

    /// What `body` gives when it is read into `memory` again and again.
    fn all_of(body: &mut Body<'_>, memory: &mut [u8]) -> Vec<u8> {
        let mut all = Vec::new();
        while let read @ 1.. = body.read(memory).unwrap() {
            all.extend_from_slice(&memory[..read]);
        }
        all
    }

    /// Parts that begin and end anywhere, read right from the disk and through the cache, into memory
    /// of every kind.
    #[test]
    fn a_body_gives_the_bytes_of_its_part_and_their_sum() {
        let len = 2 * BLOCK + 3 * PAGE + 77;
        let bench = Bench::new("body");
        let (path, all) = (bench.file("clip.mp4", len), bytes(len));
        let end = |at: usize| u64::try_from(at).unwrap();
        let mut memory = Pages::default();
        for is_direct in [true, false] {
            let source = Source::beside(&path, is_direct).unwrap();
            for (from, to) in [(0, len), (0, 1), (PAGE, BLOCK), (4095, len), (BLOCK + 5, 2 * BLOCK)]
            {
                for (room, skewed) in [(BLOCK, 0), (BLOCK - 100, 0), (3 * PAGE, 1), (1000, 7)] {
                    let mut body = source.body((end(from), end(to)), true);
                    let given = all_of(&mut body, &mut memory.of(room + skewed)[skewed..]);
                    let way = format!("{from}..{to} into {room}+{skewed}, direct: {is_direct}");
                    assert!(given == all[from..to], "{way}");
                    assert_eq!(body.crc64nvme(), Some(Crc64Nvme::of(&all[from..to])), "{way}");
                }
            }
        }
    }

    /// Regression: what was read through the cache lay in memory twice, so the sums of a file on a hard disk
    /// took twice the memory they had been given.
    #[test]
    fn a_whole_read_goes_right_into_the_readers_memory() {
        let len = FAR_BLOCK + 77;
        let bench = Bench::new("body-once");
        let source = Source::beside(&bench.file("clip.mp4", len), false).unwrap();
        let mut body = source.body((0, u64::try_from(len).unwrap()), false);
        let given = all_of(&mut body, &mut vec![0; source.block()]);
        assert!(given == bytes(len), "all of it");
        assert!(body.held.first(1).is_empty(), "nothing is held besides");
    }

    #[test]
    fn a_file_that_ends_before_its_part_says_so() {
        let bench = Bench::new("body-short");
        let path = bench.file("clip.mp4", 5000);
        for is_direct in [true, false] {
            let source = Source::beside(&path, is_direct).unwrap();
            let mut body = source.body((0, 5001), false);
            let read = io::copy(&mut body, &mut io::sink());
            assert_eq!(read.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
            let kept = body.failed().map(|error| error.kind());
            assert_eq!(kept, Some(io::ErrorKind::UnexpectedEof), "for the upload's own words");
        }
        fs::remove_file(&path).unwrap();
    }
}
