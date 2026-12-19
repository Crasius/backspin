//! The payload's archive format: POSIX ustar, as GNU tar writes it with `--format=ustar`
//! (`ci/pack-setup.sh`). Only what the packer writes is read: regular files (`0` and the old
//! NUL type) with their 512-byte header blocks and bodies padded to whole blocks; directory
//! entries are skipped; any other type, a bad header checksum or a size that is not octal is an
//! error, since the setup never writes what it cannot name.
//!
//! Our own reader instead of the `tar` crate: the format part we need is a header parse of a
//! few lines (rule `rust`, Footprint). [`Builder`] writes the same format for the tests, which
//! make their payloads from fixture bytes.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::io::{self, Read, Write};

/// The size of a header and the unit of a body.
const BLOCK: usize = 512;

/// One file of the archive: its path inside the archive and its size in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub path: String,
    pub size: u64,
}

/// The files of an archive read from `reader`, one after another.
pub struct Entries<R> {
    reader: R,
    /// Bytes of the current entry's body not yet read, and its padding after them.
    body_left: u64,
    padding: u64,
    is_done: bool,
}

impl<R: Read> Entries<R> {
    pub const fn new(reader: R) -> Self {
        Self { reader, body_left: 0, padding: 0, is_done: false }
    }

    /// The next file's header; the rest of the current one's body is skipped. `None` at the end
    /// of the archive (the zero block).
    pub fn next_file(&mut self) -> io::Result<Option<Header>> {
        loop {
            self.skip_rest()?;
            if self.is_done {
                return Ok(None);
            }
            let mut block = [0_u8; BLOCK];
            self.reader.read_exact(&mut block)?;
            if block.iter().all(|&byte| byte == 0) {
                self.is_done = true;
                return Ok(None);
            }
            let (header, kind) = parse(&block)?;
            self.body_left = header.size;
            self.padding = padding(header.size);
            match kind {
                b'0' | 0 => return Ok(Some(header)),
                b'5' => {}
                other => {
                    return Err(invalid(format!(
                        "{} has the entry type {:?}, which the setup does not write",
                        header.path,
                        char::from(other)
                    )));
                }
            }
        }
    }

    /// Copies the current file's body to `out`; returns the bytes copied.
    pub fn copy_body(&mut self, out: &mut impl Write) -> io::Result<u64> {
        let copied = io::copy(&mut (&mut self.reader).take(self.body_left), out)?;
        if copied != self.body_left {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the archive ends in a file"));
        }
        self.body_left = 0;
        Ok(copied)
    }

    /// The current file's body as bytes (a manifest; [`Self::copy_body`] for a program).
    pub fn read_body(&mut self, limit: u64) -> io::Result<Vec<u8>> {
        if self.body_left > limit {
            return Err(invalid(format!("a file of {} bytes, more than {limit}", self.body_left)));
        }
        let mut bytes = Vec::new();
        self.copy_body(&mut bytes)?;
        Ok(bytes)
    }

    /// Reads to the end of the underlying stream, so that a checksum behind the archive (gzip's)
    /// is checked; returns the reader.
    pub fn finish(mut self) -> io::Result<R> {
        while self.next_file()?.is_some() {}
        io::copy(&mut self.reader, &mut io::sink())?;
        Ok(self.reader)
    }

    fn skip_rest(&mut self) -> io::Result<()> {
        let left = self.body_left + self.padding;
        let skipped = io::copy(&mut (&mut self.reader).take(left), &mut io::sink())?;
        if skipped != left {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the archive ends in a file"));
        }
        self.body_left = 0;
        self.padding = 0;
        Ok(())
    }
}

/// The header block's path, size and entry type.
fn parse(block: &[u8; BLOCK]) -> io::Result<(Header, u8)> {
    let field = |start: usize, len: usize| block.get(start..start + len).unwrap_or_default();
    let stored = octal(field(148, 8)).ok_or_else(|| invalid("a header checksum is not octal"))?;
    let sum: u64 = block
        .iter()
        .enumerate()
        .map(|(at, &byte)| if (148..156).contains(&at) { u64::from(b' ') } else { u64::from(byte) })
        .sum();
    if sum != stored {
        return Err(invalid("a header's checksum does not match; the payload is damaged"));
    }
    if !field(257, 5).starts_with(b"ustar") {
        return Err(invalid("an entry is not in the ustar format"));
    }
    let name = text(field(0, 100))?;
    let prefix = text(field(345, 155))?;
    let path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
    let size =
        octal(field(124, 12)).ok_or_else(|| invalid(format!("{path}: its size is not octal")))?;
    let kind = block.get(156).copied().unwrap_or_default();
    Ok((Header { path: path.trim_end_matches('/').to_owned(), size }, kind))
}

