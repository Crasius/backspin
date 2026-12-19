//! One look at a game's log file (module doc of `log_tail`, The tail): open it shared, read what
//! was appended since the last look, close it, and hand on each whole line.
//!
//! - **No handle between looks.** The file is opened for each look and closed after it, read
//!   only, with every share mode Windows has (std's default: read, write and delete), so the game
//!   writes, renames and deletes its log as if nobody read it.
//! - **A new file** is one whose first bytes differ from those of the file read so far, or that
//!   is shorter than what was read: the game renamed the old one (`ShooterGame-backup-*`) and
//!   began a new one. Its first bytes are compared rather than its creation time, since NTFS
//!   hands a file made under a just-renamed name the old file's creation time (tunnelling). The
//!   new file is read from its start.
//! - **Lines.** A line ends at `\n`; a `\r` before it and a byte order mark at its start are
//!   dropped, and bytes that are no UTF-8 are replaced. A last line without its end waits for
//!   the next look. A line longer than [`MAX_LINE`] (our own bound) is dropped whole.
//! - **Bounded.** One look reads at most [`MAX_READ`] (our own bound); a longer append is read on
//!   the following looks, which the thread makes at once ([`Look::more`]).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

/// The most one look reads (module doc, Bounded).
pub(crate) const MAX_READ: u64 = 4 * 1024 * 1024;
/// The longest line handed on (module doc, Lines).
pub(crate) const MAX_LINE: usize = 64 * 1024;
/// How many first bytes tell one file from the next (module doc, A new file).
const HEAD: usize = 64;
const BOM: &str = "\u{feff}";

/// What one look found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    /// The file does not exist (yet).
    pub(crate) missing: bool,
    /// The bytes read.
    pub(crate) bytes: u64,
    /// More was appended than this look read.
    pub(crate) more: bool,
}

/// What a look hands on, in the file's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen<'a> {
    /// What follows is a new file's (module doc, A new file).
    NewFile,
    Line(&'a str),
}

/// The tail of one log file (module doc).
#[derive(Debug)]
pub(crate) struct Tail {
    path: PathBuf,
    /// How far the file was read.
    offset: u64,
    /// The first bytes of the file read so far.
    head: Vec<u8>,
    /// The start of a line whose end was not written yet.
    partial: Vec<u8>,
    /// A line over [`MAX_LINE`] is being dropped up to its end.
    skipping: bool,
    /// The bytes of one look, kept for the next.
    read: Vec<u8>,
}

impl Tail {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            head: Vec::new(),
            partial: Vec::new(),
            skipping: false,
            read: Vec::new(),
        }
    }

    /// One look (module doc): hands `seen` a new file's start and every whole line appended
    /// since the last look.
    pub(crate) fn look(&mut self, mut seen: impl FnMut(Seen<'_>)) -> io::Result<Look> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Look { missing: true, ..Look::default() });
            }
            Err(error) => return Err(error),
        };
        let length = file.metadata()?.len();
        let mut head = [0_u8; HEAD];
        let head_length = read_head(&mut file, &mut head)?;
        let head = head.get(..head_length).unwrap_or_default();
        let known = !self.head.is_empty();
        if known && (length < self.offset || !head.starts_with(&self.head)) {
            (self.offset, self.skipping) = (0, false);
            self.partial.clear();
            self.head.clear();
            seen(Seen::NewFile);
        }
        if self.head.len() < head.len() {
            self.head.clear();
            self.head.extend_from_slice(head);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        self.read.clear();
        let want = length.saturating_sub(self.offset).min(MAX_READ);
        let bytes = file.take(want).read_to_end(&mut self.read)?;
        let bytes = u64::try_from(bytes).unwrap_or(want);
        self.offset += bytes;
        self.split(&mut seen);
        Ok(Look { missing: false, bytes, more: self.offset < length })
    }

    /// Hands on the whole lines of this look's bytes and keeps the rest (module doc, Lines).
    fn split(&mut self, seen: &mut impl FnMut(Seen<'_>)) {
        let read = std::mem::take(&mut self.read);
        let mut rest = read.as_slice();
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (part, after) = rest.split_at(end);
            rest = after.get(1..).unwrap_or_default();
            if std::mem::take(&mut self.skipping) {
                self.partial.clear();
                continue;
            }
            if self.partial.len() + part.len() > MAX_LINE {
                self.partial.clear();
                continue;
            }
            self.partial.extend_from_slice(part);
            hand_on(&self.partial, seen);
            self.partial.clear();
        }
        if !self.skipping && self.partial.len() + rest.len() <= MAX_LINE {
            self.partial.extend_from_slice(rest);
        } else {
            (self.skipping, self.partial) = (true, Vec::new());
        }
        self.read = read;
    }
}

/// One line without its end (module doc, Lines).
fn hand_on(line: &[u8], seen: &mut impl FnMut(Seen<'_>)) {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let text = String::from_utf8_lossy(line);
    seen(Seen::Line(text.strip_prefix(BOM).unwrap_or(&text)));
}

/// Reads up to `head.len()` first bytes of `file`; how many there were.
fn read_head(file: &mut File, head: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while let Some(free) = head.get_mut(filled..).filter(|free| !free.is_empty()) {
        match file.read(free)? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

#[cfg(test)]
#[path = "tail_tests.rs"]
mod tests;
