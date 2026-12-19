//! A growable big-endian byte buffer with box framing. `open` writes a placeholder size and the
//! type, `close` patches the size once the body is known, so nested boxes are written in one
//! pass without measuring them first. The buffer is reused across fragments (`clear` keeps the
//! capacity), which keeps the long-recording writer allocation-free after warm-up (PL-03).

use crate::boxes::FourCc;
use crate::error::{MediaError, Result};

pub(crate) struct BoxBuf {
    buf: Vec<u8>,
}

/// The position of an open box; hand it back to [`BoxBuf::close`].
#[must_use = "an opened box must be closed to get its size"]
pub(crate) struct BoxStart(usize);

impl BoxBuf {
    pub(crate) fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub(crate) fn clear(&mut self) {
        self.buf.clear();
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub(crate) fn len(&self) -> usize {
        self.buf.len()
    }

    pub(crate) fn open(&mut self, kind: FourCc) -> BoxStart {
        let start = self.buf.len();
        self.u32(0);
        self.bytes(&kind);
        BoxStart(start)
    }

    /// Opens a full box: the header carries a version byte and 24 bits of flags.
    pub(crate) fn open_full(&mut self, kind: FourCc, version: u8, flags: u32) -> BoxStart {
        let start = self.open(kind);
        self.u8(version);
        self.u24(flags);
        start
    }

    /// Patches the size of the box opened at `start`. Fails only above 4 GiB, which no box but
    /// `mdat` reaches; `mdat` is framed by its writers with a 64-bit size.
    #[expect(clippy::needless_pass_by_value, reason = "taking the token closes each box once")]
    pub(crate) fn close(&mut self, start: BoxStart) -> Result<()> {
        let size = self.buf.len().saturating_sub(start.0);
        let size = u32::try_from(size).map_err(|_| MediaError::TooLarge("box over 4 GiB"))?;
        self.patch_u32(start.0, size)
    }

    /// Overwrites four bytes at `at` (a size or an offset written before its value was known).
    pub(crate) fn patch_u32(&mut self, at: usize, value: u32) -> Result<()> {
        let slot = self
            .buf
            .get_mut(at..at.saturating_add(4))
            .ok_or(MediaError::InvalidInput("patch outside the buffer"))?;
        slot.copy_from_slice(&value.to_be_bytes());
        Ok(())
    }

    pub(crate) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub(crate) fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// The low 24 bits of `v`.
    pub(crate) fn u24(&mut self, v: u32) {
        let [_, a, b, c] = v.to_be_bytes();
        self.buf.extend_from_slice(&[a, b, c]);
    }

    pub(crate) fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub(crate) fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub(crate) fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub(crate) fn bytes(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }

    pub(crate) fn zeros(&mut self, n: usize) {
        self.buf.resize(self.buf.len().saturating_add(n), 0);
    }
}