/// A NUL-terminated text field.
fn text(field: &[u8]) -> io::Result<String> {
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(field.len());
    let bytes = field.get(..end).unwrap_or_default();
    String::from_utf8(bytes.to_vec()).map_err(|_| invalid("a path in the archive is not UTF-8"))
}

/// An octal number field, padded with spaces or NULs.
fn octal(field: &[u8]) -> Option<u64> {
    let digits: Vec<u8> = field
        .iter()
        .copied()
        .skip_while(|&b| b == b' ')
        .take_while(|&b| b != 0 && b != b' ')
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0_u64, |value, &digit| {
        let digit = digit.checked_sub(b'0').filter(|&d| d < 8)?;
        value.checked_mul(8)?.checked_add(u64::from(digit))
    })
}

const fn padding(size: u64) -> u64 {
    let block = BLOCK as u64;
    (block - size % block) % block
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Writes an archive in the format [`Entries`] reads: what the tests make their payloads from.
pub struct Builder<W> {
    out: W,
}

impl<W: Write> Builder<W> {
    pub const fn new(out: W) -> Self {
        Self { out }
    }

    /// Appends the file `path` (at most 100 bytes) with `body`.
    pub fn append(&mut self, path: &str, body: &[u8]) -> io::Result<()> {
        if path.len() > 100 {
            return Err(invalid(format!("{path} is longer than a ustar name")));
        }
        let mut block = [0_u8; BLOCK];
        put(&mut block, 0, path.as_bytes());
        put(&mut block, 100, b"0000644\0");
        put(&mut block, 108, b"0000000\0");
        put(&mut block, 116, b"0000000\0");
        put(&mut block, 124, format!("{:011o}\0", body.len()).as_bytes());
        put(&mut block, 136, b"00000000000\0");
        put(&mut block, 148, b"        ");
        put(&mut block, 156, b"0");
        put(&mut block, 257, b"ustar\x0000");
        let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
        put(&mut block, 148, format!("{sum:06o}\0 ").as_bytes());
        self.out.write_all(&block)?;
        self.out.write_all(body)?;
        let pad = usize::try_from(padding(body.len() as u64)).unwrap_or(0);
        self.out.write_all(&vec![0_u8; pad])
    }

    /// Writes the two zero blocks that end the archive and returns the writer.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[0_u8; 2 * BLOCK])?;
        Ok(self.out)
    }
}

fn put(block: &mut [u8; BLOCK], at: usize, bytes: &[u8]) {
    if let Some(slot) = block.get_mut(at..at + bytes.len()) {
        slot.copy_from_slice(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = Builder::new(Vec::new());
        for (path, body) in files {
            builder.append(path, body).unwrap();
        }
        builder.finish().unwrap()
    }

    #[test]
    fn files_read_back_in_order_with_their_bodies_and_unread_bodies_are_skipped() {
        let bytes = archive(&[("a.exe", b"first"), ("addons/x/addon.json", &[7; 600]), ("b", b"")]);
        let mut entries = Entries::new(bytes.as_slice());
        let first = entries.next_file().unwrap().unwrap();
        assert_eq!(first, Header { path: "a.exe".into(), size: 5 });
        let second = entries.next_file().unwrap().unwrap();
        assert_eq!(second.path, "addons/x/addon.json");
        assert_eq!(entries.read_body(1000).unwrap(), vec![7; 600]);
        assert_eq!(entries.next_file().unwrap().unwrap().size, 0);
        assert_eq!(entries.next_file().unwrap(), None);
    }

    #[test]
    fn a_damaged_header_or_a_cut_archive_is_an_error() {
        let mut bytes = archive(&[("a.exe", b"first")]);
        bytes[3] ^= 1;
        assert!(Entries::new(bytes.as_slice()).next_file().is_err());
        let bytes = archive(&[("a.exe", &[1; 1000])]);
        let cut = &bytes[..700];
        let mut entries = Entries::new(cut);
        entries.next_file().unwrap();
        assert!(entries.copy_body(&mut io::sink()).is_err());
    }

    #[test]
    fn a_body_over_the_limit_is_refused() {
        let bytes = archive(&[("addons/x/addon.json", &[1; 100])]);
        let mut entries = Entries::new(bytes.as_slice());
        entries.next_file().unwrap();
        assert!(entries.read_body(99).is_err());
    }
}
