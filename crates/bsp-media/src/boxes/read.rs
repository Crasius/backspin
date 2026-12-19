//! A bounds-checked big-endian cursor over box bodies, and box header parsing. Every read
//! returns `Truncated` past the end instead of panicking: these bytes come from files on disk
//! (RS-DONT-04).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::FourCc;
use crate::error::{MediaError, Result};

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub(crate) fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(MediaError::Truncated("box field"))?;
        let out = self.data.get(self.pos..end).ok_or(MediaError::Truncated("box field"))?;
        self.pos = end;
        Ok(out)
    }

    /// The bytes left in the body.
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let out = self.data.get(self.pos..).unwrap_or_default();
        self.pos = self.data.len();
        out
    }

    pub(crate) fn skip(&mut self, n: usize) -> Result<()> {
        self.bytes(n).map(|_| ())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(u8::from_be_bytes(self.array()?))
    }

    pub(crate) fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub(crate) fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    pub(crate) fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    pub(crate) fn fourcc(&mut self) -> Result<FourCc> {
        self.array()
    }

    /// A full box header: (version, flags).
    pub(crate) fn full_header(&mut self) -> Result<(u8, u32)> {
        let v = self.u32()?;
        let [version, ..] = v.to_be_bytes();
        Ok((version, v & 0x00FF_FFFF))
    }

    /// A `u32` count of entries of `entry_size` bytes each, checked against the bytes left so
    /// that a hostile count cannot make the caller reserve gigabytes.
    pub(crate) fn count(&mut self, entry_size: usize) -> Result<usize> {
        let count =
            usize::try_from(self.u32()?).map_err(|_| MediaError::TooLarge("entry count"))?;
        let needed = count.checked_mul(entry_size).ok_or(MediaError::TooLarge("entry count"))?;
        if needed > self.remaining() {
            return Err(MediaError::Truncated("table entries"));
        }
        Ok(count)
    }
}

/// A box header: its type, the header length (8, or 16 with a 64-bit size) and the total size
/// including the header; `None` when the box extends to the end of its container (size 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BoxHeader {
    pub kind: FourCc,
    pub header_len: u8,
    pub size: Option<u64>,
}

pub(crate) fn parse_header(r: &mut Reader<'_>) -> Result<BoxHeader> {
    let size32 = r.u32()?;
    let kind = r.fourcc()?;
    let (header_len, size) = match size32 {
        0 => (8, None),
        1 => (16, Some(r.u64()?)),
        n => (8, Some(u64::from(n))),
    };
    if size.is_some_and(|s| s < u64::from(header_len)) {
        return Err(MediaError::Malformed("box size below its header"));
    }
    Ok(BoxHeader { kind, header_len, size })
}

/// The child boxes of a container body as `(type, body)`. Yields one error and stops on a box
/// that does not fit.
pub(crate) fn children(body: &[u8]) -> Children<'_> {
    Children { reader: Reader::new(body), failed: false }
}

pub(crate) struct Children<'a> {
    reader: Reader<'a>,
    failed: bool,
}

impl<'a> Iterator for Children<'a> {
    type Item = Result<(FourCc, &'a [u8])>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.reader.remaining() == 0 {
            return None;
        }
        let item = self.next_child();
        self.failed = item.is_err();
        Some(item)
    }
}

impl<'a> Children<'a> {
    fn next_child(&mut self) -> Result<(FourCc, &'a [u8])> {
        let header = parse_header(&mut self.reader)?;
        let body = match header.size {
            None => self.reader.rest(),
            Some(size) => {
                let len = usize::try_from(size - u64::from(header.header_len))
                    .map_err(|_| MediaError::TooLarge("box"))?;
                self.reader.bytes(len)?
            }
        };
        Ok((header.kind, body))
    }
}
